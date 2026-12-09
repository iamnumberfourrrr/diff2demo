//! HTTPS without a TLS stack: requests go through the system `curl` (a prerequisite `doctor` checks), which keeps
//! the binary small. Headers (which carry API keys) and the URL are passed to curl on stdin as a config file,
//! never as arguments, so they do not show up in `ps`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::util::now_millis;
use crate::{Error, Result};

#[derive(Clone, Debug, Default)]
pub struct Request {
    /// `GET` when empty and there is no body, else `POST`.
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Whole-request limit; 0 = 300.
    pub timeout_secs: u64,
}

#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    /// Lower-case names, in order, of the final response (redirect hops are dropped).
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn json(&self) -> Result<serde_json::Value> {
        Ok(serde_json::from_slice(&self.body)?)
    }
}

fn quote(v: &str) -> String {
    let mut s = String::from("\"");
    for c in v.chars() {
        match c {
            '\\' => s.push_str("\\\\"),
            '"' => s.push_str("\\\""),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

fn curl() -> Command {
    let mut c = Command::new("curl");
    c.args(["--silent", "--show-error", "--config", "-"]);
    c
}

fn run_curl(mut cmd: Command, config: &str) -> Result<std::process::Output> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error(format!("curl is required (could not run it: {e}); install curl")))?;
    child.stdin.take().expect("piped").write_all(config.as_bytes())?;
    Ok(child.wait_with_output()?)
}

/// One request; any HTTP status is a successful `Response` (callers read `status`). Network failures are errors.
pub fn request(req: &Request) -> Result<Response> {
    let mut cfg = format!("url = {}\n", quote(&req.url));
    let method = match (req.method.as_str(), &req.body) {
        ("", Some(_)) => "POST",
        ("", None) => "GET",
        (m, _) => m,
    };
    cfg.push_str(&format!("request = {}\n", quote(method)));
    for (k, v) in &req.headers {
        cfg.push_str(&format!("header = {}\n", quote(&format!("{k}: {v}"))));
    }
    let tmp = std::env::temp_dir();
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stem = format!("d2d-http-{}-{}-{}", std::process::id(), now_millis(), SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let (body_in, body_out, head_out) = (tmp.join(format!("{stem}.in")), tmp.join(format!("{stem}.out")), tmp.join(format!("{stem}.head")));
    if let Some(b) = &req.body {
        std::fs::write(&body_in, b)?;
        cfg.push_str(&format!("data-binary = {}\n", quote(&format!("@{}", body_in.display()))));
    }
    cfg.push_str(&format!("output = {}\n", quote(&body_out.display().to_string())));
    cfg.push_str(&format!("dump-header = {}\n", quote(&head_out.display().to_string())));
    cfg.push_str(&format!("max-time = {}\n", if req.timeout_secs == 0 { 300 } else { req.timeout_secs }));
    cfg.push_str("write-out = \"%{http_code}\"\n");
    let mut cmd = curl();
    cmd.arg("--location");
    let out = run_curl(cmd, &cfg);
    let body = std::fs::read(&body_out).unwrap_or_default();
    let head = std::fs::read_to_string(&head_out).unwrap_or_default();
    let _ = std::fs::remove_file(&body_in);
    let _ = std::fs::remove_file(&body_out);
    let _ = std::fs::remove_file(&head_out);
    let out = out?;
    if !out.status.success() {
        return Err(Error(format!("{} {}: {}", method, req.url, String::from_utf8_lossy(&out.stderr).trim())));
    }
    let status = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0);
    Ok(Response { status, headers: parse_headers(&head), body })
}

/// The headers of the last response in a curl `--dump-header` file (redirects write one block each).
fn parse_headers(dump: &str) -> Vec<(String, String)> {
    let last = dump.replace("\r\n", "\n").split("\n\n").filter(|b| b.trim_start().starts_with("HTTP/")).last().unwrap_or("").to_string();
    last.lines()
        .skip(1)
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())))
        .collect()
}

/// POST JSON, expect a 2xx, return the parsed JSON body.
pub fn post_json(url: &str, headers: &[(String, String)], body: &serde_json::Value, timeout_secs: u64) -> Result<serde_json::Value> {
    let mut h = headers.to_vec();
    h.push(("content-type".into(), "application/json".into()));
    let r = request(&Request {
        method: "POST".into(),
        url: url.into(),
        headers: h,
        body: Some(serde_json::to_vec(body)?),
        timeout_secs,
    })?;
    if !r.ok() {
        return Err(Error(format!("{url} answered {}: {}", r.status, r.text().chars().take(500).collect::<String>())));
    }
    r.json()
}

