//! A Brief's planner is shown the pages the start page links to, not only the start page.
//! Skips with a note when no Chrome is found.

mod common;

use std::sync::Mutex;

use d2d_cdp::browser::SessionOptions;
use d2d_cdp::snapshot::explore_pages;
use d2d_types::config::{BrowserConfig, BrowserSource, Viewport};

fn page(body: &str) -> String {
    format!("<!doctype html><html><body>{body}</body></html>")
}

#[test]
fn linked_pages_are_read_once_per_shape_and_risky_links_are_left_alone() {
    let _serial = common::serial();
    let Some(chrome) = common::chrome() else { return };
    let port = common::serve(vec![
        (
            "/",
            "text/html",
            page(
                r##"<h1>Tasks</h1><a href="/tasks/1">Buy milk</a><a href="/tasks/2">Walk dog</a>
                <a href="/settings">Settings</a><a href="/logout">Log out</a><a href="/tasks/1/delete">Delete</a>
                <a href="https://example.com/docs">Docs</a><a href="#top">Top</a>"##,
            ),
        ),
        ("/tasks/1", "text/html", page(r#"<h1>Buy milk</h1><button>Mark done</button>"#)),
        ("/tasks/2", "text/html", page(r#"<h1>Walk dog</h1>"#)),
        ("/settings", "text/html", page(r#"<h1>Settings</h1><a href="/settings/billing">Billing</a>"#)),
        ("/settings/billing", "text/html", page(r#"<h1>Billing</h1><button>Upgrade plan</button>"#)),
        ("/logout", "text/html", page("<h1>Signed out</h1>")),
        ("/tasks/1/delete", "text/html", page("<h1>Deleted</h1>")),
    ]);
    let opts = SessionOptions { viewport: Viewport { width: 800, height: 600 }, chrome: Some(chrome), ..Default::default() };
    let cfg = BrowserConfig { source: BrowserSource::Launch, endpoint: None, headed: None };
    let read: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let out = explore_pages(&cfg, opts, &format!("http://127.0.0.1:{port}/"), &|m| read.lock().unwrap().push(m.trim().to_string()))
        .expect("explore");

    assert!(out.starts_with(&format!("Address: http://127.0.0.1:{port}/\n")), "{out}");
    assert!(out.contains("--- Another page, at /tasks/1 ---"), "{out}");
    assert!(out.contains(r#"button "Mark done""#), "{out}");
    assert!(out.contains("--- Another page, at /settings ---"), "{out}");
    // Two clicks away is still read.
    assert!(out.contains("--- Another page, at /settings/billing ---") && out.contains(r#"button "Upgrade plan""#), "{out}");
    // The second list item opens the same kind of page; sign-out and delete links are never opened.
    assert!(!out.contains("at /tasks/2 ---"), "{out}");
    assert!(!out.contains("Signed out") && !out.contains("Deleted"), "{out}");
    assert_eq!(*read.lock().unwrap(), ["read /tasks/1", "read /settings", "read /settings/billing"]);
}
