//! The Rust side of what the author points at on the Live Page: plain-words labels, the selector candidates a Pick
//! tries in order, box rounding, and hit-testing that finds the element under a point, across iframes.
//! The in-page half is `target.js`: an object literal run as `(TARGET_JS).name(args)` through `Realm::eval`.
//!
//! Port of the pure parts of `packages/core/src/live/target.ts` (`labelOf`, `ROLE_WORDS`, `pickTarget`'s candidate
//! list, `roundBox`) plus the page-facing parts of `pickTarget`, `hoverTarget`, `focusedTarget` and `dropTarget`.

use std::time::Duration;

use d2d_api::live::{LiveOption, LiveTarget, TargetKind};
use d2d_cdp::cdp::wait_until;
use d2d_cdp::frames::Realm;
use d2d_cdp::js::Geometry;
use d2d_cdp::locate::{Target, capture_fingerprint, locate, locate_all};
use d2d_cdp::page::Page;
use d2d_types::plan::{Fingerprint, Rect};
use d2d_types::{Result, err};
use serde_json::{Value, json, to_string as json_string};

/// Role names shown to the author, as the TypeScript `ROLE_WORDS` table has them. A role not listed is shown as is.
fn role_word(role: &str) -> Option<&'static str> {
    Some(match role {
        "button" => "button",
        "link" => "link",
        "textbox" => "text field",
        "searchbox" => "search field",
        "combobox" => "dropdown",
        "listbox" => "list",
        "checkbox" => "checkbox",
        "radio" => "radio button",
        "switch" => "switch",
        "slider" => "slider",
        "tab" => "tab",
        "menuitem" => "menu item",
        "option" => "option",
        "heading" => "heading",
        "img" => "image",
        "listitem" => "list item",
        "row" => "row",
        "cell" => "cell",
        "dialog" => "dialog",
        _ => return None,
    })
}

/// Plain words for an element: `button "Save"`, `text field "Search"`, `heading "Tasks"`, or `"Some text"`.
/// With no role word and no name, the tag: `<div>`.
pub fn label_of(role: Option<&str>, name: Option<&str>, tag: &str) -> String {
    let word = match role {
        Some(r) => role_word(r).unwrap_or(r),
        None => "",
    };
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    match (word.is_empty(), name) {
        (false, Some(n)) => format!("{word} \"{n}\""),
        (_, Some(n)) => format!("\"{n}\""),
        (false, None) => word.to_string(),
        (true, None) => format!("<{tag}>"),
    }
}

/// The selector candidates for the element at a Pick, best first, deduplicated keeping the first occurrence:
/// test ids, then the id, then the role and name, then the visible text (short, no quotes or backslashes), then the
/// structural CSS path. The caller keeps the first one that matches exactly one element, and that element is the one
/// picked.
pub fn pick_candidates(test_ids: &[String], id_sel: Option<&str>, fp: &Fingerprint, css: &str) -> Vec<String> {
    let mut out: Vec<String> = test_ids.to_vec();
    out.extend(id_sel.map(str::to_string));
    if let (Some(role), Some(name)) = (&fp.role, &fp.name) {
        // JSON.stringify quotes the name exactly as a selector string needs.
        if let Ok(quoted) = json_string(name) {
            out.push(format!("role={role}[name={quoted}]"));
        }
    }
    if let Some(text) = &fp.text {
        // JavaScript's `length` counts UTF-16 units, and the text must not break the quoting.
        if text.encode_utf16().count() <= 80 && !text.contains(['"', '\\']) {
            out.push(format!("text=\"{text}\""));
        }
    }
    out.push(css.to_string());
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(c.clone()));
    out
}

/// Rounds a box to whole CSS px, halves towards +Infinity as JavaScript's `Math.round` does.
pub fn round_box(b: Rect) -> Rect {
    let r = |v: f64| (v + 0.5).floor();
    Rect { x: r(b.x), y: r(b.y), width: r(b.width), height: r(b.height) }
}

/// The in-page half: an object literal of methods (`describe`, `traits`, `pick`, `focusPoint`, `copyText`,
/// `hasSelection`), run as `(TARGET_JS).name(args)` through `Realm::eval` so that each call is one expression.
const TARGET_JS: &str = include_str!("target.js");

/// How many iframes a point may descend through. A page nests deeper only by accident; past this the point is refused
/// rather than walked forever.
const MAX_FRAME_DEPTH: usize = 8;

/// The document a point is in, and what reaches it from the top page.
struct Spot {
    /// The document the element at the point lives in.
    realm: Realm,
    /// The `>>>` prefix that selects `realm` from the top page: empty for the top page, `"#frame >>> "` one frame down.
    prefix: String,
    /// The element's geometry in `realm`'s viewport.
    geo: Geometry,
}

