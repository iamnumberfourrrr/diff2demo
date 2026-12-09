//! Teach in a browser window the author drives: a real (headless) Chrome, a fixture server, and trusted input events
//! sent the way a hand would. Skips with a note when no Chrome is found.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use d2d_cdp::input::MouseButton;
use d2d_cdp::page::Page;
use d2d_live::{Watch, WatchOptions};
use d2d_types::config::{BrowserConfig, BrowserSource};
use d2d_types::plan::Action;
use d2d_types::taught::{CutBy, plan_from_taught};
use serde_json::{Value, json};

const PAGE: &str = r##"<!doctype html><meta charset="utf-8"><title>Tasks</title><style>body{margin:0;font:16px sans-serif}
#run{position:absolute;left:20px;top:20px;width:160px;height:40px}
#q{position:absolute;left:20px;top:100px;width:200px;height:30px}
#status{position:absolute;left:20px;top:160px;width:160px;height:30px}
#go{position:absolute;left:20px;top:220px}
#pw{position:absolute;left:300px;top:100px;width:160px;height:30px}
#card{position:absolute;left:500px;top:200px;width:100px;height:40px;background:#ddd;user-select:none}
#zone{position:absolute;left:650px;top:200px;width:120px;height:120px;background:#eef}
.row{position:absolute;left:300px;top:20px;width:160px;height:40px;cursor:pointer}
main{position:absolute;left:0;top:0;width:100%;height:1200px}</style>
<main>
<button id="run"><span>Run report</span></button>
<input id="q" aria-label="Search tasks">
<select id="status" aria-label="Status"><option value="all">All</option><option value="open">Open</option></select>
<a id="go" href="/next">Next page</a>
<input id="pw" type="password" aria-label="Password">
<div class="row" data-testid="row-1"><b>Buy milk</b></div>
<div id="card">Card</div><div id="zone">Doing</div>
</main>
<script>
const card = document.getElementById('card'); let dragging = false;
card.onpointerdown = () => { dragging = true; };
document.onpointermove = (e) => { if (dragging) { card.style.left = e.clientX - 50 + 'px'; card.style.top = e.clientY - 20 + 'px'; } };
document.onpointerup = () => { dragging = false; };</script>"##;

static BROWSER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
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
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) | Err(_) => break,
            Ok(_) if header == "\r\n" || header == "\n" => break,
            Ok(_) => {}
        }
    }
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    let body = if path.starts_with("/next") { "<!doctype html><title>Next</title><h1>Next</h1><button id=back>Back</button>" } else { PAGE };
    let head = format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn open() -> Option<(Watch, String)> {
    if d2d_cdp::find_chrome().is_err() {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return None;
    }
    let base = serve();
    let browser = BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: Some(false) };
    let watch = Watch::open(&WatchOptions { browser: &browser, auth_profile: None, base_url: &base, start_path: "/" }).expect("open the watched window");
    Some((watch, base))
}

fn click(page: &Page, x: f64, y: f64) {
    page.mouse_move(x, y).expect("move");
    page.mouse_down(MouseButton::Left, 1).expect("down");
    page.mouse_up(MouseButton::Left, 1).expect("up");
}

fn settle() {
    std::thread::sleep(Duration::from_millis(250));
}

