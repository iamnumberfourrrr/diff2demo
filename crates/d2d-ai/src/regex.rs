//! A small backtracking regular-expression engine for the worktree `search` tool.
//!
//! Why not a crate: the workspace forbids `regex` (size budget), and the planner's `search` only needs the
//! JavaScript-flavoured core (the models write JS regexes): literals, `.`, classes, `\d \w \s \b`, groups,
//! alternation, greedy and lazy quantifiers, `^`/`$`. Look-around and back-references are refused with a clear
//! message, as the TS version's JS-engine path would otherwise have to be replicated.
//! Globs are translated separately in `tools.rs`; they never reach this engine.

use std::cell::Cell;

/// Steps one `is_match` may take before giving up (catastrophic backtracking): such a line is "no match".
const FUEL: u32 = 2_000_000;

#[derive(Debug, Clone)]
enum Item {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Class(Vec<Item>, bool),
    Start,
    End,
    WordB(bool),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat { node: Box<Node>, min: usize, max: usize, greedy: bool },
}

#[derive(Debug, Clone)]
pub(crate) struct Regex(Node);

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

impl Item {
    fn matches(&self, c: char) -> bool {
        match *self {
            Item::Range(a, b) => a <= c && c <= b,
            Item::Digit(neg) => c.is_ascii_digit() != neg,
            Item::Word(neg) => is_word(c) != neg,
            Item::Space(neg) => is_space(c) != neg,
        }
    }
}

impl Node {
    /// The one-character matchers, which repeat without recursion.
    fn single(&self, c: char) -> Option<bool> {
        match self {
            Node::Char(x) => Some(*x == c),
            Node::Any => Some(c != '\n' && c != '\r' && c != '\u{2028}' && c != '\u{2029}'),
            Node::Class(items, neg) => Some(items.iter().any(|i| i.matches(c)) != *neg),
            _ => None,
        }
    }
    fn is_single(&self) -> bool {
        matches!(self, Node::Char(_) | Node::Any | Node::Class(..))
    }
}

struct Parser {
    s: Vec<char>,
    i: usize,
}

