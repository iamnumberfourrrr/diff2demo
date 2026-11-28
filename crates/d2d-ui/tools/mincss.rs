//! CSS concatenator + minifier for the Studio build (std only; `scripts/build-ui.sh` compiles it with plain `rustc`).
//!
//! Usage: `mincss FILE...` writes the minified concatenation to stdout. It strips comments, collapses whitespace,
//! drops whitespace around `{ } ; ,` and a `;` before `}`. It never touches whitespace around `:`, `+`, `>`, `~`
//! or inside parentheses/strings, because `a :hover`, `calc(1px + 2px)` and `(min-width: 600px)` differ without it.
//! Gzip recovers what a smarter minifier would save, so correctness wins over the last few bytes.

use std::io::Write;

fn minify(src: &str) -> String {
    let b = src.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    let mut paren = 0usize;
    let mut pending_space = false;
    while i < b.len() {
        let c = b[i];
        match c {
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                pending_space = true;
            }
            b'"' | b'\'' => {
                flush(&mut out, &mut pending_space);
                let quote = c;
                out.push(c);
                i += 1;
                while i < b.len() {
                    out.push(b[i]);
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(b[i + 1]);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    if b[i - 1] == quote {
                        break;
                    }
                }
            }
            b' ' | b'\t' | b'\n' | b'\r' => {
                pending_space = true;
                i += 1;
            }
            b'{' | b'}' | b';' | b',' if paren == 0 => {
                pending_space = false;
                if c == b'}' && out.last() == Some(&b';') {
                    out.pop();
                }
                out.push(c);
                i += 1;
                // Whitespace after these is never significant.
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
            }
            _ => {
                if c == b'(' {
                    paren += 1;
                } else if c == b')' {
                    paren = paren.saturating_sub(1);
                }
                flush(&mut out, &mut pending_space);
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Emit one space for collapsed whitespace, but never at the start or right after a `{ } ; ,` separator.
fn flush(out: &mut Vec<u8>, pending: &mut bool) {
    if *pending && !matches!(out.last(), None | Some(b'{') | Some(b'}') | Some(b';') | Some(b',')) {
        out.push(b' ');
    }
    *pending = false;
}

fn main() {
    let mut out = String::new();
    for path in std::env::args().skip(1) {
        match std::fs::read_to_string(&path) {
            Ok(text) => out.push_str(&minify(&text)),
            Err(e) => {
                eprintln!("mincss: {path}: {e}");
                std::process::exit(1);
            }
        }
    }
    if std::io::stdout().write_all(out.as_bytes()).is_err() {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::minify;

    #[test]
    fn strips_comments_and_whitespace() {
        assert_eq!(minify("a  {\n  color : red ;\n  margin: 0 ;\n}\n/* x */ b , c { top:0 }"), "a{color : red;margin: 0}b,c{top:0}");
    }

    #[test]
    fn keeps_significant_spaces() {
        assert_eq!(minify("a :hover > b { width: calc(1px + 2px) }"), "a :hover > b{width: calc(1px + 2px)}");
        assert_eq!(minify("@media (min-width: 600px) { a{b:c} }"), "@media (min-width: 600px){a{b:c}}");
    }

    #[test]
    fn strings_are_untouched() {
        assert_eq!(minify("a::before { content: \"a  /* b */ ;\" }"), "a::before{content: \"a  /* b */ ;\"}");
    }
}
