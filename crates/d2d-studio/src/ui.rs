//! The built Studio UI, embedded at compile time (`build.rs` writes the table from `d2d-ui/dist`). Unknown paths fall
//! back to `index.html` so the single-page app's client routes load. With no build the Studio says so instead of 404.

use d2d_http::{percent_decode, HttpError, HttpResult, Request, Response};

include!(concat!(env!("OUT_DIR"), "/ui_table.rs"));

const NOT_BUILT: &str = r#"<!doctype html><meta charset="utf-8"><title>diff2demo Studio</title>
<body style="font-family:system-ui;padding:2rem;max-width:40rem">
<h1>Studio UI not built</h1>
<p>Run <code>scripts/build-ui.sh</code> to build the UI, then rebuild the Studio.</p>
</body>"#;

/// Serves the embedded UI for `GET`/`HEAD`. `index.html` is revalidated on every load because it names the hashed
/// bundles of the current build; the hashed assets are immutable and cached freely.
pub fn serve_ui(req: &Request) -> HttpResult {
    if req.method != "GET" && req.method != "HEAD" {
        return Err(HttpError::new(405, format!("{} is not allowed here", req.method)));
    }
    if UI_ASSETS.is_empty() {
        return Ok(Response::html(NOT_BUILT));
    }
    let rel = percent_decode(&req.path).unwrap_or_default();
    let rel = rel.trim_start_matches('/');
    let index = UI_ASSETS.iter().find(|(p, _, _)| *p == "index.html");
    let asset = if rel.is_empty() { None } else { UI_ASSETS.iter().find(|(p, _, _)| *p == rel) };
    let (path, content_type, gz) = match asset.or(index) {
        Some(e) => *e,
        None => return Ok(Response::html(NOT_BUILT)),
    };
    Ok(Response::gzipped(content_type, gz, path == "index.html"))
}
