//! A minimal HTTP/1.1 server for the Studio: routing with `:param` segments, JSON helpers, Range-aware files,
//! pre-gzipped embedded assets, and streamed responses (SSE, MJPEG). One thread per connection; it binds
//! 127.0.0.1 only. No async runtime and no TLS: that is most of why it is a few hundred lines.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::Value;

const MAX_HEADER: usize = 64 * 1024;
const MAX_BODY: usize = 2_000_000;

/// An error that becomes `{"error": message, "details": [...]}` with the status.
#[derive(Debug, Clone)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
    pub details: Vec<String>,
}

impl HttpError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        HttpError { status, message: message.into(), details: vec![] }
    }
    pub fn with_details(status: u16, message: impl Into<String>, details: Vec<String>) -> Self {
        HttpError { status, message: message.into(), details }
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, message)
    }
}

impl From<d2d_types::Error> for HttpError {
    fn from(e: d2d_types::Error) -> Self {
        HttpError::new(500, e.0)
    }
}

pub type HttpResult<T = Response> = Result<T, HttpError>;

pub struct Request {
    pub method: String,
    /// Percent-decoded path, without the query.
    pub path: String,
    pub query: Vec<(String, String)>,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// `:name` segments of the matched route.
    pub params: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn param(&self, name: &str) -> &str {
        self.params.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
    }
    pub fn query(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    /// The JSON body; an empty body is `{}`.
    pub fn json(&self) -> HttpResult<Value> {
        if self.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Object(Default::default()));
        }
        serde_json::from_slice(&self.body).map_err(|_| HttpError::bad_request("Request body is not valid JSON"))
    }
    /// The JSON body, which must be an object.
    pub fn json_object(&self) -> HttpResult<serde_json::Map<String, Value>> {
        match self.json()? {
            Value::Object(o) => Ok(o),
            _ => Err(HttpError::bad_request("Expected a JSON object")),
        }
    }
}

/// What a streaming handler writes to. `closing()` turns true when the server is shutting down.
pub struct Conn<'a> {
    w: &'a mut TcpStream,
    closing: &'a AtomicBool,
}

impl Conn<'_> {
    pub fn write_all(&mut self, b: &[u8]) -> io::Result<()> {
        self.w.write_all(b)?;
        self.w.flush()
    }
    pub fn closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }
    /// True once the client has gone away (an idle SSE or MJPEG stream would otherwise only notice at its next
    /// write). A nonblocking peek: a clean close reads 0 bytes; pending data or no data means still connected.
    pub fn peer_closed(&mut self) -> bool {
        if self.w.set_nonblocking(true).is_err() {
            return true;
        }
        let mut b = [0u8; 1];
        let closed = match self.w.peek(&mut b) {
            Ok(0) => true,
            Ok(_) => false,
            Err(e) => !matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted),
        };
        let _ = self.w.set_nonblocking(false);
        closed
    }
}

type StreamFn = Box<dyn FnOnce(&mut Conn) -> io::Result<()> + Send>;

pub enum Body {
    Bytes(Vec<u8>),
    /// A file served with Range support.
    File(PathBuf),
    /// Written by the closure after the headers; ends the connection.
    Stream(StreamFn),
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

impl Response {
    pub fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Response { status, headers: vec![("content-type".into(), content_type.into())], body: Body::Bytes(body) }
    }
    pub fn json(status: u16, v: &impl serde::Serialize) -> Self {
        let body = serde_json::to_vec(v).unwrap_or_else(|_| b"null".to_vec());
        let mut r = Self::bytes(status, "application/json; charset=utf-8", body);
        r.headers.push(("cache-control".into(), "no-store".into()));
        r
    }
    pub fn ok(v: &impl serde::Serialize) -> Self {
        Self::json(200, v)
    }
    pub fn html(body: &str) -> Self {
        Self::bytes(200, "text/html; charset=utf-8", body.as_bytes().to_vec())
    }
    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.to_lowercase(), v.to_string()));
        self
    }
    /// Bytes already gzip-compressed at build time: served as is, no decompressor needed in the binary.
    pub fn gzipped(content_type: &str, gz: &'static [u8], revalidate: bool) -> Self {
        let mut r = Self::bytes(200, content_type, gz.to_vec()).header("content-encoding", "gzip");
        if revalidate {
            r = r.header("cache-control", "no-cache");
        }
        r
    }
    pub fn file(path: PathBuf) -> Self {
        Response { status: 200, headers: vec![], body: Body::File(path) }
    }
    /// A response whose body the closure writes (Server-Sent Events, multipart streams).
    pub fn stream(content_type: &str, f: impl FnOnce(&mut Conn) -> io::Result<()> + Send + 'static) -> Self {
        Response {
            status: 200,
            headers: vec![
                ("content-type".into(), content_type.into()),
                ("cache-control".into(), "no-store".into()),
                ("connection".into(), "keep-alive".into()),
            ],
            body: Body::Stream(Box::new(f)),
        }
    }
}

