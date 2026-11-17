//! storageState: what a signed-in session holds survives a save to file, a load, and a replay into a new browser.
//! Skips with a note when no Chrome is found.

mod common;

use d2d_cdp::auth::{load_state, save_state};
use d2d_cdp::browser::{SessionOptions, open_session};
use d2d_types::config::{BrowserConfig, BrowserSource, Viewport};
use serde_json::json;

const SIGNED_IN: &str = r#"<!doctype html><html><body>
<script>
document.cookie = 'sid=abc123; path=/';
localStorage.setItem('token', 'xyz789');
</script>signed in</body></html>"#;

const PLAIN: &str = "<!doctype html><html><body>plain</body></html>";

fn launch_cfg() -> BrowserConfig {
    BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None }
}

#[test]
fn storage_state_round_trips_through_a_file_into_a_new_session() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else {
        eprintln!("skipped: no Chrome found (set DIFF2DEMO_CHROME)");
        return;
    };
    let port = common::serve(vec![
        ("/", "text/html", SIGNED_IN.to_string()),
        ("/plain", "text/html", PLAIN.to_string()),
    ]);
    let origin = format!("http://127.0.0.1:{port}");
    let viewport = Viewport { width: 400, height: 300 };

    // Sign in: the page sets a cookie and a localStorage item.
    let first = open_session(
        &launch_cfg(),
        SessionOptions { viewport, chrome: Some(chrome.clone()), ..Default::default() },
    )
    .expect("launch Chrome");
    first.page.goto(&format!("{origin}/")).expect("goto signed-in page");
    let state = first.storage_state().expect("capture storage state");
    assert!(
        state.cookies.iter().any(|c| c.name == "sid" && c.value == "abc123"),
        "cookie not captured: {:?}",
        state.cookies
    );
    let local = state
        .origins
        .iter()
        .find(|o| o.origin == origin)
        .unwrap_or_else(|| panic!("no origin entry for {origin}: {:?}", state.origins));
    assert!(
        local.local_storage.iter().any(|i| i.name == "token" && i.value == "xyz789"),
        "localStorage not captured: {:?}",
        local.local_storage
    );

    // Save to a storageState file and read it back: nothing is lost in the trip.
    let file = std::env::temp_dir().join(format!("d2d-cdp-auth-{}", std::process::id())).join("state.json");
    save_state(&file, &state).expect("save storageState");
    let loaded = load_state(&file).expect("load storageState");
    assert_eq!(loaded, state);
    first.close();

    // Replay into a fresh browser: the page sees the same cookie and localStorage without signing in again.
    let second = open_session(
        &launch_cfg(),
        SessionOptions { viewport, chrome: Some(chrome), auth: Some(loaded), ..Default::default() },
    )
    .expect("launch Chrome with auth");
    second.page.goto(&format!("{origin}/plain")).expect("goto plain page");
    let seen = second
        .page
        .evaluate("({ cookie: document.cookie, token: localStorage.getItem('token') })")
        .expect("read cookie and storage");
    assert_eq!(seen["token"], json!("xyz789"), "{seen}");
    assert!(seen["cookie"].as_str().unwrap_or_default().contains("sid=abc123"), "{seen}");
    second.close();

    let _ = std::fs::remove_dir_all(file.parent().expect("parent dir"));
}
