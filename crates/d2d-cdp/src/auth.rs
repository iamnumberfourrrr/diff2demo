//! Auth Profiles: sign in once in a visible browser; the signed-in state is reused by later recordings.
//!
//! The file is Playwright's storageState JSON (`{cookies, origins}`), so a profile saved by the TS build loads
//! here unchanged, and the other way round.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use d2d_types::error::Ctx;
use d2d_types::user::auth_profile_path;
use d2d_types::{Result, err};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::browser::{self, Session};
use crate::cdp::{Event, Scope, Session as CdpSession};
use crate::page::Page;

/// The saved signed-in state of one browser context.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct State {
    #[serde(default)]
    pub cookies: Vec<Cookie>,
    #[serde(default)]
    pub origins: Vec<Origin>,
}

/// A cookie as Chrome reports and accepts it. `expires` is seconds since the epoch, `-1` for a session cookie.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: f64,
    pub http_only: bool,
    pub secure: bool,
    /// Omitted when the cookie has no SameSite attribute; Playwright writes it as `Strict`/`Lax`/`None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
}

/// localStorage of one origin (`https://host:port`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub origin: String,
    pub local_storage: Vec<Item>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub value: String,
}

/// The profile's state, or the error telling the author how to make it.
pub fn load_profile(name: &str) -> Result<State> {
    let path = auth_profile_path(name)?;
    if !path.is_file() {
        return Err(err!("No Auth Profile \"{name}\". Create it: diff2demo auth login {name}"));
    }
    load_state(&path)
}

/// Reads a storageState file. Missing `cookies`/`origins` mean empty, as Playwright reads them.
pub fn load_state(path: &Path) -> Result<State> {
    let text = fs::read_to_string(path).ctx(format!("reading {}", path.display()))?;
    serde_json::from_str(&text).ctx(format!("parsing {}", path.display()))
}