type PResult<T> = Result<T, String>;

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn starts(&self, lit: &str) -> bool {
        lit.chars().enumerate().all(|(k, c)| self.s.get(self.i + k) == Some(&c))
    }

    fn alt(&mut self) -> PResult<Node> {
        let mut alts = vec![self.cat()?];
        while self.eat('|') {
            alts.push(self.cat()?);
        }
        Ok(if alts.len() == 1 { alts.remove(0) } else { Node::Alt(alts) })
    }

    fn cat(&mut self) -> PResult<Node> {
        let mut seq = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            seq.push(self.quantified(atom)?);
        }
        Ok(Node::Cat(seq))
    }

    /// `{n}`, `{n,}`, `{n,m}` at the cursor, if it is one (otherwise `{` is a literal, as in JavaScript).
    fn braces(&mut self) -> PResult<Option<(usize, usize)>> {
        let save = self.i;
        if !self.eat('{') {
            return Ok(None);
        }
        let num = |p: &mut Parser| {
            let start = p.i;
            while p.peek().is_some_and(|c| c.is_ascii_digit()) {
                p.i += 1;
            }
            (p.i > start).then(|| p.s[start..p.i].iter().collect::<String>().parse::<usize>().unwrap_or(usize::MAX))
        };
        let lo = num(self);
        let found = lo.and_then(|lo| {
            if self.eat('}') {
                return Some((lo, lo));
            }
            if !self.eat(',') {
                return None;
            }
            if self.eat('}') {
                return Some((lo, usize::MAX));
            }
            let hi = num(self)?;
            self.eat('}').then_some((lo, hi))
        });
        match found {
            Some((lo, hi)) if lo > hi => Err("numbers out of order in {} quantifier".into()),
            Some(r) => Ok(Some(r)),
            None => {
                self.i = save;
                Ok(None)
            }
        }
    }

    fn quantified(&mut self, atom: Node) -> PResult<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, usize::MAX),
            Some('+') => (1, usize::MAX),
            Some('?') => (0, 1),
            Some('{') => match self.braces()? {
                Some(r) => {
                    let greedy = !self.eat('?');
                    return Ok(Node::Repeat { node: Box::new(atom), min: r.0, max: r.1, greedy });
                }
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        self.i += 1;
        let greedy = !self.eat('?');
        Ok(Node::Repeat { node: Box::new(atom), min, max, greedy })
    }

    fn atom(&mut self) -> PResult<Node> {
        let c = self.s[self.i];
        self.i += 1;
        Ok(match c {
            '(' => {
                if self.eat('?') {
                    if !self.eat(':') {
                        return Err("look-around and named groups are not supported".into());
                    }
                }
                let inner = self.alt()?;
                if !self.eat(')') {
                    return Err("Unterminated group".into());
                }
                inner
            }
            '[' => self.class()?,
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '\\' => self.escape(false)?,
            '*' | '+' | '?' => return Err("Nothing to repeat".into()),
            '{' => {
                self.i -= 1;
                if self.braces()?.is_some() {
                    return Err("Nothing to repeat".into());
                }
                self.i += 1;
                Node::Char('{')
            }
            c => Node::Char(c),
        })
    }

    fn hex(&mut self, n: usize) -> Option<char> {
        let digits: String = self.s.get(self.i..self.i + n)?.iter().collect();
        let v = u32::from_str_radix(&digits, 16).ok()?;
        self.i += n;
        char::from_u32(v)
    }

    /// After a backslash. In a class (`in_class`) `\b` is a backspace and boundaries are not allowed.
    fn escape(&mut self, in_class: bool) -> PResult<Node> {
        let Some(c) = self.peek() else {
            return Err("\\ at end of pattern".into());
        };
        self.i += 1;
        let class = |it: Item| Node::Class(vec![it], false);
        Ok(match c {
            'd' => class(Item::Digit(false)),
            'D' => class(Item::Digit(true)),
            'w' => class(Item::Word(false)),
            'W' => class(Item::Word(true)),
            's' => class(Item::Space(false)),
            'S' => class(Item::Space(true)),
            'b' if in_class => Node::Char('\u{8}'),
            'b' => Node::WordB(true),
            'B' if !in_class => Node::WordB(false),
            'n' => Node::Char('\n'),
            'r' => Node::Char('\r'),
            't' => Node::Char('\t'),
            'f' => Node::Char('\u{c}'),
            'v' => Node::Char('\u{b}'),
            '0' => Node::Char('\0'),
            'x' => Node::Char(self.hex(2).unwrap_or('x')),
            'u' => Node::Char(self.hex(4).unwrap_or('u')),
            '1'..='9' => return Err("back-references are not supported".into()),
            'k' => return Err("named back-references are not supported".into()),
            c => Node::Char(c),
        })
    }

    fn class(&mut self) -> PResult<Node> {
        let neg = self.eat('^');
        let mut items: Vec<Item> = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err("Unterminated character class".into());
            };
            self.i += 1;
            if c == ']' {
                break;
            }
            let lo = if c == '\\' {
                match self.escape(true)? {
                    Node::Char(c) => c,
                    Node::Class(mut it, _) => {
                        items.append(&mut it);
                        continue;
                    }
                    _ => continue,
                }
            } else {
                c
            };
            // `a-z`: a range, unless the `-` ends the class or the far end is itself a class like `\d`.
            if self.peek() == Some('-') && self.s.get(self.i + 1).is_some_and(|&n| n != ']') {
                let save = self.i;
                self.i += 1;
                let hi = match self.s[self.i] {
                    '\\' => {
                        self.i += 1;
                        match self.escape(true)? {
                            Node::Char(c) => Some(c),
                            _ => None,
                        }
                    }
                    c => {
                        self.i += 1;
                        Some(c)
                    }
                };
                match hi {
                    Some(hi) if lo <= hi => items.push(Item::Range(lo, hi)),
                    Some(_) => return Err("Range out of order in character class".into()),
                    None => {
                        self.i = save;
                        items.push(Item::Range(lo, lo));
                    }
                }
                continue;
            }
            items.push(Item::Range(lo, lo));
        }
        Ok(Node::Class(items, neg))
    }
}

struct Matcher<'a> {
    s: &'a [char],
    fuel: Cell<u32>,
}

type Cont<'k> = &'k mut dyn FnMut(usize) -> bool;

