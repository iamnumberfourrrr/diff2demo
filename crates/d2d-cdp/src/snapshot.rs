//! The Target App as the planner sees it when there is no code change to read: the start page's accessibility
//! tree, and the trees of the pages it links to.
//! Port of `packages/core/src/engine/snapshot.ts`.

use std::collections::{BTreeSet, VecDeque};
use std::thread;
use std::time::{Duration, Instant};

use d2d_types::Result;
use d2d_types::config::BrowserConfig;

use crate::browser::{SessionOptions, open_session};
use crate::locate::observe;
use crate::page::Page;

/// Opens `url` in a browser set up like filming's (same source, viewport and Auth Profile) and returns its address
/// and accessibility snapshot: roles, names, texts and link URLs, which is what selectors and `goto` paths are
/// written from.
pub fn snapshot_page(browser: &BrowserConfig, opts: SessionOptions, url: &str) -> Result<String> {
    let s = open_session(browser, opts)?;
    s.page.goto(url)?;
    // Apps that render after load (SPAs) need a moment; a page that keeps polling is snapshotted as it is. The
    // session is torn down when `s` drops, after the snapshot is taken.
    settle(&s.page);
    Ok(format!("Address: {}\n{}", s.page.url()?, observe(&s.page, None)))
}

/// Apps that render after load (SPAs) need a moment; a page that keeps polling is taken as it is.
fn settle(page: &Page) {
    let start = Instant::now();
    while !page.network_idle(Duration::from_millis(500)) {
        if start.elapsed() >= Duration::from_secs(5) {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// How many pages beyond the start page a Brief's planner is shown.
pub const EXPLORE_PAGES: usize = 8;
/// Links are followed this many clicks away from the start page.
const EXPLORE_DEPTH: usize = 2;
/// Each further page's outline is cut to this many characters, so eight of them stay a readable prompt.
const EXPLORE_PAGE_CHARS: usize = 5000;

/// A link is not followed when opening it could change something: it only takes a GET to sign out or delete.
const UNSAFE_WORDS: [&str; 12] = [
    "logout", "log-out", "signout", "sign-out", "delete", "remove", "destroy", "unsubscribe", "cancel", "revoke",
    "export", "download",
];

const LINKS_JS: &str = r#"JSON.stringify([...document.querySelectorAll('a[href]')].filter(a => !a.hasAttribute('download') && (!a.target || a.target === '_self')).map(a => [a.href, (a.innerText || a.getAttribute('aria-label') || '').trim().slice(0, 80)]))"#;

/// `snapshot_page`, then the same for the pages the start page links to (same origin, breadth first, at most
/// `EXPLORE_PAGES`), so a Brief's planner can write Steps for pages it would otherwise have to guess. Only links
/// are followed: nothing is clicked or typed, and links that read like sign-out or delete are left alone. One page
/// per URL shape (`/tasks/1` stands for `/tasks/2`). A page that fails to open is skipped. `log` hears each path.
pub fn explore_pages(browser: &BrowserConfig, opts: SessionOptions, url: &str, log: &dyn Fn(&str)) -> Result<String> {
    let s = open_session(browser, opts)?;
    s.page.goto(url)?;
    settle(&s.page);
    let first = s.page.url()?;
    let mut out = format!("Address: {first}\n{}", observe(&s.page, None));
    let Some(origin) = origin_of(&first) else { return Ok(out) };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(shape_of(&first, &origin));
    seen.insert(shape_of(url, &origin));
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    enqueue(&s.page, &origin, 1, &mut seen, &mut queue);
    let mut visited = 0;
    while let Some((link, depth)) = queue.pop_front() {
        if visited >= EXPLORE_PAGES {
            break;
        }
        if s.page.goto(&link).is_err() {
            continue;
        }
        settle(&s.page);
        let Ok(at) = s.page.url() else { continue };
        // A redirect off the app (single sign-on, a docs site) or back to a page already read adds nothing.
        if origin_of(&at).as_deref() != Some(origin.as_str()) {
            continue;
        }
        let shape = shape_of(&at, &origin);
        if at != link && !seen.insert(shape) {
            continue;
        }
        visited += 1;
        let path = &at[origin.len()..];
        log(&format!("  read {path}"));
        let tree = observe(&s.page, None);
        let tree = if tree.chars().count() > EXPLORE_PAGE_CHARS {
            let cut: String = tree.chars().take(EXPLORE_PAGE_CHARS).collect();
            format!("{cut}\n…[truncated]")
        } else {
            tree
        };
        out.push_str(&format!("\n\n--- Another page, at {path} ---\n{tree}"));
        if depth < EXPLORE_DEPTH {
            enqueue(&s.page, &origin, depth + 1, &mut seen, &mut queue);
        }
    }
    Ok(out)
}

fn enqueue(page: &Page, origin: &str, depth: usize, seen: &mut BTreeSet<String>, queue: &mut VecDeque<(String, usize)>) {
    let Ok(v) = page.evaluate(LINKS_JS) else { return };
    let Some(links) = v.as_str().and_then(|t| serde_json::from_str::<Vec<(String, String)>>(t).ok()) else { return };
    for (href, text) in links {
        let href = href.split('#').next().unwrap_or_default().to_string();
        if origin_of(&href).as_deref() != Some(origin) {
            continue;
        }
        let low = format!("{} {}", href[origin.len()..].to_lowercase(), text.to_lowercase());
        if UNSAFE_WORDS.iter().any(|w| low.contains(w)) || low.contains("log out") || low.contains("sign out") {
            continue;
        }
        if seen.insert(shape_of(&href, origin)) {
            queue.push_back((href, depth));
        }
    }
}

/// `scheme://host[:port]` of an http(s) URL.
fn origin_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"))?;
    let scheme_len = url.len() - rest.len();
    let host_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    (host_len > 0).then(|| url[..scheme_len + host_len].to_string())
}

/// A URL's path with its query dropped and id-like segments (numbers, UUIDs, long hex) replaced, so list items
/// that open the same kind of page count once.
fn shape_of(url: &str, origin: &str) -> String {
    let path = url.strip_prefix(origin).unwrap_or(url);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let digits = p.chars().filter(char::is_ascii_digit).count();
            let hexish = p.len() >= 16 && p.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
            if hexish || (digits > 0 && digits * 2 >= p.len()) { ":id" } else { p }
        })
        .collect();
    format!("/{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_items_share_a_shape() {
        let o = "http://localhost:3000";
        assert_eq!(origin_of("http://localhost:3000/tasks/1?x=1").as_deref(), Some(o));
        assert_eq!(shape_of("http://localhost:3000/tasks/1?x=1", o), "/tasks/:id");
        assert_eq!(shape_of("http://localhost:3000/tasks/42/edit", o), "/tasks/:id/edit");
        assert_eq!(shape_of("http://localhost:3000/u/3f2b8c1e-aaaa-bbbb-cccc-1234567890ab", o), "/u/:id");
        assert_eq!(shape_of("http://localhost:3000/", o), "/");
        assert_eq!(shape_of("http://localhost:3000/settings", o), "/settings");
        assert_eq!(origin_of("mailto:a@b.c"), None);
    }
}