/// Writes a storageState file, creating its folder.
pub fn save_state(path: &Path, state: &State) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).ctx(format!("creating {}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(state)?;
    fs::write(path, text + "\n").ctx(format!("writing {}", path.display()))
}

/// Puts the profile's cookies into browser context `ctx` (`None`: the browser's default context).
pub(crate) fn apply_cookies(browser: &CdpSession, ctx: Option<&str>, st: &State) -> Result<()> {
    if st.cookies.is_empty() {
        return Ok(());
    }
    let mut params = json!({"cookies": st.cookies});
    if let Some(c) = ctx {
        params["browserContextId"] = json!(c);
    }
    browser.call("Storage.setCookies", params).map(|_| ())
}

/// Restores localStorage on every navigation of `page`: the script writes only into the origins the profile
/// names, and only once per document, so the page's own writes are never overwritten.
pub(crate) fn apply_origins(page: &Page, st: &State) -> Result<()> {
    let entries: Vec<Value> = st
        .origins
        .iter()
        .filter(|o| !o.local_storage.is_empty())
        .map(|o| {
            let items: Vec<[&str; 2]> = o.local_storage.iter().map(|i| [i.name.as_str(), i.value.as_str()]).collect();
            json!({"origin": o.origin, "items": items})
        })
        .collect();
    if entries.is_empty() {
        return Ok(());
    }
    let source = format!(
        "(() => {{ for (const e of {}) {{ if (location.origin !== e.origin) continue; \
         for (const [k, v] of e.items) {{ try {{ localStorage.setItem(k, v); }} catch (_) {{}} }} }} }})();",
        serde_json::to_string(&entries)?
    );
    page.session.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": source}))?;
    Ok(())
}

/// Reads the cookies of `ctx` and the localStorage of each origin in `origins`.
/// Origins with no items are omitted, as Playwright omits them.
pub(crate) fn capture(browser: &CdpSession, page: &Page, ctx: Option<&str>, origins: &[String]) -> Result<State> {
    let mut params = json!({});
    if let Some(c) = ctx {
        params["browserContextId"] = json!(c);
    }
    let cookies = browser.call("Storage.getCookies", params)?;
    let cookies: Vec<Cookie> = serde_json::from_value(cookies.get("cookies").cloned().unwrap_or(json!([])))?;
    page.session.call("DOMStorage.enable", json!({}))?;
    let mut out = Vec::new();
    for origin in origins {
        let reply = page.session.call(
            "DOMStorage.getDOMStorageItems",
            json!({"storageId": {"securityOrigin": origin, "isLocalStorage": true}}),
        )?;
        let items: Vec<Item> = reply
            .get("entries")
            .and_then(Value::as_array)
            .map(|es| {
                es.iter()
                    .filter_map(|e| {
                        let pair = e.as_array()?;
                        Some(Item {
                            name: pair.first()?.as_str()?.to_string(),
                            value: pair.get(1)?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !items.is_empty() {
            out.push(Origin { origin: origin.clone(), local_storage: items });
        }
    }
    Ok(State { cookies, origins: out })
}

/// A visible browser on the sign-in page. The author signs in, closes the tab, and `save` writes the profile.
pub struct LoginWindow {
    session: Session,
    file: PathBuf,
    /// Every origin the page navigated to: localStorage is read per origin, and Chrome gives no list of them.
    origins: Arc<Mutex<BTreeSet<String>>>,
    /// Set when the author closes our tab.
    closed: Arc<AtomicBool>,
}

impl LoginWindow {
    /// `true` once the author has closed the sign-in tab. Callers poll this; saving still works after.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst) || self.session.conn.is_closed()
    }

    /// Writes the profile from the browser's current cookies and storage, then closes the browser.
    /// Returns the file written.
    pub fn save(self) -> Result<PathBuf> {
        let origins: Vec<String> = self.origins.lock().map(|o| o.iter().cloned().collect()).unwrap_or_default();
        let state = {
            let browser = self.session.conn.browser();
            capture(&browser, &self.session.page, self.session.context_id(), &origins)?
        };
        save_state(&self.file, &state)?;
        Ok(self.file.clone())
    }
}

/// Opens `url` in a visible browser for the author to sign in. Resolves only once the page has loaded, so a
/// caller can say "a window is open" truthfully; an unreachable URL is an error and leaves no browser behind.
pub fn open_login(name: &str, url: &str) -> Result<LoginWindow> {
    let file = auth_profile_path(name)?;
    let session = browser::open_login_session()?;
    let origins = Arc::new(Mutex::new(BTreeSet::new()));
    let closed = Arc::new(AtomicBool::new(false));
    {
        let origins = origins.clone();
        session.page.session.on("Page.frameNavigated", move |_, ev: &Event| {
            if let Some(o) = frame_origin(ev) {
                if let Ok(mut set) = origins.lock() {
                    set.insert(o);
                }
            }
        });
    }
    {
        let closed = closed.clone();
        let target = session.page.target_id.clone();
        session.conn.on(Scope::Browser, Some("Target.detachedFromTarget"), move |_, ev: &Event| {
            if ev.params.get("targetId").and_then(Value::as_str) == Some(target.as_str()) {
                closed.store(true, Ordering::SeqCst);
            }
        });
    }
    session
        .page
        .goto(url)
        .map_err(|e| err!("Could not open {url}: {}", e.0.lines().next().unwrap_or(&e.0)))?;
    session.page.session.fire("Page.bringToFront", json!({}));
    Ok(LoginWindow { session, file, origins, closed })
}

/// The origin of the frame a `Page.frameNavigated` event reports, if it is a real web origin.
pub(crate) fn frame_origin(ev: &Event) -> Option<String> {
    let url = ev.params.pointer("/frame/url")?.as_str()?;
    let scheme_end = url.find("://")?;
    if !url[..scheme_end].starts_with("http") {
        return None;
    }
    let rest = &url[scheme_end + 3..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    Some(format!("{}{}", &url[..scheme_end + 3], &rest[..host_end]))
}