/// `{"error": …, "details": […]}`.
pub fn error_response(e: &HttpError) -> Response {
    let mut v = serde_json::json!({ "error": e.message });
    if !e.details.is_empty() {
        v["details"] = serde_json::json!(e.details);
    }
    Response::json(e.status, &v)
}

pub type Handler = Box<dyn Fn(&Request) -> HttpResult + Send + Sync>;

struct Route {
    method: &'static str,
    segs: Vec<Seg>,
    handler: Handler,
}

enum Seg {
    Lit(String),
    Param(String),
}

/// Routes matched in order; `:name` matches one non-empty segment.
#[derive(Default)]
pub struct Router {
    routes: Vec<Route>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn route(
        &mut self,
        method: &'static str,
        pattern: &str,
        handler: impl Fn(&Request) -> HttpResult + Send + Sync + 'static,
    ) -> &mut Self {
        let segs = pattern
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| match s.strip_prefix(':') {
                Some(p) => Seg::Param(p.to_string()),
                None => Seg::Lit(s.to_string()),
            })
            .collect();
        self.routes.push(Route { method, segs, handler: Box::new(handler) });
        self
    }
    pub fn get(&mut self, p: &str, h: impl Fn(&Request) -> HttpResult + Send + Sync + 'static) -> &mut Self {
        self.route("GET", p, h)
    }
    pub fn post(&mut self, p: &str, h: impl Fn(&Request) -> HttpResult + Send + Sync + 'static) -> &mut Self {
        self.route("POST", p, h)
    }
    pub fn put(&mut self, p: &str, h: impl Fn(&Request) -> HttpResult + Send + Sync + 'static) -> &mut Self {
        self.route("PUT", p, h)
    }
    pub fn patch(&mut self, p: &str, h: impl Fn(&Request) -> HttpResult + Send + Sync + 'static) -> &mut Self {
        self.route("PATCH", p, h)
    }
    pub fn delete(&mut self, p: &str, h: impl Fn(&Request) -> HttpResult + Send + Sync + 'static) -> &mut Self {
        self.route("DELETE", p, h)
    }

    /// Runs the matching route. `None` when no route matches the path; 405 when the path matches another method.
    pub fn dispatch(&self, req: &mut Request) -> Option<HttpResult> {
        let parts: Vec<&str> = req.path.split('/').filter(|s| !s.is_empty()).collect();
        let mut path_matched = false;
        for r in &self.routes {
            if r.segs.len() != parts.len() {
                continue;
            }
            let mut params = Vec::new();
            let ok = r.segs.iter().zip(&parts).all(|(s, p)| match s {
                Seg::Lit(l) => l == p,
                Seg::Param(n) => {
                    params.push((n.clone(), p.to_string()));
                    true
                }
            });
            if !ok {
                continue;
            }
            path_matched = true;
            if r.method != req.method {
                continue;
            }
            req.params = params;
            return Some((r.handler)(req));
        }
        path_matched.then(|| Err(HttpError::new(405, format!("{} is not allowed here", req.method))))
    }
}

pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Like `percent_decode` but `+` stays a plus (paths, not query strings).
fn decode_path(s: &str) -> Option<String> {
    percent_decode(&s.replace('+', "%2B"))
}

pub fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("md") => "text/markdown; charset=utf-8",
        Some("srt") => "application/x-subrip; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("wav") => "audio/wav",
        Some("mp3") => "audio/mpeg",
        Some("aiff") => "audio/aiff",
        Some("m4a") => "audio/mp4",
        Some("ogg") => "audio/ogg",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Serves `root/rel` (URL-decoded). Anything that resolves outside `root`, or is not a file, is a 404.
pub fn serve_file(root: &Path, rel: &str) -> HttpResult {
    let decoded = decode_path(rel).ok_or_else(|| HttpError::bad_request("Malformed URL encoding"))?;
    let missing = || HttpError::not_found("Not found");
    if decoded.contains('\0') || decoded.split(['/', '\\']).any(|p| p == "..") {
        return Err(missing());
    }
    let file = root.join(decoded.trim_start_matches('/'));
    // canonicalize resolves symlinks: a link inside root that points outside is refused too.
    let (root, file) = (root.canonicalize().map_err(|_| missing())?, file.canonicalize().map_err(|_| missing())?);
    if !file.starts_with(&root) || !file.is_file() {
        return Err(missing());
    }
    Ok(Response::file(file))
}