impl Matcher<'_> {
    fn node(&self, n: &Node, i: usize, k: Cont) -> bool {
        let left = self.fuel.get();
        if left == 0 {
            return false;
        }
        self.fuel.set(left - 1);
        match n {
            Node::Char(_) | Node::Any | Node::Class(..) => {
                i < self.s.len() && n.single(self.s[i]) == Some(true) && k(i + 1)
            }
            Node::Start => i == 0 && k(i),
            Node::End => i == self.s.len() && k(i),
            Node::WordB(want) => {
                let before = i > 0 && is_word(self.s[i - 1]);
                let after = i < self.s.len() && is_word(self.s[i]);
                ((before != after) == *want) && k(i)
            }
            Node::Cat(ns) => self.cat(ns, i, k),
            Node::Alt(alts) => alts.iter().any(|a| self.node(a, i, k)),
            Node::Repeat { node, min, max, greedy } => {
                if node.is_single() {
                    self.run_single(node, *min, *max, *greedy, i, k)
                } else {
                    self.repeat(node, *min, *max, *greedy, 0, i, k)
                }
            }
        }
    }

    fn cat(&self, ns: &[Node], i: usize, k: Cont) -> bool {
        match ns.split_first() {
            None => k(i),
            Some((first, rest)) => self.node(first, i, &mut |j| self.cat(rest, j, k)),
        }
    }

    /// `x*`, `\d+`, `[a-z]{2,5}` …: count the run once, then offer each length to the continuation.
    fn run_single(&self, n: &Node, min: usize, max: usize, greedy: bool, i: usize, k: Cont) -> bool {
        let mut run = 0;
        while run < max && i + run < self.s.len() && n.single(self.s[i + run]) == Some(true) {
            run += 1;
        }
        if run < min {
            return false;
        }
        if greedy {
            (min..=run).rev().any(|c| k(i + c))
        } else {
            (min..=run).any(|c| k(i + c))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn repeat(&self, n: &Node, min: usize, max: usize, greedy: bool, count: usize, i: usize, k: Cont) -> bool {
        let more = |k: Cont| {
            count < max
                && self.node(n, i, &mut |j| {
                    // An empty iteration past the minimum cannot make progress.
                    if j == i && count >= min { false } else { self.repeat(n, min, max, greedy, count + 1, j, k) }
                })
        };
        if greedy {
            more(k) || (count >= min && k(i))
        } else {
            (count >= min && k(i)) || more(k)
        }
    }
}

impl Regex {
    pub(crate) fn new(pattern: &str) -> Result<Regex, String> {
        let mut p = Parser { s: pattern.chars().collect(), i: 0 };
        let node = p.alt()?;
        if p.i < p.s.len() {
            return Err(if p.starts(")") { "Unmatched ')'".into() } else { "Invalid pattern".into() });
        }
        Ok(Regex(node))
    }

    /// True when the pattern matches anywhere in `text` (JavaScript `re.test`).
    pub(crate) fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let m = Matcher { s: &chars, fuel: Cell::new(FUEL) };
        (0..=chars.len()).any(|start| m.node(&self.0, start, &mut |_| true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(p: &str, s: &str) -> bool {
        Regex::new(p).unwrap().is_match(s)
    }

    #[test]
    fn matches_like_javascript() {
        assert!(t("foo", "a foo b"));
        assert!(t("^foo$", "foo"));
        assert!(!t("^foo$", "foo "));
        assert!(t("a.c", "abc") && !t("a.c", "ac"));
        assert!(t(r"\d{2,3}-\w+", "x 12-ab"));
        assert!(!t(r"^\d{2,3}$", "1234"));
        assert!(t("(?:ab|cd)+e", "xcdabe"));
        assert!(t("colou?r", "color") && t("colou?r", "colour"));
        assert!(t("[a-c]+z", "abcz") && !t("[^a-c]z", "bz"));
        assert!(t(r"[\d.]+", "v1.2") && t(r"[\w-]+", "a-b"));
        assert!(t(r"\bfoo\b", "a foo.") && !t(r"\bfoo\b", "afoo"));
        assert!(t("a.*?b", "aXXb") && t("<.+?>", "<a><b>"));
        assert!(t("a{", "a{") && t("x{,2}", "x{,2}"));
        assert!(t(r"\.tsx$", "a.tsx") && !t(r"\.tsx$", "atsx"));
        assert!(t("", "anything"));
    }

    #[test]
    fn refuses_what_it_cannot_do() {
        for bad in ["(?=a)", r"(a)\1", "*a", "(a", "a)", "[a", "a{3,1}", "[z-a]"] {
            assert!(Regex::new(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn nested_repeats_terminate() {
        // Would take forever without the fuel limit; the answer is "no match", not a hang.
        assert!(!t("(a+)+$", &format!("{}b", "a".repeat(40))));
        assert!(t("(a*)*b", "aaab"));
    }
}