/// What `pick` reports about the element under a point: its tag and its geometry in its document's viewport.
struct Pick {
    tag: String,
    geo: Geometry,
}

fn parse_pick(v: &Value) -> Option<Pick> {
    let num = |k: &str| v.get(k).and_then(Value::as_f64);
    Some(Pick {
        tag: v.get("tag")?.as_str()?.to_owned(),
        geo: Geometry {
            x: num("x")?,
            y: num("y")?,
            w: num("w")?,
            h: num("h")?,
            visible: true,
            client_left: num("cl")?,
            client_top: num("ct")?,
        },
    })
}

/// The selector parts of an element: its test ids, its id, and its structural CSS path.
struct Described {
    test_ids: Vec<String>,
    id_sel: Option<String>,
    css: String,
}

impl Described {
    /// The selectors to try for an element that is only a frame on the way to a target: test ids, id, then the path.
    fn candidates(&self) -> Vec<String> {
        let mut out = self.test_ids.clone();
        out.extend(self.id_sel.clone());
        out.push(self.css.clone());
        out
    }
}

fn describe(realm: &Realm) -> Result<Described> {
    let v = realm.eval(&format!("({TARGET_JS}).describe(window.__d2d_live_pick)"))?;
    let test_ids = v
        .get("testIds")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    Ok(Described {
        test_ids,
        id_sel: v.get("idSel").and_then(Value::as_str).map(str::to_owned),
        css: v.get("css").and_then(Value::as_str).unwrap_or_default().to_owned(),
    })
}

/// What `traits` says about an element: its tag, its kind, its select options, and its role and name.
struct Traits {
    tag: String,
    kind: TargetKind,
    options: Option<Vec<LiveOption>>,
    role: Option<String>,
    name: Option<String>,
}

fn traits(realm: &Realm) -> Result<Traits> {
    let v = realm.eval(&format!("({TARGET_JS}).traits(window.__d2d_live_pick)"))?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    let kind = match v.get("kind").and_then(Value::as_str) {
        Some("text") => TargetKind::Text,
        Some("select") => TargetKind::Select,
        _ => TargetKind::Other,
    };
    let options = v.get("options").and_then(Value::as_array).map(|list| {
        list.iter()
            .map(|o| LiveOption {
                value: o.get("value").and_then(Value::as_str).unwrap_or_default().to_owned(),
                label: o.get("label").and_then(Value::as_str).unwrap_or_default().to_owned(),
            })
            .collect()
    });
    Ok(Traits { tag: text("tag").unwrap_or_default(), kind, options, role: text("role"), name: text("name") })
}

/// The frame id of the iframe element `window.__d2d_live_pick` in `realm`, as `DOM.describeNode` gives it. It is asked
/// of the realm's own session because the element lives there.
fn frame_id(realm: &Realm) -> Result<Option<String>> {
    let mut params = json!({"expression": "window.__d2d_live_pick", "returnByValue": false});
    if let Some(context) = realm.context {
        params["contextId"] = json!(context);
    }
    let reply = realm.session.call("Runtime.evaluate", params)?;
    let Some(object_id) = reply.pointer("/result/objectId").and_then(Value::as_str) else {
        return Ok(None);
    };
    let node = realm.session.call("DOM.describeNode", json!({"objectId": object_id}))?;
    Ok(node.pointer("/node/frameId").and_then(Value::as_str).map(str::to_owned))
}

/// Whether two realms are the same document: the same CDP session and the same execution context.
fn same_realm(a: &Realm, b: &Realm) -> bool {
    a.session.id == b.session.id && a.context == b.context
}

/// A box in its document's viewport, moved into the top page's viewport.
fn top_box(realm: &Realm, g: Geometry) -> Rect {
    Rect { x: g.x + realm.offset.0, y: g.y + realm.offset.1, width: g.w, height: g.h }
}

/// The element at (x, y) of the top viewport, descending through iframes to the document it is in. `skip` is the
/// element being dragged: it is passed over so that a drop lands on what is under it. With `selectors`, each frame on
/// the way is given the selector that reaches it, so that an element's own selector can be checked from the top page.
fn element_at(page: &Page, x: f64, y: f64, skip: Option<&Target>, selectors: bool) -> Result<Spot> {
    if let Some(dragged) = skip {
        dragged.realm.eval(&format!("window.__d2d_drag = window.__d2d_hits[{}]", dragged.index))?;
    }
    let mut realm = page.top();
    let mut prefix = String::new();
    let (mut x, mut y) = (x, y);
    for _ in 0..=MAX_FRAME_DEPTH {
        let Some(p) = parse_pick(&realm.eval(&format!("({TARGET_JS}).pick({x}, {y})"))?) else {
            return Err(err!("Nothing is at that point"));
        };
        if p.tag != "iframe" {
            return Ok(Spot { realm, prefix, geo: p.geo });
        }
        if selectors {
            let frame = unique_selectors(page, &prefix, &describe(&realm)?.candidates(), &realm)?
                .into_iter()
                .next()
                .ok_or_else(|| err!("No unique selector for the frame at that point"))?;
            prefix = format!("{frame} >>> ");
        }
        let frame = frame_id(&realm)?.ok_or_else(|| err!("That frame cannot be entered"))?;
        let iframe = p.geo;
        let next = page
            .frames()?
            .realm_of(&realm, &frame, iframe)
            .ok_or_else(|| err!("That frame cannot be entered"))?;
        x -= iframe.x + iframe.client_left;
        y -= iframe.y + iframe.client_top;
        realm = next;
    }
    Err(err!("Frames nest too deeply at that point"))
}