fn parse_range(header: &str, size: u64) -> Option<Option<(u64, u64)>> {
    // None = no usable header (serve all); Some(None) = unsatisfiable; Some(Some(range)) = serve it.
    let spec = header.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() && b.is_empty() || spec.contains(',') {
        return None;
    }
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (size.saturating_sub(n), size.saturating_sub(1))
    } else {
        let s: u64 = a.parse().ok()?;
        let e = if b.is_empty() { size.saturating_sub(1) } else { b.parse::<u64>().ok()?.min(size.saturating_sub(1)) };
        (s, e)
    };
    Some(if start > end || start >= size { None } else { Some((start, end)) })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn write_head(w: &mut TcpStream, status: u16, headers: &[(String, String)]) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    w.write_all(head.as_bytes())
}

/// Writes the response. Returns whether the connection may be reused.
fn write_response(w: &mut TcpStream, req: &Request, mut res: Response, closing: &AtomicBool) -> io::Result<bool> {
    let head_only = req.method == "HEAD";
    match res.body {
        Body::Bytes(b) => {
            res.headers.push(("content-length".into(), b.len().to_string()));
            write_head(w, res.status, &res.headers)?;
            if !head_only {
                w.write_all(&b)?;
            }
            Ok(true)
        }
        Body::File(path) => {
            let mut f = std::fs::File::open(&path)?;
            let size = f.metadata()?.len();
            res.headers.push(("content-type".into(), content_type(&path).into()));
            res.headers.push(("accept-ranges".into(), "bytes".into()));
            let mut status = 200;
            let (mut start, mut len) = (0, size);
            match req.header("range").and_then(|h| parse_range(h, size)) {
                Some(Some((s, e))) => {
                    status = 206;
                    (start, len) = (s, e - s + 1);
                    res.headers.push(("content-range".into(), format!("bytes {s}-{e}/{size}")));
                }
                Some(None) => {
                    let h = vec![("content-range".into(), format!("bytes */{size}")), ("content-length".into(), "0".into())];
                    write_head(w, 416, &h)?;
                    return Ok(true);
                }
                None => {}
            }
            res.headers.push(("content-length".into(), len.to_string()));
            write_head(w, status, &res.headers)?;
            if !head_only {
                io::Seek::seek(&mut f, io::SeekFrom::Start(start))?;
                io::copy(&mut f.take(len), w)?;
            }
            Ok(true)
        }
        Body::Stream(f) => {
            write_head(w, res.status, &res.headers)?;
            if !head_only {
                let mut conn = Conn { w, closing };
                // A client that went away is the normal end of a stream.
                let _ = f(&mut conn);
            }
            Ok(false)
        }
    }
}

fn read_request(r: &mut BufReader<TcpStream>) -> Result<Option<Request>, HttpError> {
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line).map_err(|_| HttpError::bad_request("Bad request"))? == 0 {
            return Ok(None);
        }
        if !line.trim().is_empty() {
            break;
        }
    }
    let mut parts = line.split_whitespace();
    let (method, target) = match (parts.next(), parts.next()) {
        (Some(m), Some(t)) => (m.to_string(), t.to_string()),
        _ => return Err(HttpError::bad_request("Malformed request line")),
    };
    let mut headers = Vec::new();
    let mut total = line.len();
    loop {
        line.clear();
        if r.read_line(&mut line).map_err(|_| HttpError::bad_request("Bad request"))? == 0 {
            return Ok(None);
        }
        total += line.len();
        if total > MAX_HEADER {
            return Err(HttpError::new(413, "Request headers too large"));
        }
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_lowercase(), v.trim().to_string()));
        }
    }
    let (raw_path, raw_query) = target.split_once('?').unwrap_or((&target, ""));
    let path = decode_path(raw_path).ok_or_else(|| HttpError::bad_request("Malformed URL encoding"))?;
    let query = raw_query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(k).unwrap_or_default(), percent_decode(v).unwrap_or_default())
        })
        .collect();
    let len: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    if len > MAX_BODY {
        return Err(HttpError::new(413, "Request body too large"));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).map_err(|_| HttpError::bad_request("Truncated request body"))?;
    Ok(Some(Request { method, path, query, headers, body, params: vec![] }))
}

