//! Port of `packages/studio/src/router.ts`: hash routes, `#/project/:id` and `#/demo/:id`.
//!
//! Hash routing (not history) so the Studio server needs no route fallback: it serves one `index.html`.

use wasm_bindgen::JsCast;
use web_sys::EventTarget;

use crate::dom::{listen, window};
use crate::rt::Signal;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// `projects` shows one Project at a time; without an id it shows the first.
    Projects { project_id: Option<String> },
    Demo { demo_id: String },
}

/// Parse `location.hash`. Anything unrecognised is the projects route with no id.
pub fn parse_route(hash: &str) -> Route {
    if let Some(id) = segment(hash, "#/demo/") {
        return Route::Demo { demo_id: id };
    }
    if let Some(id) = segment(hash, "#/project/") {
        return Route::Projects { project_id: Some(id) };
    }
    Route::Projects { project_id: None }
}

/// The decoded id after `prefix`, when it is exactly one non-empty path segment.
/// A malformed escape (`%zz`) makes JS `decodeURIComponent` throw; here it is treated as an unknown route,
/// so a bad bookmark shows the projects list instead of a blank screen.
fn segment(hash: &str, prefix: &str) -> Option<String> {
    let rest = hash.strip_prefix(prefix)?;
    if rest.is_empty() || rest.contains('/') {
        return None;
    }
    percent_decode(rest)
}

pub fn demo_href(demo_id: &str) -> String {
    format!("#/demo/{}", percent_encode(demo_id))
}

pub fn project_href(project_id: &str) -> String {
    format!("#/project/{}", percent_encode(project_id))
}

/// `encodeURIComponent`: everything except `A-Z a-z 0-9 - _ . ! ~ * ' ( )` becomes `%XX` per UTF-8 byte.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `decodeURIComponent`: `%XX` sequences decoded as UTF-8; `None` for a malformed escape or invalid UTF-8.
pub fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

thread_local! {
    /// The route on screen, seeded from the URL and kept in step by the `hashchange` listener from `install`.
    static ROUTE: Signal<Route> = Signal::new(parse_route(&current_hash()));
}

/// The route on screen. Reading it inside an effect or region subscribes to navigation.
pub fn route() -> Route {
    ROUTE.with(|r| r.get())
}

/// Follows `hashchange` so the route signal tracks the address bar. Call once at startup.
pub fn install() {
    let Some(win) = window() else { return };
    listen(win.unchecked_ref::<EventTarget>(), "hashchange", |_| {
        ROUTE.with(|r| r.set(parse_route(&current_hash())));
    });
}

fn current_hash() -> String {
    window().and_then(|w| w.location().hash().ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_route() {
        assert_eq!(parse_route("#/demo/abc"), Route::Demo { demo_id: "abc".into() });
        assert_eq!(parse_route("#/project/p1"), Route::Projects { project_id: Some("p1".into()) });
        assert_eq!(parse_route(""), Route::Projects { project_id: None });
        assert_eq!(parse_route("#/"), Route::Projects { project_id: None });
        assert_eq!(parse_route("#/project/"), Route::Projects { project_id: None });
        assert_eq!(parse_route("#/demo/a/b"), Route::Projects { project_id: None });
        assert_eq!(parse_route("#/demo"), Route::Projects { project_id: None });
    }

    #[test]
    fn ids_are_decoded() {
        assert_eq!(parse_route("#/demo/a%20b%2Fc"), Route::Demo { demo_id: "a b/c".into() });
        assert_eq!(parse_route("#/demo/%E2%9C%93"), Route::Demo { demo_id: "✓".into() });
    }

    #[test]
    fn bad_escape_falls_back_to_projects() {
        assert_eq!(parse_route("#/demo/%zz"), Route::Projects { project_id: None });
        assert_eq!(parse_route("#/demo/%"), Route::Projects { project_id: None });
        assert_eq!(parse_route("#/demo/%C3"), Route::Projects { project_id: None }, "invalid UTF-8");
    }

    #[test]
    fn hrefs_round_trip_through_parse() {
        for id in ["plain", "with space", "a/b?c#d", "ünï", "x%y"] {
            assert_eq!(parse_route(&demo_href(id)), Route::Demo { demo_id: id.into() });
            assert_eq!(parse_route(&project_href(id)), Route::Projects { project_id: Some(id.into()) });
        }
    }

    #[test]
    fn encode_matches_encode_uri_component() {
        assert_eq!(percent_encode("a-b_c.d!e~f*g'h(i)"), "a-b_c.d!e~f*g'h(i)");
        assert_eq!(percent_encode("a b/c?"), "a%20b%2Fc%3F");
        assert_eq!(percent_encode("é"), "%C3%A9");
    }
}