/// The candidates that pick out exactly the element at `realm`'s `__d2d_live_pick`, each as a full selector (`prefix`
/// included), in candidate order. A candidate is kept only when it matches one element on the page and that element is
/// the picked one, which is what makes a recorded selector replay to the same element.
fn unique_selectors(page: &Page, prefix: &str, cands: &[String], realm: &Realm) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for c in cands {
        let sel = format!("{prefix}{c}");
        let Some(m) = locate_all(page, &sel)? else {
            continue;
        };
        let [hit] = m.hits.as_slice() else {
            continue;
        };
        if !same_realm(&m.realm, realm) {
            continue;
        }
        let is_picked = m.realm.eval(&format!("window.__d2d_hits[{}] === window.__d2d_live_pick", hit.index))?;
        if is_picked == Value::Bool(true) {
            out.push(sel);
        }
    }
    Ok(out)
}

/// The Live Page target at (x, y) for a Pick: the element there, the selector that finds exactly that element (the
/// first one) and any others that do, its fingerprint, its box and its label. `skip` is the element being dragged, which
/// a drop passes over. Port of `pickTarget` in target.ts.
pub fn pick_target(page: &Page, x: f64, y: f64, skip: Option<&Target>) -> Result<LiveTarget> {
    let spot = element_at(page, x, y, skip, true)?;
    let d = describe(&spot.realm)?;
    let t = traits(&spot.realm)?;
    let css = format!("{}{}", spot.prefix, d.css);
    let Some(m) = locate_all(page, &css)? else {
        return Err(err!("That element has no box"));
    };
    let Some(hit) = m.hits.first() else {
        return Err(err!("That element has no box"));
    };
    let target = Target { realm: m.realm.clone(), index: hit.index, rect: hit.rect, selector: css };
    let fp = capture_fingerprint(&target)?;
    let boxed = round_box(hit.rect);
    let cands = pick_candidates(&d.test_ids, d.id_sel.as_deref(), &fp, &d.css);
    let mut selectors = unique_selectors(page, &spot.prefix, &cands, &spot.realm)?;
    if selectors.is_empty() {
        return Err(err!("No selector matches exactly one element there; pick another point"));
    }
    let selector = selectors.remove(0);
    let label = label_of(
        fp.role.as_deref().or(t.role.as_deref()),
        fp.name.as_deref().or(t.name.as_deref()),
        &t.tag,
    );
    Ok(LiveTarget {
        rect: boxed,
        selector,
        alternatives: selectors,
        fingerprint: fp,
        label,
        kind: t.kind,
        options: t.options,
    })
}

/// The target under (x, y) for a hover: its box, label and kind, with no selector. A hover needs no selector, so an
/// element that cannot be selected is still hoverable. Port of `hoverTarget` in target.ts; `None` when nothing can be
/// described there.
pub fn hover_target(page: &Page, x: f64, y: f64) -> Result<Option<LiveTarget>> {
    let Ok(spot) = element_at(page, x, y, None, false) else {
        return Ok(None);
    };
    let rect = round_box(top_box(&spot.realm, spot.geo));
    let t = traits(&spot.realm)?;
    let label = label_of(t.role.as_deref(), t.name.as_deref(), &t.tag);
    Ok(Some(LiveTarget {
        rect,
        selector: String::new(),
        alternatives: Vec::new(),
        fingerprint: Fingerprint {
            role: t.role,
            name: t.name,
            text: None,
            test_id: None,
            tag: t.tag,
            rect,
        },
        label,
        kind: t.kind,
        options: t.options,
    }))
}

/// The focused element as a target, for a key or typed text that starts a field the author did not click. The focus
/// is found in JavaScript (`focusPoint`, through same-origin frames) and picked at its point. `None` when nothing has
/// focus or the focus cannot be picked.
pub fn focused_target(page: &Page) -> Option<LiveTarget> {
    let at = page.top().eval(&format!("({TARGET_JS}).focusPoint()")).ok()?;
    let x = at.get("x")?.as_f64()?;
    let y = at.get("y")?.as_f64()?;
    pick_target(page, x, y, None).ok()
}

