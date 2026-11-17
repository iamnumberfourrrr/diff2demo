//! Selector resolution (with `>>>` frame entry), fingerprints, and the accessibility outline `observe` reads.
//!
//! A selector is a `>>>`-separated list of frames followed by an inner selector. Each frame part names an iframe,
//! and the inner part is a `>>` chain of steps (CSS, `text=`, `role=`, `nth=`) that runs inside the last frame.
//! The steps are evaluated in the page (see `js.rs`), so one round trip returns every match with its geometry.

use d2d_types::plan::{Fingerprint, Rect};
use d2d_types::{Result, err};
use serde_json::{Value, json};

use crate::frames::Realm;
use crate::js::{aria_expr, fingerprint_expr, parse_hits, query_expr, Geometry};
use crate::page::{Page, eval_in};

/// The outline `observe` returns is cut here: the model that reads it has a context budget.
const OBSERVE_LIMIT: usize = 12_000;

/// Splits `a >>> b >>> c` into the frame chain `[a, b]` and the inner selector `c`.
pub fn split_frames(selector: &str) -> (Vec<&str>, &str) {
    let mut parts: Vec<&str> = selector.split(">>>").map(str::trim).collect();
    let inner = parts.pop().unwrap_or("");
    (parts, inner)
}

/// One match of a selector: its index into the realm's `window.__d2d_hits`, its box in top-page viewport
/// coordinates, and whether it is visible.
#[derive(Clone, Debug)]
pub struct Hit {
    pub index: usize,
    pub rect: Rect,
    pub visible: bool,
}

/// Every match of a selector, with the realm (document) they live in.
pub struct Matches {
    pub realm: Realm,
    pub hits: Vec<Hit>,
}

/// The first visible match of a selector, ready to act on. `index` is valid only until the next query in `realm`.
pub struct Target {
    pub realm: Realm,
    pub index: usize,
    pub rect: Rect,
    pub selector: String,
}

/// All matches of `selector` (visible or not) inside its `>>>` frames. `None` when a frame is not on the page yet.
pub fn locate_all(page: &Page, selector: &str) -> Result<Option<Matches>> {
    let (frames, inner) = split_frames(selector);
    let Some(realm) = enter(page, &frames)? else {
        return Ok(None);
    };
    let geoms = parse_hits(&realm.eval(&query_expr(&split_chain(inner)))?);
    let hits = geoms
        .iter()
        .enumerate()
        .map(|(index, g)| Hit { index, rect: top_rect(&realm, g), visible: g.visible })
        .collect();
    Ok(Some(Matches { realm, hits }))
}

/// The first visible element a selector matches. Matches Playwright's `locate` (`filter({visible})` then `first`).
pub fn locate(page: &Page, selector: &str) -> Result<Option<Target>> {
    let Some(Matches { realm, hits }) = locate_all(page, selector)? else {
        return Ok(None);
    };
    Ok(hits.into_iter().find(|h| h.visible).map(|h| Target {
        realm,
        index: h.index,
        rect: h.rect,
        selector: selector.to_owned(),
    }))
}

/// Identifying traits of a located element, so it can be found again after its selector stops matching.
/// Role and name are the computed ones (`js.rs`), as Playwright's aria snapshot gives them.
pub fn capture_fingerprint(target: &Target) -> Result<Fingerprint> {
    let v = target.realm.eval(&fingerprint_expr(target.index))?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    Ok(Fingerprint {
        tag: text("tag").unwrap_or_default(),
        role: text("role"),
        name: text("name"),
        test_id: text("testId"),
        text: text("text"),
        // The box is rounded so a sub-pixel layout change does not make the fingerprint stale.
        rect: Rect {
            x: target.rect.x.round(),
            y: target.rect.y.round(),
            width: target.rect.width.round(),
            height: target.rect.height.round(),
        },
    })
}

