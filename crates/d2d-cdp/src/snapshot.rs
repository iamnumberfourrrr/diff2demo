//! The Target App as the planner sees it when there is no code change to read: one page's accessibility tree.
//! Port of `packages/core/src/engine/snapshot.ts`.

use std::thread;
use std::time::{Duration, Instant};

use d2d_types::Result;
use d2d_types::config::BrowserConfig;

use crate::browser::{SessionOptions, open_session};
use crate::locate::observe;

/// Opens `url` in a browser set up like filming's (same source, viewport and Auth Profile) and returns its address
/// and accessibility snapshot: roles, names, texts and link URLs, which is what selectors and `goto` paths are
/// written from.
pub fn snapshot_page(browser: &BrowserConfig, opts: SessionOptions, url: &str) -> Result<String> {
    let s = open_session(browser, opts)?;
    s.page.goto(url)?;
    // Apps that render after load (SPAs) need a moment; a page that keeps polling is snapshotted as it is. The
    // session is torn down when `s` drops, after the snapshot is taken.
    let start = Instant::now();
    while !s.page.network_idle(Duration::from_millis(500)) {
        if start.elapsed() >= Duration::from_secs(5) {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(format!("Address: {}\n{}", s.page.url()?, observe(&s.page, None)))
}
