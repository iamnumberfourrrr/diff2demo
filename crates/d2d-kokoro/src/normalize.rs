//! Kokoro's text normaliser: the `m()` preprocessing of kokoro-js 1.2.1, run before
//! phonemisation. It spells out numbers, money, years, times, decimals, some abbreviations
//! and initialisms so espeak reads them naturally.
//!
//! Each `sub(...)` call below is one `.replace(...)` of the JS, in the same order, because
//! later rules see the output of earlier ones. The JS regexes are matched by hand: the
//! `regex` crate would cost far more binary size than two dozen fixed patterns are worth.


/// Applies `rule` at each position left to right, JS-`replace` style: the first match at a
/// position wins and scanning resumes after it. A rule returns `Some((consumed, replacement))`;
/// every rule consumes at least one char, so `sub` always makes progress.
fn sub(s: &str, rule: impl Fn(&[char], usize) -> Option<(usize, String)>) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        match rule(&c, i) {
            Some((len, rep)) if len > 0 => {
                out.push_str(&rep);
                i += len;
            }
            _ => {
                out.push(c[i]);
                i += 1;
            }
        }
    }
    out
}

pub(crate) fn normalize(text: &str) -> String {
    let s = fold_chars(text);
    let s = collapse_spaces(&s);
    let s = sub(&s, |c, i| abbrev(c, i, &[("Dr.", true, "Doctor"), ("DR.", true, "Doctor")]));
    let s = sub(&s, |c, i| abbrev(c, i, &[("Mr.", false, "Mister"), ("MR.", true, "Mister")]));
    let s = sub(&s, |c, i| abbrev(c, i, &[("Ms.", false, "Miss"), ("MS.", true, "Miss")]));
    let s = sub(&s, |c, i| abbrev(c, i, &[("Mrs.", false, "Mrs"), ("MRS.", true, "Mrs")]));
    let s = sub(&s, etc_rule);
    let s = sub(&s, yeah_rule);
    let s = sub(&s, number_rule);
    let s = sub(&s, comma_between_digits_rule);
    let s = sub(&s, money_rule);
    let s = sub(&s, |c, i| decimal_end(c, i).map(|end| (end - i, decimal_words(&c[i..end]))));
    let s = sub(&s, hyphen_range_rule);
    let s = sub(&s, digit_capital_s_rule);
    let s = sub(&s, consonant_s_rule);
    let s = sub(&s, possessive_capital_s_rule);
    let s = sub(&s, acronym_dots_rule);
    let s = sub(&s, letter_dot_letter_rule);
    s.trim().to_string()
}

/// Character folding (JS: the chain of `.replace` before `[^\S \n]`). The JS applies
/// `«»` → `“”` → `"` in sequence, so all four quote marks end up as `"`.
fn fold_chars(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let rep: &str = match ch {
            '‘' | '’' => "'",
            '«' | '»' | '“' | '”' => "\"",
            '(' => "«",
            ')' => "»",
            '、' | '，' => ", ",
            '。' => ". ",
            '！' => "! ",
            '：' => ": ",
            '；' => "; ",
            '？' => "? ",
            _ => {
                out.push(ch);
                continue;
            }
        };
        out.push_str(rep);
    }
    out
}

/// Whitespace folding: any non-space, non-newline whitespace becomes a space; only the first
/// run of two-or-more spaces is collapsed (the JS regex has no `g` flag); and spaces that sit
/// between two newlines are removed.
fn collapse_spaces(s: &str) -> String {
    let mut s: String = s.chars().map(|ch| if ch.is_whitespace() && ch != ' ' && ch != '\n' { ' ' } else { ch }).collect();
    if let Some(i) = s.find("  ") {
        let run = s[i..].bytes().take_while(|&b| b == b' ').count();
        s.replace_range(i..i + run, " ");
    }
    sub(&s, |c, i| {
        if c[i] != ' ' || i == 0 || c[i - 1] != '\n' {
            return None;
        }
        let end = digits_run(c, i, ' ');
        (c.get(end) == Some(&'\n')).then(|| (end - i, String::new()))
    })
}

fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// JS `\b` (ASCII word characters).
fn boundary(c: &[char], i: usize) -> bool {
    let before = i > 0 && is_word(c[i - 1]);
    let after = c.get(i).is_some_and(|&ch| is_word(ch));
    before != after
}

/// Literal match at `i`, optionally ASCII case-insensitive (JS `i` flag).
fn lit(c: &[char], i: usize, pat: &str, ci: bool) -> bool {
    pat.chars().enumerate().all(|(k, p)| c.get(i + k).is_some_and(|&x| x == p || (ci && x.eq_ignore_ascii_case(&p))))
}