/// Finds the element a fingerprint describes, keeping the original selector's frame chain. Stable traits are tried
/// first (test id, then role and name, then exact text). Among several matches the one closest to where it was last
/// seen wins. Returns a selector for it, or `None`.
pub fn find_by_fingerprint(page: &Page, original: &str, fp: &Fingerprint) -> Result<Option<String>> {
    let (frames, _) = split_frames(original);
    let prefix: String = frames.iter().map(|f| format!("{f} >>> ")).collect();
    let mut candidates: Vec<String> = Vec::new();
    if let Some(id) = &fp.test_id {
        for attr in ["data-testid", "data-test", "data-qa"] {
            candidates.push(format!("[{attr}={}]", json!(id)));
        }
    }
    if let (Some(role), Some(name)) = (&fp.role, &fp.name) {
        candidates.push(format!("role={role}[name={}s]", json!(name)));
    }
    if let Some(text) = &fp.text {
        candidates.push(format!("{} >> text={}", fp.tag, json!(text)));
        candidates.push(format!("text={}", json!(text)));
    }
    if let (Some(role), None, Some(text)) = (&fp.role, &fp.name, &fp.text) {
        candidates.push(format!("role={role} >> text={}", json!(text)));
    }
    let cx = fp.rect.x + fp.rect.width / 2.0;
    let cy = fp.rect.y + fp.rect.height / 2.0;
    for c in candidates {
        // A candidate that cannot be resolved (frame missing, bad syntax) simply does not match.
        let Ok(Some(m)) = locate_all(page, &format!("{prefix}{c}")) else {
            continue;
        };
        let n = m.hits.len();
        let mut best: Option<(usize, f64)> = None;
        for h in &m.hits {
            if h.rect.width == 0.0 || h.rect.height == 0.0 {
                continue;
            }
            let d = (h.rect.x + h.rect.width / 2.0 - cx).hypot(h.rect.y + h.rect.height / 2.0 - cy);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((h.index, d));
            }
        }
        if let Some((i, _)) = best {
            return Ok(Some(if n > 1 { format!("{prefix}{c} >> nth={i}") } else { format!("{prefix}{c}") }));
        }
    }
    Ok(None)
}

/// The accessibility outline of the document a selector points into (the top document with no frames), for
/// `observe` and the snapshot. Never fails: an error is written into the text, as the TypeScript does, so the
/// model sees why the tree is missing.
pub fn observe(page: &Page, selector: Option<&str>) -> String {
    let frames = selector.map(|s| split_frames(s).0).unwrap_or_default();
    let tree = match enter(page, &frames) {
        Ok(Some(realm)) => match realm.eval(&aria_expr()) {
            Ok(v) => v.as_str().unwrap_or_default().to_owned(),
            Err(e) => format!("(no accessibility snapshot: {e})"),
        },
        Ok(None) => format!("(no accessibility snapshot: no frame for {})", selector.unwrap_or("")),
        Err(e) => format!("(no accessibility snapshot: {e})"),
    };
    if tree.chars().count() > OBSERVE_LIMIT {
        let cut: String = tree.chars().take(OBSERVE_LIMIT).collect();
        format!("{cut}\n…[truncated]")
    } else {
        tree
    }
}

/// The realm a frame chain ends in: the top document, entered through the first match of each frame part.
/// `None` when a frame part matches nothing or its iframe is not attached yet.
fn enter(page: &Page, frames: &[&str]) -> Result<Option<Realm>> {
    let mut realm = page.top();
    for f in frames {
        let hits = parse_hits(&realm.eval(&query_expr(&split_chain(f)))?);
        let Some(&iframe) = hits.first() else {
            return Ok(None);
        };
        let Some(frame_id) = element_frame_id(&realm, 0)? else {
            return Err(err!("{f} is not an iframe"));
        };
        let Some(next) = page.frames()?.realm_of(&realm, &frame_id, iframe) else {
            return Ok(None);
        };
        realm = next;
    }
    Ok(Some(realm))
}

/// The frame id of the iframe element at `index` in the realm's last query. `DOM.describeNode` gives it, and it is
/// asked of the realm's own session because the element lives there.
fn element_frame_id(realm: &Realm, index: usize) -> Result<Option<String>> {
    let element = eval_in(&realm.session, realm.context, &format!("window.__d2d_hits[{index}]"), false)?;
    let Some(object_id) = element.get("objectId").and_then(Value::as_str) else {
        return Ok(None);
    };
    let node = realm.session.call("DOM.describeNode", json!({"objectId": object_id}))?;
    Ok(node.pointer("/node/frameId").and_then(Value::as_str).map(str::to_owned))
}

/// A geometry in its realm's viewport, moved to the top page's viewport.
pub(crate) fn top_rect(realm: &Realm, g: &Geometry) -> Rect {
    Rect {
        x: realm.offset.0 + g.x,
        y: realm.offset.1 + g.y,
        width: g.w,
        height: g.h,
    }
}

/// Splits a `>>` chain into its steps. A `>>` inside quotes or brackets does not split, so `text="a >> b"` stays whole.
fn split_chain(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            cur.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            '[' | '(' => {
                depth += 1;
                cur.push(c);
            }
            ']' | ')' => {
                depth = depth.saturating_sub(1);
                cur.push(c);
            }
            '>' if depth == 0 && chars.peek() == Some(&'>') => {
                chars.next();
                parts.push(cur.trim().to_owned());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    parts.push(cur.trim().to_owned());
    parts
}
