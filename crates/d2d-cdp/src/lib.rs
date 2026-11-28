//! Browser engine for diff2demo: drives a Chromium over the Chrome DevTools Protocol.
//!
//! Layers, bottom up: `cdp` (the JSON-RPC session), `browser` (launch, attach, contexts, storage state), `page` (one
//! target with frame tracking and network idle), `frames` and `locate` (finding elements across iframes), `input` and
//! `keys` (CDP mouse and keyboard), `js` (the in-page selector engine and element operations), `actor` (performs one
//! `Action`), `capture` (the screencast that films an Action), `snapshot` (one page's accessibility tree), and `auth`
//! (storage state capture and replay).

use std::path::{Path, PathBuf};

use d2d_types::{Result, err};

pub mod actor;
pub mod auth;
pub mod browser;
pub mod capture;
pub mod cdp;
pub mod frames;
pub mod input;
pub mod js;
pub mod keys;
pub mod locate;
pub mod page;
pub mod snapshot;

/// The Chrome to drive, in order: `DIFF2DEMO_CHROME`, the Chrome for Testing that `diff2demo setup` installed, a
/// Playwright cache build (a developer's machine), Google Chrome in /Applications, then `chrome` / `chromium` on PATH.
/// The lookup is repeated on every call: it is a few `stat`s, and a cached answer would outlive an install or removal.
pub fn find_chrome() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("DIFF2DEMO_CHROME").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        return if p.is_file() { Ok(p) } else { Err(err!("DIFF2DEMO_CHROME={} is not a file", p.display())) };
    }
    if let Some(p) = d2d_setup::chrome::find_installed() {
        return Ok(p);
    }
    if let Some(p) = playwright_chrome() {
        return Ok(p);
    }
    if cfg!(target_os = "macos") {
        let app = PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
        if app.is_file() {
            return Ok(app);
        }
    }
    for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"] {
        if let Some(p) = d2d_types::util::which(name) {
            return Ok(p);
        }
    }
    Err(err!(
        "No Chrome found: run diff2demo setup --only chromium to install Chrome for Testing, \
         or set DIFF2DEMO_CHROME to a Chromium binary."
    ))
}

/// The newest `chromium-<build>` under Playwright's cache (or `PLAYWRIGHT_BROWSERS_PATH`), if it has a Chrome.
/// Newest is by build number, not by name, so `chromium-999` is older than `chromium-1254`.
fn playwright_chrome() -> Option<PathBuf> {
    let root = match std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            if cfg!(target_os = "macos") {
                home.join("Library/Caches/ms-playwright")
            } else {
                home.join(".cache/ms-playwright")
            }
        }
    };
    let mut builds: Vec<(u32, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let n = path.file_name()?.to_str()?.strip_prefix("chromium-")?.parse().ok()?;
            Some((n, path))
        })
        .collect();
    builds.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    builds.iter().find_map(|(_, dir)| playwright_binary(dir))
}

/// Where Playwright puts the Chrome binary inside one `chromium-<build>` folder.
fn playwright_binary(dir: &Path) -> Option<PathBuf> {
    let rel: &[&str] = if cfg!(target_os = "macos") {
        &["chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
          "chrome-mac/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"]
    } else {
        &["chrome-linux/chrome", "chrome-linux64/chrome"]
    };
    rel.iter().map(|r| dir.join(r)).find(|p| p.is_file())
}