/// Index after the run of `ch` starting at `i`.
fn digits_run(c: &[char], mut i: usize, ch: char) -> usize {
    while c.get(i) == Some(&ch) {
        i += 1;
    }
    i
}

fn digits_end(c: &[char], mut i: usize) -> usize {
    while c.get(i).is_some_and(|x| x.is_ascii_digit()) {
        i += 1;
    }
    i
}

fn is_digit_at(c: &[char], i: usize) -> bool {
    c.get(i).is_some_and(|x| x.is_ascii_digit())
}

/// `\b(?:A|B(?= [A-Z]))`: each rule is (pattern, needs a " [A-Z]" lookahead, replacement).
fn abbrev(c: &[char], i: usize, rules: &[(&str, bool, &str)]) -> Option<(usize, String)> {
    if !boundary(c, i) {
        return None;
    }
    rules.iter().find_map(|&(pat, upper_after, rep)| {
        let n = pat.len();
        let hit = lit(c, i, pat, false) && (!upper_after || space_then(c, i + n, |x| x.is_ascii_uppercase()));
        hit.then(|| (n, rep.to_string()))
    })
}

/// `(?= [X])`: a space followed by a char satisfying `pred`.
fn space_then(c: &[char], j: usize, pred: fn(&char) -> bool) -> bool {
    c.get(j) == Some(&' ') && c.get(j + 1).is_some_and(pred)
}

/// `\betc\.(?! [A-Z])`, case-insensitive. Like the JS, the `[A-Z]` under the `i` flag matches any letter.
fn etc_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    (boundary(c, i) && lit(c, i, "etc.", true) && !space_then(c, i + 4, |x| x.is_ascii_alphabetic())).then(|| (4, "etc".to_string()))
}

/// `\b(y)eah?\b`, case-insensitive, becomes `$1e'a`: "yeah" → "ye'a". The optional `h` is
/// taken only when a word boundary follows it, as the backtracking JS regex would do.
fn yeah_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    if !boundary(c, i) || !matches!(c.get(i), Some('y' | 'Y')) || !matches!(c.get(i + 1), Some('e' | 'E')) || !matches!(c.get(i + 2), Some('a' | 'A')) {
        return None;
    }
    let has_h = matches!(c.get(i + 3), Some('h' | 'H'));
    let end = if has_h && boundary(c, i + 4) {
        i + 4
    } else if boundary(c, i + 3) {
        i + 3
    } else {
        return None;
    };
    Some((end - i, format!("{}e'a", c[i])))
}

/// Numbers in the JS order: decimal (passed through here; `decimal_words` spells it out later),
/// then year, then clock time. This is the `o()` branch of the TS alternation.
fn number_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    if let Some(end) = decimal_end(c, i) {
        return Some((end - i, c[i..end].iter().collect()));
    }
    let end = year_end(c, i).or_else(|| time_end(c, i))?;
    let text: String = c[i..end].iter().collect();
    Some((end - i, number_word(&text)))
}

/// `\d*\.\d+`: returns the end index of the match at `i`, if any.
fn decimal_end(c: &[char], i: usize) -> Option<usize> {
    let int_end = digits_end(c, i);
    if c.get(int_end) != Some(&'.') || !is_digit_at(c, int_end + 1) {
        return None;
    }
    Some(digits_end(c, int_end + 1))
}

/// `\b\d{4}s?\b`: a four-digit year, optionally plural (`1990s`).
fn year_end(c: &[char], i: usize) -> Option<usize> {
    if !boundary(c, i) || !(0..4).all(|k| is_digit_at(c, i + k)) {
        return None;
    }
    let j = i + 4;
    if c.get(j) == Some(&'s') && boundary(c, j + 1) {
        return Some(j + 1);
    }
    boundary(c, j).then_some(j)
}

/// `(?<!:)\b(?:[1-9]|1[0-2]):[0-5]\d\b(?!:)`: a clock time such as `3:05` or `12:30`.
fn time_end(c: &[char], i: usize) -> Option<usize> {
    if (i > 0 && c[i - 1] == ':') || !boundary(c, i) {
        return None;
    }
    for hour_len in [1usize, 2] {
        let hour_ok = match hour_len {
            1 => matches!(c.get(i), Some('1'..='9')),
            _ => matches!(c.get(i), Some('1')) && matches!(c.get(i + 1), Some('0'..='2')),
        };
        let colon = i + hour_len;
        if !hour_ok || c.get(colon) != Some(&':') {
            continue;
        }
        let minute_ok = matches!(c.get(colon + 1), Some('0'..='5')) && is_digit_at(c, colon + 2);
        let end = colon + 3;
        if minute_ok && boundary(c, end) && c.get(end) != Some(&':') {
            return Some(end);
        }
    }
    None
}

