//! Selectors against an Android hierarchy. The same spelling as on the web where it means the same thing:
//! `text=`, `role=…[name=…]`, `>> nth=`; plus `id=` (resource-id, also `#save`), `desc=` (content-desc) and
//! `class=`. Parts joined by ` >> ` search inside the previous part's matches.

use d2d_types::plan::Fingerprint;
use d2d_types::{Result, err};

use crate::hierarchy::{Hierarchy, Node};

#[derive(Clone, Debug, PartialEq)]
enum Text {
    /// Case-insensitive, anywhere in the value (`text=Pay`, `[name="pay"]`).
    Contains(String),
    /// Exactly the value (`text="Pay now"`, `[name="Pay now"s]`).
    Exact(String),
}

impl Text {
    /// `quoted_exact`: a quoted value without the `s` suffix is exact (`text="…"`) rather than a
    /// case-insensitive substring (`[name="…"]`), as on the web.
    fn parse(raw: &str, quoted_exact: bool) -> Text {
        let raw = raw.trim();
        let (body, strict) = match raw.strip_suffix('s') {
            Some(b) if b.len() >= 2 && b.starts_with('"') && b.ends_with('"') => (b, true),
            _ => (raw, false),
        };
        if body.len() >= 2 && body.starts_with('"') && body.ends_with('"') {
            let inner = unquote(&body[1..body.len() - 1]);
            if strict || quoted_exact { Text::Exact(inner) } else { Text::Contains(inner.to_lowercase()) }
        } else {
            Text::Contains(body.to_lowercase())
        }
    }

    fn matches(&self, v: &str) -> bool {
        match self {
            Text::Contains(t) => !v.is_empty() && v.to_lowercase().contains(t.as_str()),
            Text::Exact(t) => v.trim() == t.trim(),
        }
    }
}

fn unquote(s: &str) -> String {
    s.replace("\\\"", "\"").replace("\\\\", "\\")
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Id(String),
    Desc(Text),
    Text(Text),
    Role(String, Option<Text>),
    Class(String),
    Nth(i64),
}

fn parse_part(p: &str) -> Result<Part> {
    let p = p.trim();
    if let Some(id) = p.strip_prefix('#') {
        return Ok(Part::Id(id.to_string()));
    }
    let Some((kind, value)) = p.split_once('=') else {
        return Err(err!(
            "\"{p}\" is not an Android selector: use id=…, text=…, desc=…, role=…[name=\"…\"] or class=…"
        ));
    };
    Ok(match kind.trim() {
        "id" => Part::Id(value.trim().trim_matches('"').to_string()),
        "desc" => Part::Desc(Text::parse(value, true)),
        "text" => Part::Text(Text::parse(value, true)),
        "class" => Part::Class(value.trim().trim_matches('"').to_string()),
        "nth" => Part::Nth(value.trim().parse().map_err(|_| err!("nth needs a number: \"{p}\""))?),
        "role" => {
            let value = value.trim();
            match value.split_once('[') {
                None => Part::Role(value.to_string(), None),
                Some((role, attr)) => {
                    let attr = attr.strip_suffix(']').ok_or_else(|| err!("Unclosed [ in \"{p}\""))?;
                    let (k, v) = attr.split_once('=').ok_or_else(|| err!("Expected [name=\"…\"] in \"{p}\""))?;
                    if k.trim() != "name" {
                        return Err(err!("Only [name=…] is supported on Android, not [{}] in \"{p}\"", k.trim()));
                    }
                    Part::Role(role.trim().to_string(), Some(Text::parse(v, false)))
                }
            }
        }
        other => return Err(err!("Unknown selector kind \"{other}=\" in \"{p}\"")),
    })
}

/// Splits on ` >> ` outside quotes.
fn split_chain(sel: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    let b = sel.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' if i == 0 || b[i - 1] != b'\\' => quoted = !quoted,
            b'>' if !quoted && sel[i..].starts_with(">>") => {
                parts.push(&sel[start..i]);
                i += 2;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&sel[start..]);
    parts.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

fn node_matches(n: &Node, part: &Part) -> bool {
    match part {
        Part::Id(id) => !n.resource_id.is_empty() && (n.resource_id == *id || n.short_id() == id),
        Part::Desc(t) => t.matches(&n.content_desc),
        Part::Text(t) => t.matches(&n.text) || (n.text.is_empty() && t.matches(&n.content_desc)),
        Part::Role(r, name) => n.role() == r && name.as_ref().is_none_or(|t| t.matches(n.name())),
        Part::Class(c) => n.class == *c || n.short_class() == c,
        Part::Nth(_) => true,
    }
}

/// Visible nodes `selector` matches, in document order. An unknown spelling is an error, not an empty match.
pub fn query(h: &Hierarchy, screen: (f64, f64), selector: &str) -> Result<Vec<usize>> {
    let parts: Vec<Part> = split_chain(selector).into_iter().map(parse_part).collect::<Result<_>>()?;
    if parts.is_empty() {
        return Err(err!("Empty selector"));
    }
    let mut current: Option<Vec<usize>> = None;
    for part in &parts {
        if let Part::Nth(k) = part {
            let list = current.take().unwrap_or_default();
            let idx = if *k < 0 { list.len() as i64 + k } else { *k };
            current = Some(usize::try_from(idx).ok().and_then(|i| list.get(i).copied()).into_iter().collect());
            continue;
        }
        let scope = current.take();
        let found: Vec<usize> = h
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                n.visible_in(screen)
                    && node_matches(n, part)
                    && scope.as_ref().is_none_or(|s| s.iter().any(|&a| a != *i && h.is_within(*i, a)))
            })
            .map(|(i, _)| i)
            .collect();
        current = Some(found);
    }
    Ok(current.unwrap_or_default())
}

