//! Every selector form the engine accepts, checked by the box it resolves to, and fingerprint relocation.
//! Each test skips with a note when no Chrome is found.

mod common;

use std::thread;
use std::time::{Duration, Instant};

use d2d_cdp::browser::{Session, SessionOptions, open_session};
use d2d_cdp::locate::{Target, capture_fingerprint, find_by_fingerprint, locate, locate_all};
use d2d_types::config::{BrowserConfig, BrowserSource, Viewport};
use serde_json::json;

const PAGE: &str = r#"<!doctype html><html><body style="margin:0">
<button id="go">Go</button>
<button id="count">Count</button>
<button id="mod">Mod</button>
<div id="later" style="display:none">later</div>
<iframe id="f" src="/frame" width="300" height="120"></iframe>
</body></html>"#;

const FRAME: &str = r#"<!doctype html><html><body style="margin:0"><button id="inner">Inside</button></body></html>"#;

fn launch_cfg() -> BrowserConfig {
    BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None }
}

fn open() -> Option<Session> {
    let chrome = common::chrome()?;
    let port = common::serve(vec![("/", "text/html", PAGE.to_string()), ("/frame", "text/html", FRAME.to_string())]);
    let opts = SessionOptions {
        viewport: Viewport { width: 800, height: 600 },
        chrome: Some(chrome),
        ..Default::default()
    };
    let s = open_session(&launch_cfg(), opts).expect("launch Chrome");
    s.page.goto(&format!("http://127.0.0.1:{port}/")).expect("goto");
    Some(s)
}

/// The (x, y, width, height) of the first element matching `css` in the top document.
fn box_of(s: &Session, css: &str) -> (f64, f64, f64, f64) {
    let v = s
        .page
        .evaluate(&format!(
            "(() => {{ const r = document.querySelector({}).getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; }})()",
            json!(css)
        ))
        .expect("box");
    let a: Vec<f64> = v.as_array().expect("box array").iter().filter_map(|x| x.as_f64()).collect();
    (a[0], a[1], a[2], a[3])
}

/// The located target's rect must be the element's own box, not a neighbour's (a text match can land on an
/// ancestor).
fn assert_same_box(t: &Target, s: &Session, css: &str) {
    let (x, y, w, h) = box_of(s, css);
    let r = t.rect;
    let close = |a: f64, b: f64| (a - b).abs() <= 1.0;
    assert!(
        close(r.x, x) && close(r.y, y) && close(r.width, w) && close(r.height, h),
        "{css}: located {r:?}, element is at ({x}, {y}, {w}, {h})"
    );
}

/// Polls `locate` until the selector resolves, for matches inside iframes that attach a moment after load.
fn wait_for(s: &Session, selector: &str) -> Target {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(t) = locate(&s.page, selector).expect("locate") {
            return t;
        }
        assert!(Instant::now() < end, "{selector} never located");
        thread::sleep(Duration::from_millis(50));
    }
}

macro_rules! chrome_or_skip {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => {
                eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
                return;
            }
        }
    };
}

#[test]
fn css_selectors_resolve_to_the_element() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    for (sel, expect) in [("#go", "#go"), ("css=#go", "#go"), ("button#count", "#count")] {
        let t = wait_for(&s, sel);
        assert_same_box(&t, &s, expect);
    }
}

#[test]
fn text_selectors_match_case_insensitively_on_the_element_text() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    for sel in ["text=Count", "text=count", "text=\"Count\"", "internal:text=\"Count\""] {
        let t = wait_for(&s, sel);
        assert_same_box(&t, &s, "#count");
    }
}

#[test]
fn role_selectors_match_role_and_accessible_name() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    for sel in ["role=button[name=\"Go\"]", "role=button[name=\"go\" i]"] {
        let t = wait_for(&s, sel);
        assert_same_box(&t, &s, "#go");
    }
}

#[test]
fn xpath_selectors_with_or_without_the_prefix() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    for sel in ["xpath=//button[@id=\"count\"]", "//button[@id=\"count\"]"] {
        let t = wait_for(&s, sel);
        assert_same_box(&t, &s, "#count");
    }
}

#[test]
fn has_text_filters_the_css_match_by_contained_text() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    for sel in ["button:has-text(\"Mod\")", "button:has-text('mod')"] {
        let t = wait_for(&s, sel);
        assert_same_box(&t, &s, "#mod");
    }
}

#[test]
fn frame_chains_reach_into_an_iframe() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    let t = wait_for(&s, "#f >>> #inner");
    let (fx, fy, _, _) = box_of(&s, "#f");
    let v = s
        .page
        .evaluate("(() => { const r = document.getElementById('f').contentDocument.getElementById('inner').getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })()")
        .expect("inner box");
    let a: Vec<f64> = v.as_array().expect("box array").iter().filter_map(|x| x.as_f64()).collect();
    let (ix, iy, iw, ih) = (a[0], a[1], a[2], a[3]);
    // The iframe's own border sits between its box and its content.
    assert!((t.rect.x - (fx + ix)).abs() <= 4.0, "x {} vs {}", t.rect.x, fx + ix);
    assert!((t.rect.y - (fy + iy)).abs() <= 4.0, "y {} vs {}", t.rect.y, fy + iy);
    assert!((t.rect.width - iw).abs() <= 1.0 && (t.rect.height - ih).abs() <= 1.0);
}

#[test]
fn locate_skips_hidden_matches_but_locate_all_reports_them() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    assert!(locate(&s.page, "#later").expect("locate").is_none(), "hidden element must not be located");
    let all = locate_all(&s.page, "#later").expect("locate_all").expect("frames present");
    assert_eq!(all.hits.len(), 1);
    assert!(!all.hits[0].visible);
}

#[test]
fn a_fingerprint_relocates_an_element_whose_selector_broke() {
    let _serial = common::serial();
    let s = chrome_or_skip!(open());
    let t = wait_for(&s, "#go");
    let fp = capture_fingerprint(&t).expect("fingerprint");
    assert_eq!(fp.tag, "button");
    assert_eq!(fp.role.as_deref(), Some("button"));
    assert_eq!(fp.name.as_deref(), Some("Go"));

    // Break the selector: rename the id and move the button into a new wrapper.
    s.page
        .evaluate(
            "(() => { const b = document.getElementById('go'); b.id = 'moved'; \
             const w = document.createElement('section'); document.body.prepend(w); w.appendChild(b); return true; })()",
        )
        .expect("mutate DOM");
    assert!(locate(&s.page, "#go").expect("locate").is_none(), "the old selector must be broken for this test");

    let found = find_by_fingerprint(&s.page, "#go", &fp).expect("relocate").expect("fingerprint matches");
    let t2 = locate(&s.page, &found).expect("locate").expect("relocated selector resolves");
    assert_same_box(&t2, &s, "#moved");
}
