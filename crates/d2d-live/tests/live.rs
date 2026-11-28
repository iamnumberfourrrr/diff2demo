//! Port of `packages/core/test/live.test.ts`: real Chrome, a fixture server on 127.0.0.1. Each test opens its own Live
//! Page, so the tests run in parallel. A test skips with a printed note when no Chrome is found (`DIFF2DEMO_CHROME`
//! is honoured). The Actions are compared as JSON with the fingerprints removed, as the TS does.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use d2d_api::live::{KeyPhase, LiveInput, LiveOption, LiveState, MouseButton, TargetKind};
use d2d_live::open_live_page;
use d2d_studio::engine::{LiveError, LiveOptions, LivePage, SessionSettings};
use d2d_types::config::{BrowserConfig, Viewport};
use d2d_types::plan::{Action, Plan, Step, actions_before, append_taught};
use serde_json::{Value, json};

const PAGE: &str = r##"<!doctype html><meta charset="utf-8"><style>body{margin:0;font:16px sans-serif}
#run{position:absolute;left:20px;top:20px;width:160px;height:40px}
#q{position:absolute;left:20px;top:100px;width:200px;height:30px}
#status{position:absolute;left:20px;top:160px;width:160px;height:30px}
#out{position:absolute;left:300px;top:20px}
#dbl{position:absolute;left:500px;top:60px;width:120px;height:40px}
#card{position:absolute;left:500px;top:200px;width:100px;height:40px;background:#ddd;user-select:none}
#zone{position:absolute;left:650px;top:200px;width:120px;height:120px;background:#eef}
#para{position:absolute;left:500px;top:400px;width:200px;margin:0}
#tall{height:2000px}</style>
<button id="run">Run report</button>
<input id="q" aria-label="Search tasks">
<select id="status" aria-label="Status"><option value="all">All</option><option value="open">Open</option></select>
<div id="out"></div>
<iframe id="frame" srcdoc="<button id=in>Inside</button>" style="position:absolute;left:20px;top:240px;width:300px;height:120px;border:0"></iframe>
<input type="checkbox" aria-label="Done: Milk" style="position:absolute;left:400px;top:120px;width:20px;height:20px;margin:0">
<button id="dbl">Twice</button>
<div id="card">Card</div><div id="zone">Doing</div>
<p id="para">Select this sentence</p><div id="tall"></div>
<script>document.getElementById('run').onclick = async () => {
  await fetch('/slow');
  const b = document.createElement('button'); b.id = 'dl'; b.textContent = 'Download';
  b.style.cssText = 'width:120px;height:40px'; document.getElementById('out').append(b);
};
document.getElementById('dbl').ondblclick = (e) => { e.target.textContent = 'Doubled'; };
// A card that follows the pointer while dragged, as on a board: at the release it is under the pointer.
const card = document.getElementById('card'); let dragging = false;
card.onpointerdown = () => { dragging = true; };
document.onpointermove = (e) => { if (dragging) { card.style.left = e.clientX - 50 + 'px'; card.style.top = e.clientY - 20 + 'px'; } };
document.onpointerup = () => { dragging = false; };</script>"##;