/// The traits that find a node again after its selector stops matching.
pub fn fingerprint(n: &Node) -> Fingerprint {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    Fingerprint {
        role: Some(n.role().to_string()),
        name: some(n.name()),
        text: some(&n.text),
        test_id: some(n.short_id()),
        tag: n.short_class().to_string(),
        rect: n.bounds,
    }
}

/// A selector for the node `fp` describes, closest to where it was last seen; `None` when nothing fits.
/// Stable traits first: resource-id, then role and name, then exact text.
pub fn find_by_fingerprint(h: &Hierarchy, screen: (f64, f64), original: &str, fp: &Fingerprint) -> Option<String> {
    let q = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut candidates = Vec::new();
    if let Some(id) = &fp.test_id {
        candidates.push(format!("id={id}"));
    }
    if let (Some(role), Some(name)) = (&fp.role, &fp.name) {
        candidates.push(format!("role={role}[name={}s]", q(name)));
    }
    if let Some(text) = &fp.text {
        candidates.push(format!("text={}", q(text)));
    }
    let (cx, cy) = (fp.rect.x + fp.rect.width / 2.0, fp.rect.y + fp.rect.height / 2.0);
    for c in candidates {
        let Ok(hits) = query(h, screen, &c) else { continue };
        let best = hits.iter().copied().enumerate().min_by(|&(_, a), &(_, b)| {
            let d = |i: usize| {
                let (x, y) = h.nodes[i].centre();
                (x - cx).hypot(y - cy)
            };
            d(a).total_cmp(&d(b))
        });
        if let Some((k, _)) = best {
            let sel = if hits.len() > 1 { format!("{c} >> nth={k}") } else { c };
            if sel != original {
                return Some(sel);
            }
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> (f64, f64) {
        (1080.0, 2400.0)
    }

    fn h() -> Hierarchy {
        Hierarchy::parse(include_str!("../tests/fixtures/shop.xml")).unwrap()
    }

    fn texts(h: &Hierarchy, sel: &str) -> Vec<String> {
        query(h, screen(), sel).unwrap().into_iter().map(|i| h.nodes[i].name().to_string()).collect()
    }

    #[test]
    fn text_contains_and_exact() {
        let h = h();
        assert_eq!(texts(&h, "text=pay"), vec!["Pay now", "Pay later"]);
        assert_eq!(texts(&h, "text=\"Pay now\""), vec!["Pay now"]);
        assert!(texts(&h, "text=\"Pay\"").is_empty());
    }

    #[test]
    fn ids_desc_roles_and_classes() {
        let h = h();
        assert_eq!(query(&h, screen(), "id=email").unwrap().len(), 1);
        assert_eq!(query(&h, screen(), "#email").unwrap(), query(&h, screen(), "id=com.example.shop:id/email").unwrap());
        assert_eq!(texts(&h, "desc=Open cart"), vec!["Open cart"]);
        assert_eq!(texts(&h, "role=button[name=\"Pay now\"s]"), vec!["Pay now"]);
        assert_eq!(texts(&h, "role=textbox"), vec!["Email"]);
        assert_eq!(query(&h, screen(), "class=Button").unwrap().len(), 2);
    }

    #[test]
    fn chains_scope_and_nth_picks() {
        let h = h();
        assert_eq!(texts(&h, "id=list >> text=Socks"), vec!["Socks"]);
        assert!(texts(&h, "id=toolbar >> text=Socks").is_empty());
        assert_eq!(texts(&h, "text=pay >> nth=1"), vec!["Pay later"]);
        assert_eq!(texts(&h, "text=pay >> nth=-1"), vec!["Pay later"]);
    }

    #[test]
    fn web_only_selectors_are_errors() {
        assert!(query(&h(), screen(), "div.card > button").is_err());
        assert!(query(&h(), screen(), "role=button[aria-pressed=true]").is_err());
    }

    #[test]
    fn offscreen_nodes_do_not_match() {
        assert!(texts(&h(), "text=Hidden below").is_empty());
    }

    #[test]
    fn fingerprints_find_a_moved_node() {
        let h = h();
        let i = query(&h, screen(), "text=\"Pay now\"").unwrap()[0];
        let mut fp = fingerprint(&h.nodes[i]);
        assert_eq!(fp.role.as_deref(), Some("button"));
        // The id was renamed in the app; role and name still find it.
        fp.test_id = Some("old_pay".into());
        assert_eq!(find_by_fingerprint(&h, screen(), "id=old_pay", &fp).as_deref(), Some("role=button[name=\"Pay now\"s]"));
    }
}