/// Port of `o()`, the number-to-words function for matches above.
fn number_word(e: &str) -> String {
    if e.contains('.') {
        return e.to_string();
    }
    if let Some((h, m)) = e.split_once(':') {
        let (h, m) = (parse_u32(h), parse_u32(m));
        return match m {
            0 => format!("{h} o'clock"),
            1..=9 => format!("{h} oh {m}"),
            _ => format!("{h} {m}"),
        };
    }
    let a = parse_u32(&e[..4]);
    if a < 1100 || a % 1000 < 10 {
        return e.to_string();
    }
    let t = &e[..2];
    let r = parse_u32(&e[2..4]);
    let n = if e.ends_with('s') { "s" } else { "" };
    if a % 1000 >= 100 {
        if r == 0 {
            return format!("{t} hundred{n}");
        }
        if r < 10 {
            return format!("{t} oh {r}{n}");
        }
    }
    format!("{t} {r}{n}")
}

fn parse_u32(s: &str) -> u32 {
    s.parse().unwrap_or(0)
}

/// Port of `g()`: `3.14` → `3 point 1 4`.
fn decimal_words(e: &[char]) -> String {
    let text: String = e.iter().collect();
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let spaced: Vec<String> = frac.chars().map(|ch| ch.to_string()).collect();
    format!("{int} point {}", spaced.join(" "))
}

/// `(?<=\d),(?=\d)`: thousands separators inside numbers are dropped.
fn comma_between_digits_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    (c[i] == ',' && i > 0 && c[i - 1].is_ascii_digit() && is_digit_at(c, i + 1)).then(|| (1, String::new()))
}

const SCALES: [&str; 5] = [" hundred", " thousand", " million", " billion", " trillion"];

/// `[$£]\d+(?:\.\d+)?(?: hundred| thousand| (?:[bm]|tr)illion)*\b` (the second alternative of the
/// JS regex is subsumed by this one, so it is not written out). The JS tries the longest match
/// first and backtracks, so this walks the candidates in that order.
fn money_end(c: &[char], i: usize) -> Option<usize> {
    let int_end = digits_end(c, i + 1);
    if int_end == i + 1 {
        return None;
    }
    let frac_end = (c.get(int_end) == Some(&'.') && is_digit_at(c, int_end + 1)).then(|| digits_end(c, int_end + 1));
    for base in frac_end.into_iter().chain(std::iter::once(int_end)) {
        let mut ends = vec![base];
        let mut p = base;
        while let Some(q) = scale_word_end(c, p) {
            ends.push(q);
            p = q;
        }
        if let Some(&end) = ends.iter().rev().find(|&&e| boundary(c, e)) {
            return Some(end);
        }
    }
    None
}

fn scale_word_end(c: &[char], p: usize) -> Option<usize> {
    SCALES.iter().find(|w| lit(c, p, w, true)).map(|w| p + w.len())
}

fn money_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    if !matches!(c.get(i), Some('$' | '£')) {
        return None;
    }
    let end = money_end(c, i)?;
    let text: String = c[i..end].iter().collect();
    Some((end - i, money_words(&text)))
}

/// Port of `c()`: `$5` → `5 dollars`, `$5.50` → `5 dollars and 50 cents`. Amounts with a
/// scale word ("$5 million") are not numbers to JS, so they take a plural unit and no cents.
fn money_words(e: &str) -> String {
    let mut chars = e.chars();
    let sym = chars.next();
    let rest = chars.as_str();
    let (unit, dollar) = if sym == Some('$') { ("dollar", true) } else { ("pound", false) };
    if !rest.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        return format!("{rest} {unit}s");
    }
    let Some((int, frac)) = rest.split_once('.') else {
        let plural = if rest == "1" { "" } else { "s" };
        return format!("{rest} {unit}{plural}");
    };
    let n: u64 = format!("{frac:0<2}").parse().unwrap_or(0);
    let plural = if int == "1" { "" } else { "s" };
    let minor = match (dollar, n == 1) {
        (true, true) => "cent",
        (true, false) => "cents",
        (false, true) => "penny",
        (false, false) => "pence",
    };
    format!("{int} {unit}{plural} and {n} {minor}")
}

/// `(?<=\d)-(?=\d)` → ` to `, for ranges such as `3-5`.
fn hyphen_range_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    (c[i] == '-' && i > 0 && c[i - 1].is_ascii_digit() && is_digit_at(c, i + 1)).then(|| (1, " to ".to_string()))
}

