//! Every Action, driven through the Actor against a local page. Each test skips with a note when no Chrome is found.

mod common;

use std::time::{Duration, Instant};

use d2d_cdp::actor::{ActionError, Actor, ActorOptions, ErrorField, ErrorKind};
use d2d_cdp::browser::{Session, SessionOptions, open_session};
use d2d_types::config::{BrowserConfig, BrowserSource, Viewport};
use d2d_types::plan::Action;
use serde_json::{Value, json};

const PAGE: &str = r#"<!doctype html><html><head><title>actions</title>
<style>body{margin:0} button,input,select,div,p{margin:8px}</style></head><body>
<button id="go" onclick="document.getElementById('out').textContent='clicked'">Go</button>
<p id="out"></p>
<button id="count" onclick="var n=document.getElementById('n'); n.textContent=+n.textContent+1">Count</button>
<span id="n">0</span>
<button id="mod" onclick="document.getElementById('mods').textContent=event.shiftKey?'shift':'none'">Mod</button>
<span id="mods"></span>
<div id="hov">Hover me</div>
<input id="name">
<select id="color"><option value="red">Red</option><option value="green">Green</option></select>
<div id="src">source</div><div id="dst">target</div>
<p id="dropped"></p>
<button id="reveal" onclick="setTimeout(function(){document.getElementById('later').style.display='block'},300)">Reveal</button>
<div id="later" style="display:none">later</div>
<div id="vanish">vanish</div>
<p id="text"></p>
<p id="keys"></p>
<div style="height:3000px"></div><div id="bottom">bottom</div>
<script>
document.getElementById('hov').addEventListener('mouseover', function(){ this.dataset.hovered = 'yes'; });
document.addEventListener('keydown', function(e){
  document.getElementById('keys').textContent += (e.ctrlKey ? 'Control+' : '') + e.key + ' ';
});
var dragFrom = null;
document.getElementById('src').addEventListener('mousedown', function(){ dragFrom = 'src'; });
document.addEventListener('mouseup', function(e){
  if (dragFrom) document.getElementById('dropped').textContent = dragFrom + '->' + (e.target.id || 'none');
  dragFrom = null;
});
setTimeout(function(){ document.getElementById('text').textContent = 'ready'; }, 300);
setTimeout(function(){ document.getElementById('vanish').style.display = 'none'; }, 300);
setTimeout(function(){ history.pushState({}, '', '/pushed'); }, 300);
</script></body></html>"#;

const VIEW: Viewport = Viewport { width: 800, height: 600 };

fn launch_cfg() -> BrowserConfig {
    BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None }
}

/// Opens the page at `/` on a fresh Chrome. `None` when no Chrome is installed.
fn open(html: &str) -> Option<(Session, String)> {
    let chrome = common::chrome()?;
    let port = common::serve(vec![
        ("/", "text/html", html.to_string()),
        ("/second", "text/html", "<title>second</title><p>second page</p>".to_string()),
    ]);
    let base = format!("http://127.0.0.1:{port}");
    let opts = SessionOptions { viewport: VIEW, chrome: Some(chrome), ..Default::default() };
    let s = open_session(&launch_cfg(), opts).expect("launch Chrome");
    s.page.goto(&format!("{base}/")).expect("goto /");
    Some((s, base))
}

fn actor<'a>(s: &'a Session, base: &str) -> Actor<'a> {
    Actor::new(&s.page, ActorOptions::new(VIEW, base))
}

/// Parses one Action from its plan JSON and performs it.
fn run(a: &mut Actor, action: Value) -> Result<(), ActionError> {
    let action: Action = serde_json::from_value(action).expect("valid action JSON");
    a.perform(&action)
}

fn eval(s: &Session, expr: &str) -> Value {
    s.page.evaluate(expr).expect("evaluate")
}

fn text(s: &Session, id: &str) -> String {
    eval(s, &format!("document.getElementById('{id}').textContent")).as_str().unwrap_or_default().to_string()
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
fn goto_navigates_to_a_path_under_the_base_url() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "goto", "path": "/second"})).expect("goto");
    assert!(s.page.url().expect("url").ends_with("/second"));
}

#[test]
fn click_presses_the_element() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "click", "selector": "#go"})).expect("click");
    assert_eq!(text(&s, "out"), "clicked");
}

#[test]
fn click_double_presses_twice() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "click", "selector": "#count", "double": true})).expect("double click");
    assert_eq!(text(&s, "n"), "2");
}

#[test]
fn click_holds_the_modifiers_it_names() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "click", "selector": "#mod", "modifiers": ["Shift"]})).expect("shift click");
    assert_eq!(text(&s, "mods"), "shift");
}

#[test]
fn click_with_wait_for_waits_for_the_selector_to_show() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "click", "selector": "#reveal", "waitFor": "#later"})).expect("click and wait");
    assert_eq!(eval(&s, "getComputedStyle(document.getElementById('later')).display"), json!("block"));
}

#[test]
fn click_at_a_point_on_the_element_lands_there() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "click", "selector": "#go", "at": [0.0, 0.0]})).expect("click at corner");
    assert_eq!(text(&s, "out"), "clicked");
}