/// The target a dragged element was dropped on at (x, y), or `None` when it was dropped on itself or on nothing
/// pickable. The dragged element is found again by its selector (it may have moved during the drag) and passed over.
/// Port of `dropTarget` in target.ts.
pub fn drop_target(page: &Page, from: &LiveTarget, x: f64, y: f64) -> Option<LiveTarget> {
    let dragged = wait_until(Duration::from_millis(500), || locate(page, &from.selector).ok().flatten())?;
    let to = pick_target(page, x, y, Some(&dragged)).ok();
    let _ = dragged.realm.eval("delete window.__d2d_drag");
    to.filter(|t| t.selector != from.selector)
}

/// The text the selected element shows, read back for a Teacher: a field's value, else its visible text. Waits up to a
/// second for the selector to match, since a field may still be rendering.
pub fn field_value(page: &Page, selector: &str) -> Option<String> {
    let m = wait_until(Duration::from_millis(1000), || {
        locate_all(page, selector).ok().flatten().filter(|m| !m.hits.is_empty())
    })?;
    let hit = m.hits.first()?;
    let text = m
        .realm
        .eval(&format!(
            "((e) => e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement ? e.value : e.innerText)(window.__d2d_hits[{}])",
            hit.index
        ))
        .ok()?;
    text.as_str().map(str::to_owned)
}

/// The text the author selected on the page (see `copyText` in `target.js`). Empty when nothing is selected.
pub fn copy_text(page: &Page) -> Result<String> {
    let v = page.top().eval(&format!("({TARGET_JS}).copyText()"))?;
    Ok(v.as_str().unwrap_or_default().to_owned())
}

/// Whether the top page has a non-blank text selection. A drag over selected text selects rather than moves a card.
pub fn has_selection(page: &Page) -> bool {
    matches!(page.top().eval(&format!("({TARGET_JS}).hasSelection()")), Ok(Value::Bool(true)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(role: Option<&str>, name: Option<&str>, text: Option<&str>) -> Fingerprint {
        Fingerprint {
            role: role.map(str::to_string),
            name: name.map(str::to_string),
            text: text.map(str::to_string),
            test_id: None,
            tag: "button".into(),
            rect: Rect::default(),
        }
    }

    #[test]
    fn labels_use_role_word_and_name() {
        assert_eq!(label_of(Some("button"), Some("Save"), "button"), "button \"Save\"");
        assert_eq!(label_of(Some("textbox"), Some(" Search "), "input"), "text field \"Search\"");
        assert_eq!(label_of(Some("combobox"), None, "select"), "dropdown");
        assert_eq!(label_of(None, Some("Some text"), "p"), "\"Some text\"");
        assert_eq!(label_of(Some("widget"), None, "div"), "widget", "unknown roles are shown as they are");
        assert_eq!(label_of(None, Some("   "), "div"), "<div>", "a blank name is no name");
        assert_eq!(label_of(None, None, "div"), "<div>");
    }

    #[test]
    fn candidates_are_ordered_and_deduplicated() {
        let c = pick_candidates(
            &["[data-testid=\"save\"]".into()],
            Some("#save"),
            &fp(Some("button"), Some("Save"), Some("Save")),
            "button:nth-of-type(2)",
        );
        assert_eq!(
            c,
            vec![
                "[data-testid=\"save\"]",
                "#save",
                "role=button[name=\"Save\"]",
                "text=\"Save\"",
                "button:nth-of-type(2)",
            ]
        );
        let dup = pick_candidates(&[], Some("#x"), &fp(None, None, None), "#x");
        assert_eq!(dup, vec!["#x"]);
    }

    #[test]
    fn text_candidate_is_skipped_when_unsafe_or_long() {
        let quoted = pick_candidates(&[], None, &fp(None, None, Some("say \"hi\"")), "p");
        assert_eq!(quoted, vec!["p"]);
        let long = "x".repeat(81);
        let c = pick_candidates(&[], None, &fp(None, None, Some(&long)), "p");
        assert_eq!(c, vec!["p"]);
        let exactly = "x".repeat(80);
        let c = pick_candidates(&[], None, &fp(None, None, Some(&exactly)), "p");
        assert_eq!(c.len(), 2, "80 UTF-16 units is allowed");
    }

    #[test]
    fn boxes_round_halves_up_like_javascript() {
        let r = round_box(Rect { x: 0.5, y: -0.5, width: 10.4, height: 2.5 });
        assert_eq!(r, Rect { x: 1.0, y: 0.0, width: 10.0, height: 3.0 });
    }
}