/// `(?<=\d)S` → ` S`, so `3S` is read as a separate word.
fn digit_capital_s_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    (c[i] == 'S' && i > 0 && c[i - 1].is_ascii_digit()).then(|| (1, " S".to_string()))
}

/// Uppercase consonants: the JS set `[BCDFGHJ-NP-TV-Z]` (vowels and Y-less sets excluded as in JS).
fn is_upper_consonant(ch: char) -> bool {
    matches!(ch, 'B' | 'C' | 'D' | 'F' | 'G' | 'H' | 'J'..='N' | 'P'..='T' | 'V'..='Z')
}

/// `(?<=[BCDFGHJ-NP-TV-Z])'?s\b` → `'S`, so `ABCs` is spelled out letter by letter.
fn consonant_s_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    let prev = i.checked_sub(1).map(|p| c[p])?;
    if !is_upper_consonant(prev) {
        return None;
    }
    if c[i] == '\'' && c.get(i + 1) == Some(&'s') && boundary(c, i + 2) {
        return Some((2, "'S".to_string()));
    }
    (c[i] == 's' && boundary(c, i + 1)).then(|| (1, "'S".to_string()))
}

/// `(?<=X')S\b` → `s`, so `X'S` becomes `X's`.
fn possessive_capital_s_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    (c[i] == 'S' && i >= 2 && c[i - 1] == '\'' && c[i - 2] == 'X' && boundary(c, i + 1)).then(|| (1, "s".to_string()))
}

/// `(?:[A-Za-z]\.){2,} [a-z]` → the dots in the match become `-`, so `U.S. dog` reads as `U-S- dog`.
fn acronym_dots_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    let mut j = i;
    let mut pairs = 0;
    while c.get(j).is_some_and(|x| x.is_ascii_alphabetic()) && c.get(j + 1) == Some(&'.') {
        j += 2;
        pairs += 1;
    }
    if pairs < 2 || c.get(j) != Some(&' ') || !c.get(j + 1).is_some_and(|x| x.is_ascii_lowercase()) {
        return None;
    }
    let end = j + 2;
    let rep: String = c[i..end].iter().map(|&ch| if ch == '.' { '-' } else { ch }).collect();
    Some((end - i, rep))
}

/// `(?<=[A-Z])\.(?=[A-Z])` (case-insensitive): a dot between two letters becomes `-`.
fn letter_dot_letter_rule(c: &[char], i: usize) -> Option<(usize, String)> {
    (c[i] == '.' && i > 0 && c[i - 1].is_ascii_alphabetic() && c.get(i + 1).is_some_and(|x| x.is_ascii_alphabetic())).then(|| (1, "-".to_string()))
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn spells_out_numbers_and_money() {
        assert_eq!(normalize("It costs $5.50 today"), "It costs 5 dollars and 50 cents today");
        assert_eq!(normalize("$1 and £1"), "1 dollar and 1 pound");
        assert_eq!(normalize("$5 million"), "5 million dollars");
        assert_eq!(normalize("3.14"), "3 point 1 4");
        assert_eq!(normalize("1,000,000"), "1000000");
    }

    #[test]
    fn years_and_times() {
        assert_eq!(normalize("in 1905"), "in 19 oh 5");
        assert_eq!(normalize("in 1900"), "in 19 hundred");
        assert_eq!(normalize("in 1990s"), "in 19 90s");
        assert_eq!(normalize("in 2005"), "in 2005");
        assert_eq!(normalize("at 3:05 and 12:00"), "at 3 oh 5 and 12 o'clock");
        assert_eq!(normalize("at 13:30"), "at 13:30");
    }

    #[test]
    fn abbreviations_and_initialisms() {
        assert_eq!(normalize("Dr. Smith"), "Doctor Smith");
        assert_eq!(normalize("Mr. Jones"), "Mister Jones");
        assert_eq!(normalize("Mrs. Lee"), "Mrs Lee");
        assert_eq!(normalize("ABCs"), "ABC'S");
        assert_eq!(normalize("U.S. dog"), "U-S- dog");
        assert_eq!(normalize("NASA.gov"), "NASA-gov");
    }

    #[test]
    fn whitespace_folding() {
        assert_eq!(normalize("  leading and trailing  "), "leading and trailing");
        assert_eq!(normalize("Line one\nLine two."), "Line one\nLine two.");
        assert_eq!(normalize("a\n   \nb"), "a\n\nb");
        assert_eq!(normalize("“hi”"), "\"hi\"");
    }
}