#[test]
fn hover_moves_the_pointer_over_the_element() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "hover", "selector": "#hov"})).expect("hover");
    assert_eq!(eval(&s, "document.getElementById('hov').dataset.hovered"), json!("yes"));
}

#[test]
fn highlight_records_the_element_it_points_at() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    assert!(a.last_box.is_none());
    run(&mut a, json!({"action": "highlight", "selector": "#go"})).expect("highlight");
    let rect = a.last_box.expect("last_box set after highlight");
    assert!(rect.width > 0.0 && rect.height > 0.0, "{rect:?}");
}

#[test]
fn fill_sets_the_value_of_an_input() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "fill", "selector": "#name", "value": "Ada"})).expect("fill");
    assert_eq!(eval(&s, "document.getElementById('name').value"), json!("Ada"));
}

#[test]
fn paced_fill_types_the_value_into_the_input() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    a.paced = true;
    run(&mut a, json!({"action": "fill", "selector": "#name", "value": "Lin"})).expect("paced fill");
    assert_eq!(eval(&s, "document.getElementById('name').value"), json!("Lin"));
}

#[test]
fn select_picks_the_named_option() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "select", "selector": "#color", "value": "green"})).expect("select");
    assert_eq!(eval(&s, "document.getElementById('color').value"), json!("green"));
}

#[test]
fn press_sends_a_key_chord_to_the_focused_element() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "press", "key": "Control+a", "selector": "#name"})).expect("press chord");
    run(&mut a, json!({"action": "press", "key": "Enter"})).expect("press key");
    let keys = text(&s, "keys");
    assert!(keys.contains("Control+a"), "{keys}");
    assert!(keys.contains("Enter"), "{keys}");
}

#[test]
fn scroll_by_moves_the_page() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "scroll", "by": 400.0})).expect("scroll by");
    let y = eval(&s, "window.scrollY").as_f64().unwrap_or(0.0);
    assert!(y > 0.0, "scrollY = {y}");
}

#[test]
fn scroll_to_a_selector_brings_it_into_view() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "scroll", "selector": "#bottom"})).expect("scroll to selector");
    let top = eval(&s, "document.getElementById('bottom').getBoundingClientRect().top").as_f64().unwrap_or(f64::MAX);
    assert!((0.0..600.0).contains(&top), "bottom top = {top}");
}

#[test]
fn drag_presses_on_the_source_and_releases_on_the_target() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "drag", "selector": "#src", "to": "#dst"})).expect("drag");
    assert_eq!(text(&s, "dropped"), "src->dst");
}

#[test]
fn wait_seconds_pauses_for_at_least_that_long() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    let started = Instant::now();
    run(&mut a, json!({"action": "wait", "seconds": 0.3})).expect("wait");
    assert!(started.elapsed() >= Duration::from_millis(280), "{:?}", started.elapsed());
}

#[test]
fn wait_until_narration_returns_at_once_when_unpaced() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    a.narration_ends = d2d_types::util::now_millis() + 5_000;
    let started = Instant::now();
    run(&mut a, json!({"action": "wait", "until": "narration"})).expect("wait for narration");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
}

#[test]
fn wait_until_visible_returns_once_the_element_shows() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "click", "selector": "#reveal"})).expect("reveal");
    run(&mut a, json!({"action": "waitUntil", "until": "visible", "value": "#later", "timeout": 5.0})).expect("visible");
}

#[test]
fn wait_until_hidden_returns_once_the_element_hides() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "waitUntil", "until": "hidden", "value": "#vanish", "timeout": 5.0})).expect("hidden");
}

#[test]
fn wait_until_text_returns_once_the_text_appears() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "waitUntil", "until": "text", "value": "ready", "timeout": 5.0})).expect("text");
}

#[test]
fn wait_until_url_returns_once_the_url_matches() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "waitUntil", "until": "url", "value": "/pushed", "timeout": 5.0})).expect("url");
}

#[test]
fn wait_until_network_idle_returns_on_a_quiet_page() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    run(&mut a, json!({"action": "waitUntil", "until": "network-idle", "timeout": 10.0})).expect("network idle");
}

#[test]
fn wait_until_that_never_happens_times_out_naming_the_field() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    let err = run(&mut a, json!({"action": "waitUntil", "until": "visible", "value": "#nope", "timeout": 0.4}))
        .expect_err("should time out");
    assert_eq!(err.field, Some(ErrorField::WaitFor));
    assert_eq!(err.selector.as_deref(), Some("#nope"));
}

#[test]
fn a_selector_that_matches_nothing_is_a_not_found_error_on_the_selector_field() {
    let _serial = common::serial();
    let (s, base) = chrome_or_skip!(open(PAGE));
    let mut a = actor(&s, &base);
    let err = run(&mut a, json!({"action": "click", "selector": "#missing"})).expect_err("should fail");
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert_eq!(err.field, Some(ErrorField::Selector));
    assert_eq!(err.selector.as_deref(), Some("#missing"));
}