/// Chrome launches are heavy. With several running at once one DevTools socket dropped ("Connection closed") and
/// clicks or wheel events were lost, so every browser test holds this lock for its whole body.
static BROWSER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The browser lock. Bind it as `let _serial = serial();` first thing in a browser test; it releases when the test
/// returns.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    BROWSER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The Target App: `/slow` answers after 2 s (the report), `/next` is a second page, anything else is the PAGE.
/// Returns the base URL. The server lives until the test process exits.
fn serve() -> String {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(e) => panic!("bind fixture server: {e}"),
    };
    let port = match listener.local_addr() {
        Ok(a) => a.port(),
        Err(e) => panic!("fixture server address: {e}"),
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || handle(stream));
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn handle(mut stream: TcpStream) {
    let Ok(clone) = stream.try_clone() else { return };
    let mut reader = BufReader::new(clone);
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    // Drain the headers: the request ends at the blank line.
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) | Err(_) => break,
            Ok(_) if header == "\r\n" || header == "\n" => break,
            Ok(_) => {}
        }
    }
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    let (kind, body) = match path {
        "/slow" => {
            std::thread::sleep(Duration::from_secs(2));
            ("text/plain", "ok")
        }
        "/next" => ("text/html", "<h1>Next</h1>"),
        _ => ("text/html", PAGE),
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

/// `None` (with a printed note) when no Chrome is installed: the browser cases cannot run without one.
fn open_page() -> Option<(Arc<dyn LivePage>, String)> {
    if d2d_cdp::find_chrome().is_err() {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return None;
    }
    let base = serve();
    let browser = BrowserConfig::default();
    let session = SessionSettings { viewport: Viewport { width: 800, height: 500 }, auth_profile: None, device: None };
    let opts = LiveOptions { browser: &browser, session: &session, base_url: &base, start_path: "/" };
    let live = must(open_live_page(&opts));
    Some((live, base))
}

/// Unwraps a result in a test, failing with its error.
fn must<T, E: std::fmt::Debug>(r: Result<T, E>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{e:?}"),
    }
}

fn button(down: bool, x: f64, y: f64, click_count: u32) -> LiveInput {
    if down {
        LiveInput::Down { x, y, button: MouseButton::Left, click_count }
    } else {
        LiveInput::Up { x, y, button: MouseButton::Left, click_count }
    }
}

fn click(x: f64, y: f64) -> Vec<LiveInput> {
    vec![button(true, x, y, 1), button(false, x, y, 1)]
}

/// Key down/up pairs, one pair per name.
fn keys(names: &[&str]) -> Vec<LiveInput> {
    names
        .iter()
        .flat_map(|key| {
            [
                LiveInput::Key { phase: KeyPhase::Down, key: key.to_string() },
                LiveInput::Key { phase: KeyPhase::Up, key: key.to_string() },
            ]
        })
        .collect()
}

fn json(a: &Action) -> Value {
    serde_json::to_value(a).unwrap_or(Value::Null)
}

/// The Actions as JSON, without their fingerprints (`withoutFingerprints` in the TS).
fn without_fingerprints(actions: &[Action]) -> Vec<Value> {
    actions
        .iter()
        .map(|a| {
            let mut v = json(a);
            if let Some(o) = v.as_object_mut() {
                o.remove("fingerprint");
                o.remove("toFingerprint");
            }
            v
        })
        .collect()
}

fn plan(value: Value) -> Plan {
    match serde_json::from_value(value) {
        Ok(p) => p,
        Err(e) => panic!("plan JSON: {e}"),
    }
}

/// Waits until hovering (x, y) names `label`, as the TS waits for the late Download button.
fn wait_for_label(live: &dyn LivePage, x: f64, y: f64, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while must(live.hover(x, y)).map(|t| t.label).as_deref() != Some(label) {
        assert!(Instant::now() < deadline, "{label} never appeared under ({x}, {y})");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn frames_stream_as_jpeg() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    // The latest frame is delivered at once, so the first one arrives without waiting for a change.
    let sub = live.on_frame(Box::new(move |bytes| {
        let _ = tx.send(bytes.to_vec());
    }));
    let jpeg = match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(j) => j,
        Err(e) => panic!("no frame: {e}"),
    };
    drop(sub);
    assert_eq!(jpeg.get(..2), Some(&[0xff, 0xd8][..]));
    must(live.close());
}

