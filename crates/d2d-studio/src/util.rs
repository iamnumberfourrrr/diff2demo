//! Small helpers shared by the Studio modules: time, ids, paths, URLs and JSON files.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use d2d_types::{Error, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;

/// Locks a mutex, ignoring poisoning. A job thread that panicked must not wedge the server; the state it left
/// behind is still the best available.
pub fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Milliseconds since the Unix epoch. Injected so tests can drive time.
#[derive(Clone)]
pub struct Clock(Arc<dyn Fn() -> u64 + Send + Sync>);

impl Clock {
    pub fn new(f: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        Clock(Arc::new(f))
    }

    pub fn system() -> Self {
        Clock::new(wall_ms)
    }

    pub fn now_ms(&self) -> u64 {
        (self.0)()
    }
}

pub fn wall_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// `Date#toISOString` for a millisecond timestamp, e.g. `2023-11-14T22:13:20.123Z`.
pub fn iso_ms(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    let rem = ms % 86_400_000;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
        rem % 1000
    )
}

pub fn now() -> String {
    iso_ms(wall_ms())
}

pub fn iso_of(t: SystemTime) -> String {
    iso_ms(t.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_millis() as u64)
}

/// `n` random bytes as 2n lowercase hex characters.
pub fn random_hex(n: usize) -> Result<String> {
    let mut buf = vec![0u8; n];
    fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(d2d_types::util::hex(&buf))
}

/// The first line of `s`, without its newline.
pub fn first_line(s: &str) -> &str {
    s.split('\n').next().unwrap_or("").trim_end_matches('\r')
}

/// `path.resolve(p)`: an absolute, normalized path (relative paths resolve against the working directory).
pub fn resolve(p: &str) -> PathBuf {
    let raw = Path::new(p);
    let joined = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")).join(raw)
    };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `encodeURIComponent`.
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Writes `value` as pretty JSON plus a newline, atomically (temp file then rename).
pub fn write_json(file: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    let tmp = file.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, file)?;
    Ok(())
}

pub fn read_json<T: DeserializeOwned>(file: &Path) -> Result<T> {
    let bytes = fs::read(file).map_err(|e| Error::new(format!("{}: {e}", file.display())))?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// `scheme://host[:port]` of an http(s) URL, or None when it has no scheme and host.
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    if authority.is_empty() || authority.contains('@') && authority.ends_with('@') {
        return None;
    }
    let default_port = if scheme == "http" { ":80" } else { ":443" };
    let host = authority.strip_suffix(default_port).unwrap_or(&authority);
    Some(format!("{scheme}://{host}"))
}

/// `new URL(path, base)` for the cases the Studio needs: absolute URLs pass through, `/x` is origin-relative,
/// anything else is relative to the base's directory.
pub fn join_url(base: &str, path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let origin = origin_of(base).unwrap_or_else(|| base.trim_end_matches('/').to_string());
    if path.starts_with('/') {
        return format!("{origin}{path}");
    }
    let after_origin = base.get(origin.len()..).unwrap_or("");
    let before_query = after_origin.split(['?', '#']).next().unwrap_or("");
    let dir = match before_query.rfind('/') {
        Some(i) => &before_query[..=i],
        None => "/",
    };
    format!("{origin}{dir}{path}")
}

/// An [`HttpError`] as a plain error (jobs report the message only).
pub fn herr(e: d2d_http::HttpError) -> Error {
    Error(e.message)
}

/// A failure on the way to a response: the status and message the client sees. A plain `Error` (I/O, a broken file,
/// an engine failure) is a 500 with its message, as `http.ts` answers any error that is not an `HttpError`.
#[derive(Debug)]
pub struct Fail(pub d2d_http::HttpError);

impl Fail {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Fail(d2d_http::HttpError::new(status, message))
    }
}

impl From<d2d_http::HttpError> for Fail {
    fn from(e: d2d_http::HttpError) -> Self {
        Fail(e)
    }
}

impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Fail::new(500, e.0)
    }
}

impl From<Fail> for d2d_http::HttpError {
    fn from(f: Fail) -> Self {
        f.0
    }
}

/// The same rule and wording as `auth_profile_path` of `d2d-types`, without creating the user's `auth` directory.
pub fn check_profile_name(name: &str) -> Result<()> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        return Err(Error(format!("Invalid Auth Profile name \"{name}\" (letters, digits, . _ - only)")));
    }
    Ok(())
}

/// A demo title as a file name: lower-case, runs of anything else become `-`, edges trimmed, `demo` if nothing is left.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in title.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    if out.is_empty() { "demo".into() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_ms_matches_date_to_iso_string() {
        assert_eq!(iso_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_ms(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(iso_ms(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn encode_component_matches_encode_uri_component() {
        assert_eq!(encode_component("a b/c(d)*é"), "a%20b%2Fc(d)*%C3%A9");
    }

    #[test]
    fn origin_and_join_url() {
        assert_eq!(origin_of("HTTP://Example.com:80/x?y#z").as_deref(), Some("http://example.com"));
        assert_eq!(origin_of("https://a.test:8443/").as_deref(), Some("https://a.test:8443"));
        assert_eq!(origin_of("file:///tmp"), None);
        assert_eq!(join_url("http://localhost:3000", "/cart"), "http://localhost:3000/cart");
        assert_eq!(join_url("http://localhost:3000/app/", "cart"), "http://localhost:3000/app/cart");
        assert_eq!(join_url("http://h/a?x=1", "https://other/y"), "https://other/y");
    }

    #[test]
    fn resolve_normalizes_dots() {
        assert_eq!(resolve("/a/b/../c/./d"), PathBuf::from("/a/c/d"));
    }

    #[test]
    fn first_line_and_random_hex() {
        assert_eq!(first_line("one\r\ntwo"), "one");
        assert_eq!(first_line(""), "");
        assert_eq!(random_hex(6).map(|s| s.len()).unwrap_or(0), 12);
    }

    #[test]
    fn json_files_round_trip_atomically() {
        let dir = std::env::temp_dir().join(format!("d2d-util-{}", random_hex(4).unwrap_or_default()));
        let file = dir.join("nested/x.json");
        write_json(&file, &vec![1, 2, 3]).unwrap_or(());
        let back: Vec<i32> = read_json(&file).unwrap_or_default();
        assert_eq!(back, vec![1, 2, 3]);
        let _ = fs::remove_dir_all(&dir);
    }
}