fn serve_connection(stream: TcpStream, handler: &(dyn Fn(&mut Request) -> Response + Send + Sync), closing: &AtomicBool) {
    let _ = stream.set_nodelay(true);
    let Ok(read_half) = stream.try_clone() else { return };
    let mut reader = BufReader::new(read_half);
    let mut w = stream;
    while !closing.load(Ordering::SeqCst) {
        let mut req = match read_request(&mut reader) {
            Ok(Some(r)) => r,
            Ok(None) => break,
            Err(e) => {
                let res = error_response(&e);
                let probe = Request { method: "GET".into(), path: String::new(), query: vec![], headers: vec![], body: vec![], params: vec![] };
                let _ = write_response(&mut w, &probe, res, closing);
                break;
            }
        };
        let keep = req.header("connection").is_none_or(|c| !c.eq_ignore_ascii_case("close"));
        let res = handler(&mut req);
        match write_response(&mut w, &req, res, closing) {
            Ok(true) if keep => {}
            _ => break,
        }
    }
    let _ = w.shutdown(Shutdown::Both);
}

/// A running server. Dropping it does not stop it; call [`Server::close`].
pub struct Server {
    pub port: u16,
    closing: Arc<AtomicBool>,
    accept: Option<thread::JoinHandle<()>>,
}

impl Server {
    /// Binds `127.0.0.1:port` (0 = any free port) and serves `handler` on a thread per connection.
    /// `handler` turns a request into a response; use [`Router::dispatch`] inside it.
    pub fn start(port: u16, handler: impl Fn(&mut Request) -> Response + Send + Sync + 'static) -> io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let closing = Arc::new(AtomicBool::new(false));
        let handler: Arc<dyn Fn(&mut Request) -> Response + Send + Sync> = Arc::new(handler);
        let flag = closing.clone();
        let accept = thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let _ = s.set_nonblocking(false);
                        let (h, f) = (handler.clone(), flag.clone());
                        thread::spawn(move || serve_connection(s, &*h, &f));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(15)),
                    Err(_) => thread::sleep(Duration::from_millis(100)),
                }
            }
        });
        Ok(Server { port, closing, accept: Some(accept) })
    }

    pub fn closing(&self) -> Arc<AtomicBool> {
        self.closing.clone()
    }

    /// Stops accepting; streams see `Conn::closing()`. In-flight connections end on their own.
    pub fn close(mut self) {
        self.closing.store(true, Ordering::SeqCst);
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
    }
}

/// Wraps a [`Router`] as the handler `Server::start` wants: routes, HttpError → JSON error, `fallback` for the rest.
pub fn handler(
    router: Router,
    fallback: impl Fn(&Request) -> HttpResult + Send + Sync + 'static,
) -> impl Fn(&mut Request) -> Response + Send + Sync + 'static {
    move |req| {
        let out = router.dispatch(req).unwrap_or_else(|| fallback(req));
        out.unwrap_or_else(|e| error_response(&e))
    }
}

/// A JSON object field helper set, with the same error wording as the TypeScript `str`/`optStr`/`num`/`int`/`bool`.
pub mod body {
    use super::{HttpError, HttpResult};
    use serde_json::{Map, Value};