fn wait_actions(w: &Watch, n: usize) {
    let end = Instant::now() + Duration::from_secs(5);
    while w.counts().0 < n && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn bare(a: &Action) -> Value {
    let mut v = serde_json::to_value(a).expect("json");
    if let Some(o) = v.as_object_mut() {
        o.remove("fingerprint");
        o.remove("toFingerprint");
    }
    v
}

#[test]
fn a_hand_driven_window_teaches_clicks_typing_choices_keys_drags_and_the_address_bar() {
    let _serial = BROWSER.lock().unwrap_or_else(|p| p.into_inner());
    let Some((w, base)) = open() else { return };

    w.with_page(|p| {
        // The span inside the button is what the pointer hits; the button is what is taught.
        click(p, 60.0, 40.0);
        settle();
        // A click into a field teaches nothing; its final value is one fill, taught before the Enter that follows.
        click(p, 60.0, 115.0);
        p.type_text("milk", Duration::from_millis(5)).expect("type");
        p.press("Enter").expect("enter");
        settle();
        // A dropdown choice arrives as its change.
        p.evaluate("(() => { const s = document.getElementById('status'); s.focus(); })()").expect("focus");
        p.press("ArrowDown").expect("arrow");
        settle();
        // A click on the page background is left out.
        click(p, 700.0, 450.0);
        settle();
        // An element that is clickable only by its cursor is taught by its test id.
        click(p, 330.0, 40.0);
        settle();
        // A card dragged onto a column.
        p.mouse_move(540.0, 220.0).expect("move");
        p.mouse_down(MouseButton::Left, 1).expect("down");
        p.mouse_move(600.0, 230.0).expect("move");
        p.mouse_move(700.0, 260.0).expect("move");
        p.mouse_up(MouseButton::Left, 1).expect("up");
        settle();
        // A password is taught, and flagged.
        click(p, 330.0, 115.0);
        p.type_text("s3cret", Duration::from_millis(5)).expect("type");
        p.press("Tab").expect("tab");
        settle();
    });
    wait_actions(&w, 8);
    w.mark();
    w.with_page(|p| {
        // A link the author clicks: the navigation follows from the click and is not taught again.
        click(p, 50.0, 230.0);
    });
    wait_actions(&w, 9);
    std::thread::sleep(Duration::from_millis(600));
    // The address bar: a navigation the page did not ask for.
    w.with_page(|p| p.goto(&format!("{base}/?tab=2")).expect("goto"));
    wait_actions(&w, 10);

    let taught = w.finish();
    let got: Vec<Value> = taught.actions.iter().map(|a| bare(&a.action)).collect();
    let want = vec![
        json!({"action": "click", "selector": "#run"}),
        json!({"action": "fill", "selector": "#q", "value": "milk"}),
        json!({"action": "press", "key": "Enter", "selector": "#q"}),
        json!({"action": "select", "selector": "#status", "value": "open"}),
        json!({"action": "click", "selector": "[data-testid=\"row-1\"]"}),
        json!({"action": "drag", "selector": "#card", "to": "#zone"}),
        json!({"action": "fill", "selector": "#pw", "value": "s3cret"}),
        json!({"action": "press", "key": "Tab", "selector": "#pw"}),
        json!({"action": "click", "selector": "#go"}),
        json!({"action": "goto", "path": "/?tab=2"}),
    ];
    assert_eq!(got, want, "{got:#?}");
    assert_eq!(taught.ignored_clicks, 1);
    assert!(taught.has_secret());
    assert_eq!(taught.marks.len(), 1);
    assert_eq!(taught.start_path, "/");
    // Fingerprints come from the page: the button is known by its role and name.
    match &taught.actions[0].action {
        Action::Click { fingerprint: Some(fp), .. } => {
            assert_eq!((fp.role.as_deref(), fp.name.as_deref()), (Some("button"), Some("Run report")));
        }
        other => panic!("{other:?}"),
    }
    let (plan, by) = plan_from_taught("Taught", &taught, None);
    assert_eq!(by, CutBy::Marks);
    assert_eq!(plan.steps.iter().map(|s| s.actions.len()).collect::<Vec<_>>(), [8, 2]);
}

#[test]
fn done_in_the_page_ends_the_watching() {
    let _serial = BROWSER.lock().unwrap_or_else(|p| p.into_inner());
    let Some((w, _)) = open() else { return };
    assert!(!w.is_done());
    // The bar lives in a closed shadow root, so the test presses Done the way the bar does.
    w.with_page(|p| p.evaluate("window.__d2d_teach(JSON.stringify({t:'done'}))").expect("done"));
    let end = Instant::now() + Duration::from_secs(3);
    while !w.is_done() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(w.is_done());
    assert!(w.with_page(|p| p.evaluate("!!document.getElementById('__d2d_teach_bar')").expect("bar")) == Some(Value::Bool(true)));
    assert!(w.finish().actions.is_empty());
}
