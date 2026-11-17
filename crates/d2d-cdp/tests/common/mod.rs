//! Shared test helpers: a local page server (so pages have real origins, iframes can be same- or
//! cross-origin) and the browser/ffmpeg locators. Browser-dependent tests skip with a note when none is found.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

/// A route: request path, content type, body.
pub type Route = (&'static str, &'static str, String);

/// Chrome launches are heavy. With several running at once one DevTools socket dropped ("Connection closed") and
/// clicks or wheel events were lost, so every browser test holds this lock for its whole body.
static BROWSER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The browser lock. Bind it to a `_serial` local at the top of a browser test; it releases when the test returns.
pub fn serial() -> std::sync::MutexGuard<'static, ()> {
    BROWSER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Serves `routes` on an ephemeral 127.0.0.1 port from a background thread that lives until the test binary exits.
/// Returns the port. Unknown paths get a 404, so a mistyped URL fails loudly instead of loading an empty page.
pub fn serve(routes: Vec<Route>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
    let port = listener.local_addr().expect("test server address").port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let routes = routes.clone();
            thread::spawn(move || {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let target = head.split_whitespace().nth(1).unwrap_or("/");
                let path = target.split('?').next().unwrap_or("/");
                let reply = match routes.iter().find(|(p, _, _)| *p == path) {
                    Some((_, ct, body)) => format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                    None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                };
                let _ = stream.write_all(reply.as_bytes());
            });
        }
    });
    port
}

/// The Chrome to test with: the engine's own lookup (`DIFF2DEMO_CHROME`, then the installed or Playwright build).
/// `None` means the caller prints a skip note and returns.
pub fn chrome() -> Option<PathBuf> {
    d2d_cdp::find_chrome().ok()
}

/// The ffmpeg for capture tests: only `DIFF2DEMO_FFMPEG`, never a hard-coded path.
pub fn ffmpeg() -> Option<PathBuf> {
    std::env::var_os("DIFF2DEMO_FFMPEG").map(PathBuf::from).filter(|p| p.is_file())
}

/// `Intl.DateTimeFormat` locale and timezone of this host, as Node reports them (the TS test's oracle).
/// `None` when Node is not installed.
pub fn node_intl() -> Option<(String, String)> {
    let out = std::process::Command::new("node")
        .args(["-e", "const r = Intl.DateTimeFormat().resolvedOptions(); console.log(r.locale + '\\n' + r.timeZone)"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = text.lines();
    Some((lines.next()?.to_string(), lines.next()?.to_string()))
}