#[test]
fn hover_and_pick_describe_the_element_in_plain_words() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    let hover = must(live.hover(100.0, 40.0)).expect("a button under the hover point");
    assert_eq!(hover.label, r#"button "Run report""#);
    assert_eq!(hover.selector, "");
    let field = must(live.pick(100.0, 115.0));
    assert_eq!(field.kind, TargetKind::Text);
    assert_eq!(field.selector, "#q");
    assert_eq!(field.label, r#"text field "Search tasks""#);
    must(live.close());
}

#[test]
fn teach_turns_clicks_typing_enter_a_dropdown_choice_and_navigation_into_actions() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    assert!(must(live.set_teach(true)).taught.is_empty());
    let mut taught: Vec<Action> = Vec::new();
    taught.extend(must(live.input(&click(100.0, 40.0))).taught);
    // The report takes 2 s: the Download button appears late, so its click waits until it is visible.
    wait_for_label(live.as_ref(), 360.0, 40.0, r#"button "Download""#);
    taught.extend(must(live.input(&click(360.0, 40.0))).taught);
    let mut typing = click(100.0, 115.0);
    typing.extend(keys(&["m", "i", "l", "k"]));
    taught.extend(must(live.input(&typing)).taught);
    taught.extend(must(live.input(&keys(&["Enter"]))).taught);
    let pressed = must(live.input(&click(100.0, 175.0)));
    assert_eq!(
        pressed.choose.as_ref().map(|c| c.options.clone()),
        Some(vec![
            LiveOption { value: "all".into(), label: "All".into() },
            LiveOption { value: "open".into(), label: "Open".into() },
        ])
    );
    taught.extend(pressed.taught);
    taught.extend(must(live.choose("open")).taught);
    taught.extend(must(live.navigate("/next")).taught);
    assert_eq!(
        without_fingerprints(&taught),
        vec![
            json!({"action": "click", "selector": "#run"}),
            json!({"action": "waitUntil", "until": "visible", "value": "#dl"}),
            json!({"action": "click", "selector": "#dl"}),
            json!({"action": "fill", "selector": "#q", "value": "milk"}),
            json!({"action": "press", "key": "Enter", "selector": "#q"}),
            json!({"action": "select", "selector": "#status", "value": "open"}),
            json!({"action": "goto", "path": "/next"}),
        ]
    );
    // Every element Action carries its Fingerprint; only waits and navigations do not.
    assert!(taught.iter().all(|a| {
        let v = json(a);
        v["action"] == "waitUntil" || v["action"] == "goto" || !v["fingerprint"].is_null()
    }));
    must(live.set_teach(false));
    must(live.close());
}

#[test]
fn typing_into_a_field_reached_by_keyboard_is_taught_like_a_clicked_one() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    must(live.navigate("/"));
    must(live.set_teach(true));
    // Tab from the page: the Run report button, then the search field.
    let mut events = keys(&["Tab", "Tab"]);
    events.extend(keys(&["e", "g", "g", "s"]));
    let mut taught = must(live.input(&events)).taught;
    taught.extend(must(live.set_teach(false)).taught);
    assert_eq!(
        without_fingerprints(&taught),
        vec![
            json!({"action": "press", "key": "Tab"}),
            json!({"action": "press", "key": "Tab"}),
            json!({"action": "fill", "selector": "#q", "value": "eggs"}),
        ]
    );
    must(live.close());
}

#[test]
fn a_pick_inside_an_iframe_names_the_frame_and_an_empty_spot_is_its_root() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    assert_eq!(must(live.pick(40.0, 252.0)).selector, "#frame >>> #in");
    assert_eq!(must(live.pick(250.0, 330.0)).selector, "#frame >>> html");
    must(live.close());
}

#[test]
fn a_name_with_colon_space_still_gives_the_fingerprint_its_role_and_name() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    let boxed = must(live.pick(410.0, 130.0));
    assert_eq!(boxed.selector, r#"role=checkbox[name="Done: Milk"]"#);
    assert_eq!(boxed.fingerprint.role.as_deref(), Some("checkbox"));
    assert_eq!(boxed.fingerprint.name.as_deref(), Some("Done: Milk"));
    must(live.close());
}