    pub fn str<'a>(b: &'a Map<String, Value>, key: &str) -> HttpResult<&'a str> {
        match b.get(key) {
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(s),
            _ => Err(HttpError::bad_request(format!("\"{key}\" must be a non-empty string"))),
        }
    }
    pub fn opt_str<'a>(b: &'a Map<String, Value>, key: &str) -> HttpResult<Option<&'a str>> {
        match b.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            _ => Err(HttpError::bad_request(format!("\"{key}\" must be a string"))),
        }
    }
    pub fn num(b: &Map<String, Value>, key: &str) -> HttpResult<f64> {
        b.get(key).and_then(Value::as_f64).ok_or_else(|| HttpError::bad_request(format!("\"{key}\" must be a number")))
    }
    pub fn int(b: &Map<String, Value>, key: &str) -> HttpResult<i64> {
        let n = num(b, key)?;
        if n.fract() != 0.0 {
            return Err(HttpError::bad_request(format!("\"{key}\" must be an integer")));
        }
        Ok(n as i64)
    }
    pub fn boolean(b: &Map<String, Value>, key: &str) -> HttpResult<bool> {
        b.get(key).and_then(Value::as_bool).ok_or_else(|| HttpError::bad_request(format!("\"{key}\" must be true or false")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(port: u16, req: &str) -> (u16, String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let text = String::from_utf8_lossy(&all).into_owned();
        let (head, _) = text.split_once("\r\n\r\n").unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        let body = all[head.len() + 4..].to_vec();
        (status, head.to_string(), body)
    }

    fn server(root: PathBuf) -> Server {
        let mut r = Router::new();
        r.get("/api/hello/:name", |q| Ok(Response::ok(&serde_json::json!({"hi": q.param("name")}))));
        r.post("/api/echo", |q| Ok(Response::ok(&q.json()?)));
        r.get("/api/stream", |_| {
            Ok(Response::stream("text/event-stream", |c| {
                c.write_all(b"data: 1\n\n")?;
                c.write_all(b"data: 2\n\n")
            }))
        });
        Server::start(0, handler(r, move |q| serve_file(&root, &q.path))).unwrap()
    }

    #[test]
    fn routes_params_json_and_errors() {
        let dir = std::env::temp_dir().join(format!("d2d-http-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a b.txt"), "0123456789").unwrap();
        let s = server(dir.clone());
        let (st, _, body) = get(s.port, "GET /api/hello/w%C3%B6rld HTTP/1.1\r\nconnection: close\r\n\r\n");
        assert_eq!((st, String::from_utf8(body).unwrap()), (200, r#"{"hi":"wörld"}"#.into()));
        let (st, _, body) = get(s.port, "POST /api/echo HTTP/1.1\r\ncontent-length: 7\r\nconnection: close\r\n\r\n{\"a\":1}");
        assert_eq!((st, body), (200, b"{\"a\":1}".to_vec()));
        let (st, _, body) = get(s.port, "POST /api/echo HTTP/1.1\r\ncontent-length: 3\r\nconnection: close\r\n\r\nnot");
        assert_eq!(st, 400);
        assert!(String::from_utf8(body).unwrap().contains("not valid JSON"));
        assert_eq!(get(s.port, "DELETE /api/echo HTTP/1.1\r\nconnection: close\r\n\r\n").0, 405);
        s.close();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn files_support_ranges_and_refuse_escapes() {
        let dir = std::env::temp_dir().join(format!("d2d-http-f-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a b.txt"), "0123456789").unwrap();
        let s = server(dir.clone());
        let (st, h, body) = get(s.port, "GET /a%20b.txt HTTP/1.1\r\nrange: bytes=2-4\r\nconnection: close\r\n\r\n");
        assert_eq!((st, body), (206, b"234".to_vec()));
        assert!(h.contains("content-range: bytes 2-4/10"));
        let (_, _, body) = get(s.port, "GET /a%20b.txt HTTP/1.1\r\nrange: bytes=-3\r\nconnection: close\r\n\r\n");
        assert_eq!(body, b"789");
        assert_eq!(get(s.port, "GET /a%20b.txt HTTP/1.1\r\nrange: bytes=50-\r\nconnection: close\r\n\r\n").0, 416);
        assert_eq!(get(s.port, "GET /..%2Fsecret HTTP/1.1\r\nconnection: close\r\n\r\n").0, 404);
        assert_eq!(get(s.port, "GET /missing HTTP/1.1\r\nconnection: close\r\n\r\n").0, 404);
        s.close();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn streams_end_the_connection() {
        let s = server(std::env::temp_dir());
        let (st, h, body) = get(s.port, "GET /api/stream HTTP/1.1\r\n\r\n");
        assert_eq!((st, body), (200, b"data: 1\n\ndata: 2\n\n".to_vec()));
        assert!(h.contains("text/event-stream"));
        s.close();
    }

    #[test]
    fn a_stream_notices_the_client_leaving() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut r = Router::new();
        r.get("/s", move |_| {
            let tx = tx.clone();
            Ok(Response::stream("text/event-stream", move |c| {
                c.write_all(b": hi\n\n")?;
                for _ in 0..200 {
                    if c.peer_closed() {
                        let _ = tx.send(true);
                        return Ok(());
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                let _ = tx.send(false);
                Ok(())
            }))
        });
        let s = Server::start(0, handler(r, |_| Err(HttpError::not_found("x")))).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.write_all(b"GET /s HTTP/1.1\r\n\r\n").unwrap();
        let mut buf = [0u8; 8];
        let _ = c.read(&mut buf).unwrap();
        drop(c);
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap());
        s.close();
    }

    #[test]
    fn keep_alive_serves_two_requests_on_one_connection() {
        let s = server(std::env::temp_dir());
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut r = BufReader::new(c.try_clone().unwrap());
        for name in ["a", "b"] {
            write!(c, "GET /api/hello/{name} HTTP/1.1\r\n\r\n").unwrap();
            let mut line = String::new();
            let mut len = 0;
            loop {
                line.clear();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_lowercase().strip_prefix("content-length: ") {
                    len = v.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            assert_eq!(String::from_utf8(body).unwrap(), format!("{{\"hi\":\"{name}\"}}"));
        }
        s.close();
    }
}
