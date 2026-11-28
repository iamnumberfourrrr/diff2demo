//! Launching, attaching and remote sessions against a real Chrome. Each test skips with a note when no Chrome is found.

mod common;

use d2d_cdp::actor::{Actor, ActorOptions};
use d2d_cdp::browser::{SessionOptions, open_session};
use d2d_types::config::{BrowserConfig, BrowserSource, Viewport};
use d2d_types::plan::Action;
use serde_json::json;

fn launch_cfg() -> BrowserConfig {
    BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None }
}

#[test]
fn a_launched_browser_looks_like_the_authors() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return;
    };
    let opts = SessionOptions { viewport: Viewport { width: 400, height: 300 }, chrome: Some(chrome), ..Default::default() };
    let s = open_session(&launch_cfg(), opts).expect("launch");
    let seen = s
        .page
        .evaluate(
            "({ua: navigator.userAgent, webdriver: navigator.webdriver, lang: navigator.language, \
             tz: Intl.DateTimeFormat().resolvedOptions().timeZone, w: innerWidth, h: innerHeight})",
        )
        .expect("evaluate");
    let ua = seen["ua"].as_str().unwrap_or_default();
    assert!(!ua.contains("Headless"), "UA still says Headless: {ua}");
    assert_eq!(seen["webdriver"], json!(false));
    assert_eq!((seen["w"].as_u64(), seen["h"].as_u64()), (Some(400), Some(300)));
    match common::node_intl() {
        Some((locale, tz)) => {
            assert_eq!(seen["lang"].as_str(), Some(locale.as_str()));
            assert_eq!(seen["tz"].as_str(), Some(tz.as_str()));
        }
        None => eprintln!("note: node not found; locale/timezone not compared against Intl"),
    }
    s.close();
}

#[test]
fn a_device_preset_shows_the_page_as_that_phone_and_clicks_arrive_as_taps() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return;
    };
    let page = "<meta name=viewport content='width=device-width'><button id=b style='width:200px;height:80px'>Buy</button>\
                <script>window.seen=[];for(const t of ['touchstart','touchend','click'])\
                b.addEventListener(t,()=>seen.push(t))</script>";
    let port = common::serve(vec![("/", "text/html", page.to_string())]);
    let device = d2d_types::device::device_preset("iphone-16");
    let opts = SessionOptions { chrome: Some(chrome), device, ..Default::default() };
    let s = open_session(&launch_cfg(), opts).expect("launch");
    assert_eq!((s.viewport.width, s.viewport.height, s.dpr), (393, 852, 3.0));
    s.page.goto(&format!("http://127.0.0.1:{port}/")).expect("goto");
    let seen = s
        .page
        .evaluate("({ua: navigator.userAgent, w: innerWidth, touch: navigator.maxTouchPoints, dpr: devicePixelRatio})")
        .expect("evaluate");
    assert!(seen["ua"].as_str().unwrap_or_default().contains("iPhone"), "{seen}");
    assert_eq!((seen["w"].as_u64(), seen["dpr"].as_f64()), (Some(393), Some(3.0)));
    assert!(seen["touch"].as_u64().unwrap_or(0) > 0, "{seen}");
    let base = format!("http://127.0.0.1:{port}");
    let mut actor = Actor::new(&s.page, ActorOptions::new(s.viewport, base));
    let tap = Action::Click { selector: "#b".into(), fingerprint: None, at: None, wait_for: None, modifiers: None, double: None };
    actor.perform(&tap).expect("tap");
    assert_eq!(s.page.evaluate("seen").expect("evaluate"), json!(["touchstart", "touchend", "click"]));
    drop(actor);
    s.close();
}

#[test]
fn a_launched_browser_loads_a_local_page() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return;
    };
    let port = common::serve(vec![("/", "text/html", "<title>hello</title><p>local</p>".to_string())]);
    let opts = SessionOptions { chrome: Some(chrome), ..Default::default() };
    let s = open_session(&launch_cfg(), opts).expect("launch");
    s.page.goto(&format!("http://127.0.0.1:{port}/")).expect("goto");
    let title = s.page.evaluate("document.title").expect("evaluate");
    assert_eq!(title, json!("hello"));
    s.close();
}

#[test]
fn an_unreachable_remote_endpoint_is_a_clear_error() {
    let cfg = BrowserConfig { source: BrowserSource::Remote, endpoint: Some("http://127.0.0.1:9".to_string()), headed: None };
    let err = open_session(&cfg, SessionOptions::default()).err().expect("should fail");
    assert!(err.0.contains("Couldn't connect to http://127.0.0.1:9"), "{}", err.0);
}

#[test]
fn a_remote_source_without_an_endpoint_says_so() {
    let cfg = BrowserConfig { source: BrowserSource::Remote, endpoint: None, headed: None };
    let err = open_session(&cfg, SessionOptions::default()).err().expect("should fail");
    assert_eq!(
        err.0,
        "Browser source \"remote\" needs an endpoint (--endpoint, or browser.endpoint in the config)"
    );
}