#[test]
fn teach_turns_a_double_click_a_drag_and_wheel_turns_into_actions_and_selecting_text_is_not_a_drag() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    must(live.navigate("/"));
    must(live.set_teach(true));
    let mut taught: Vec<Action> = Vec::new();
    let mut double = click(560.0, 80.0);
    double.extend([button(true, 560.0, 80.0, 2), button(false, 560.0, 80.0, 2)]);
    taught.extend(must(live.input(&double)).taught);
    assert_eq!(must(live.hover(560.0, 80.0)).map(|t| t.label).as_deref(), Some(r#"button "Doubled""#));
    let drag = [
        button(true, 550.0, 220.0, 1),
        LiveInput::Move { x: 620.0, y: 240.0 },
        LiveInput::Move { x: 710.0, y: 260.0 },
        button(false, 710.0, 260.0, 1),
    ];
    taught.extend(must(live.input(&drag)).taught);
    // Dragging across the paragraph selects its text: that is not a drag Action.
    let select = [
        button(true, 502.0, 410.0, 1),
        LiveInput::Move { x: 600.0, y: 410.0 },
        LiveInput::Move { x: 780.0, y: 410.0 },
        button(false, 780.0, 410.0, 1),
    ];
    taught.extend(must(live.input(&select)).taught);
    assert!(must(live.copy_text()).starts_with("Select this"));
    let wheel = [
        LiveInput::Wheel { x: 300.0, y: 450.0, dx: 0.0, dy: 120.0 },
        LiveInput::Wheel { x: 300.0, y: 450.0, dx: 0.0, dy: 80.0 },
    ];
    taught.extend(must(live.input(&wheel)).taught);
    must(live.set_teach(false));
    assert_eq!(
        without_fingerprints(&append_taught(&[], &taught)),
        vec![
            json!({"action": "click", "selector": "#dbl", "double": true}),
            json!({"action": "drag", "selector": "#card", "to": "#zone"}),
            json!({"action": "scroll", "by": 200.0}),
        ]
    );
    must(live.close());
}

#[test]
fn a_double_click_action_fires_dblclick_when_replayed() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    let p = plan(json!({
        "version": 2, "title": "x", "startPath": "/",
        "steps": [{"narration": "", "actions": [{"action": "click", "selector": "#dbl", "double": true}]}],
    }));
    must(live.replay(&p, 0, 1));
    assert_eq!(must(live.hover(560.0, 80.0)).map(|t| t.label).as_deref(), Some(r#"button "Doubled""#));
    must(live.close());
}

#[test]
fn replay_brings_the_page_back_to_just_before_an_action_and_stops_before_the_goto() {
    let _serial = serial();
    let Some((live, base)) = open_page() else { return };
    let p = plan(json!({
        "version": 2, "title": "x", "startPath": "/",
        "steps": [{"narration": "", "actions": [
            {"action": "fill", "selector": "#q", "value": "eggs"},
            {"action": "goto", "path": "/next"},
        ]}],
    }));
    must(live.replay(&p, 0, 1));
    // The goto to /next is the Action after the replay point, so the page is still at the start path.
    assert_eq!(live.url(), format!("{base}/"));
    let snapshot = match live.snapshot() {
        Ok(s) => s,
        Err(e) => panic!("{}", e.0),
    };
    assert!(snapshot.contains(r#"textbox "Search tasks": eggs"#), "snapshot: {snapshot}");
    must(live.close());
}

#[test]
fn replay_names_the_action_that_fails_and_leaves_the_page_live() {
    let _serial = serial();
    let Some((live, _)) = open_page() else { return };
    let broken = plan(json!({
        "version": 2, "title": "x", "startPath": "/",
        "steps": [{"narration": "", "actions": [
            {"action": "click", "selector": "#nope"},
            {"action": "goto", "path": "/next"},
        ]}],
    }));
    match live.replay(&broken, 0, 1) {
        Err(LiveError::Failed(msg)) => {
            assert!(msg.contains("Replay stopped at Step 1, Action 1"), "message: {msg}");
        }
        other => panic!("expected a failed replay, got {other:?}"),
    }
    assert_eq!(live.state(), LiveState::Live);
    must(live.close());
}

#[test]
fn actions_before_covers_setup_earlier_steps_and_a_steps_end() {
    let p = plan(json!({
        "version": 2, "title": "x", "startPath": "/",
        "setup": [{"action": "goto", "path": "/s"}],
        "steps": [
            {"narration": "a", "actions": [{"action": "click", "selector": "#a"}]},
            {"narration": "b", "actions": [{"action": "click", "selector": "#b"}]},
        ],
    }));
    assert!(actions_before(&p, -1, 0).is_empty());
    assert_eq!(without_fingerprints(&actions_before(&p, 0, 0)), vec![json!({"action": "goto", "path": "/s"})]);
    assert_eq!(actions_before(&p, 1, 1).len(), 3);
}

// ---- demo-app: the signed-in Target App, as a child process ------------------------------------------------------

/// `examples/demo-app` on a free port, killed when dropped. Its binary must already be built (`cargo build -p
/// demo-app`): building inside `cargo test` would contend for cargo's lock. A missing binary skips these tests with a
/// printed note, as a missing Chrome does.
struct DemoApp {
    child: Child,
    base: String,
}

impl Drop for DemoApp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the demo-app and returns once it accepts connections. `None` when Chrome or the binary is absent.
fn demo_app_or_skip() -> Option<DemoApp> {
    if d2d_cdp::find_chrome().is_err() {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return None;
    }
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
    };
    let bin = target.join("debug").join("demo-app");
    if !bin.is_file() {
        eprintln!("skipped: no demo-app binary at {} (run `cargo build -p demo-app`)", bin.display());
        return None;
    }
    let port = must(must(TcpListener::bind("127.0.0.1:0")).local_addr()).port();
    let child = must(
        Command::new(&bin).env("PORT", port.to_string()).stdout(Stdio::null()).stderr(Stdio::null()).spawn(),
    );
    let app = DemoApp { child, base: format!("http://127.0.0.1:{port}") };
    let deadline = Instant::now() + Duration::from_secs(10);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "demo-app did not start on {}", app.base);
        std::thread::sleep(Duration::from_millis(50));
    }
    Some(app)
}

/// A Live Page on the demo-app, starting at `start_path`.
fn open_on(app: &DemoApp, start_path: &str) -> Arc<dyn LivePage> {
    let browser = BrowserConfig::default();
    let session = SessionSettings { viewport: Viewport { width: 800, height: 500 }, auth_profile: None, device: None };
    let opts = LiveOptions { browser: &browser, session: &session, base_url: &app.base, start_path };
    must(open_live_page(&opts))
}

/// Polls `cond` every 50 ms; `false` when it still does not hold after `within`.
fn wait_until(within: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + within;
    while !cond() {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// The raw response head of `GET path`, so the framing headers the server sends can be checked.
fn response_head(base: &str, path: &str) -> String {
    let addr = base.trim_start_matches("http://");
    let mut stream = must(TcpStream::connect(addr));
    must(stream.set_read_timeout(Some(Duration::from_secs(5))));
    must(stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").as_bytes()));
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out.split("\r\n\r\n").next().unwrap_or_default().to_string()
}

/// Each character typed as a key press and release, as a keyboard types it.
fn typed(text: &str) -> Vec<LiveInput> {
    text.chars()
        .flat_map(|c| {
            let s = c.to_string();
            keys(&[s.as_str()])
        })
        .collect()
}

#[test]
fn the_demo_app_refuses_framing_yet_the_live_page_streams_and_reads_it() {
    let _serial = serial();
    let Some(app) = demo_app_or_skip() else { return };
    // The Live Page is a top-level page, so the DENY that stops an iframe does not stop the stream.
    let head = response_head(&app.base, "/login");
    assert!(head.to_ascii_lowercase().contains("x-frame-options: deny"), "headers: {head}");
    let live = open_on(&app, "/login");
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let sub = live.on_frame(Box::new(move |bytes| {
        let _ = tx.send(bytes.to_vec());
    }));
    let jpeg = match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(j) => j,
        Err(e) => panic!("no frame: {e}"),
    };
    drop(sub);
    assert_eq!(jpeg.get(..2), Some(&[0xff, 0xd8][..]));
    match live.snapshot() {
        Ok(snapshot) => assert!(snapshot.contains("Sign in"), "snapshot: {snapshot}"),
        Err(e) => panic!("{}", e.0),
    }
    assert_eq!(live.url(), format!("{}/login", app.base));
    must(live.close());
}

#[test]
fn freeze_stops_the_stream_and_resuming_brings_it_back() {
    let _serial = serial();
    let Some(app) = demo_app_or_skip() else { return };
    let live = open_on(&app, "/login");
    let frames = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&frames);
    let sub = live.on_frame(Box::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    assert!(wait_until(Duration::from_secs(20), || frames.load(Ordering::SeqCst) > 0), "no first frame");
    must(live.freeze(true));
    must(live.freeze(true));
    assert_eq!(live.state(), LiveState::Frozen);
    // Let a frame already in flight land before the count is taken.
    std::thread::sleep(Duration::from_millis(300));
    let frozen_at = frames.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(frames.load(Ordering::SeqCst), frozen_at, "frames arrived while frozen");
    must(live.freeze(false));
    assert_eq!(live.state(), LiveState::Live);
    // A reload repaints the page, so there is a frame to send once the stream resumes.
    must(live.navigate("/login"));
    assert!(
        wait_until(Duration::from_secs(20), || frames.load(Ordering::SeqCst) > frozen_at),
        "no frame after resuming"
    );
    drop(sub);
    must(live.close());
}

#[test]
fn teach_signs_in_from_the_keyboard_and_the_taught_plan_replays_to_the_dashboard() {
    let _serial = serial();
    let Some(app) = demo_app_or_skip() else { return };
    let live = open_on(&app, "/login");
    must(live.set_teach(true));
    // Tab reaches the email field first. The typed values are taught as fills, the final Enter as a press.
    let mut events = keys(&["Tab"]);
    events.extend(typed("ada@acme.test"));
    events.extend(keys(&["Tab"]));
    events.extend(typed("pw"));
    events.extend(keys(&["Enter"]));
    let mut taught = must(live.input(&events)).taught;
    taught.extend(must(live.set_teach(false)).taught);
    let shown = without_fingerprints(&taught);
    assert!(
        shown.iter().any(|a| a["action"] == "fill" && a["value"] == "ada@acme.test"),
        "taught: {shown:?}"
    );
    assert_eq!(shown.last().map(|a| a["key"].clone()), Some(json!("Enter")), "taught: {shown:?}");
    must(live.close());

    let n = taught.len();
    let mut replay = Plan::new("Sign in", "/login");
    replay.steps = vec![Step { narration: String::new(), actions: taught }];
    let fresh = open_on(&app, "/login");
    must(fresh.replay(&replay, 0, n));
    let home = format!("{}/", app.base);
    assert!(
        wait_until(Duration::from_secs(15), || fresh.url() == home && fresh.state() == LiveState::Live),
        "replay ended at {} in {:?}",
        fresh.url(),
        fresh.state()
    );
    must(fresh.close());
}

#[test]
fn pick_names_the_sign_in_button() {
    let _serial = serial();
    let Some(app) = demo_app_or_skip() else { return };
    let live = open_on(&app, "/login");
    // The test does not know where the page lays the button out, so it scans a 25 px grid and Picks the first hit.
    let mut hit = None;
    'scan: for y in (0..500).step_by(25) {
        for x in (0..800).step_by(25) {
            if let Ok(Some(t)) = live.hover(f64::from(x), f64::from(y))
                && t.label.contains("button")
                && t.label.contains("Sign in")
            {
                hit = Some((f64::from(x), f64::from(y)));
                break 'scan;
            }
        }
    }
    let (x, y) = match hit {
        Some(p) => p,
        None => panic!("no Sign in button on the 25 px grid"),
    };
    let target = must(live.pick(x, y));
    assert!(target.label.contains(r#"button "Sign in""#), "label: {}", target.label);
    assert!(!target.selector.is_empty(), "the pick has no selector");
    must(live.close());
}