/// One part of a multipart form.
pub enum FormPart<'a> {
    Text(&'a str),
    File(&'a Path),
}

/// POST a multipart form, expect a 2xx, return the parsed JSON body. Text parts are sent as they are (curl's
/// `form-string`), so a value that starts with `@` or `<` is text, never a file to read.
pub fn post_form(url: &str, headers: &[(String, String)], parts: &[(&str, FormPart<'_>)], timeout_secs: u64) -> Result<serde_json::Value> {
    let mut cfg = format!("url = {}\nrequest = \"POST\"\n", quote(url));
    for (k, v) in headers {
        cfg.push_str(&format!("header = {}\n", quote(&format!("{k}: {v}"))));
    }
    for (name, part) in parts {
        match part {
            FormPart::Text(v) => cfg.push_str(&format!("form-string = {}\n", quote(&format!("{name}={v}")))),
            // A path is quoted for curl's form syntax, which splits on `;` and `,` otherwise.
            FormPart::File(p) => {
                let path = p.display().to_string().replace('\\', r"\\").replace('"', r#"\""#);
                cfg.push_str(&format!("form = {}\n", quote(&format!("{name}=@\"{path}\""))));
            }
        }
    }
    let tmp = std::env::temp_dir();
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let body_out = tmp.join(format!("d2d-form-{}-{}-{}.out", std::process::id(), now_millis(), SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    cfg.push_str(&format!("output = {}\n", quote(&body_out.display().to_string())));
    cfg.push_str(&format!("max-time = {}\n", if timeout_secs == 0 { 300 } else { timeout_secs }));
    cfg.push_str("write-out = \"%{http_code}\"\n");
    let mut cmd = curl();
    cmd.arg("--location");
    let out = run_curl(cmd, &cfg);
    let body = std::fs::read(&body_out).unwrap_or_default();
    let _ = std::fs::remove_file(&body_out);
    let out = out?;
    if !out.status.success() {
        return Err(Error(format!("POST {url}: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    let status: u16 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0);
    if !(200..300).contains(&status) {
        return Err(Error(format!("{url} answered {status}: {}", String::from_utf8_lossy(&body).chars().take(500).collect::<String>())));
    }
    Ok(serde_json::from_slice(&body)?)
}

/// GET a URL to a file (following redirects), showing curl's progress bar on stderr when `progress`.
/// Written to `<dest>.part` first, so an interrupted download never looks finished.
pub fn download(url: &str, dest: &Path, headers: &[(String, String)], progress: bool) -> Result<()> {
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d)?;
    }
    let part = dest.with_extension("part");
    let mut cfg = format!("url = {}\nfail\nlocation\noutput = {}\n", quote(url), quote(&part.display().to_string()));
    for (k, v) in headers {
        cfg.push_str(&format!("header = {}\n", quote(&format!("{k}: {v}"))));
    }
    let mut cmd = Command::new("curl");
    cmd.args(["--config", "-"]);
    cmd.arg(if progress { "--progress-bar" } else { "--silent" });
    cmd.arg("--show-error");
    let mut child = cmd.stdin(Stdio::piped()).stderr(if progress { Stdio::inherit() } else { Stdio::piped() }).stdout(Stdio::null())
        .spawn()
        .map_err(|e| Error(format!("curl is required (could not run it: {e}); install curl")))?;
    child.stdin.take().expect("piped").write_all(cfg.as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&part);
        return Err(Error(format!("Downloading {url} failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    std::fs::rename(&part, dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_redirect_hop_counts() {
        let d = "HTTP/1.1 302 Found\r\nLocation: /b\r\n\r\nHTTP/1.1 429 Too Many\r\nRetry-After: 7\r\nX-A: b: c\r\n\r\n";
        let h = parse_headers(d);
        assert_eq!(h, vec![("retry-after".to_string(), "7".to_string()), ("x-a".to_string(), "b: c".to_string())]);
    }

    #[test]
    fn config_values_are_escaped() {
        assert_eq!(quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    }
}
