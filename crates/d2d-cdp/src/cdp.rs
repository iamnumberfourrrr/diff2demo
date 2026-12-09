//! A blocking Chrome DevTools Protocol client over a hand-rolled WebSocket (plain `ws://`, localhost).
//!
//! One reader thread owns the socket's read half: it hands each response to the call that is waiting for it
//! (matched by id) and each event to the subscribers. Callers never touch the socket except to write, which is
//! serialised by a mutex. Pages and out-of-process iframes are *flat* sessions: every message carries a
//! `sessionId` and travels on the one browser connection (`Target.attachToTarget {flatten: true}`).
//!
//! A WebSocket client is ~100 lines for text frames over loopback; writing it ourselves instead of linking
//! `tungstenite` keeps `http`, `httparse`, `sha1`, `rand`, `bytes`, `utf-8`, `data-encoding` out of the binary.
//! We do not check `Sec-WebSocket-Accept` (that needs SHA-1): the peer is a local browser we just spawned or the
//! author pointed us at, not an untrusted network.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use d2d_types::util::base64_encode;
use d2d_types::error::Ctx;
use d2d_types::{Error, Result, err};
use serde_json::{Value, json};

/// How long a command may take before the call gives up. Navigation waits are separate (they use events).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// Mutex lock that survives a panicked holder: panic = abort in release, and in tests a poisoned lock would hide
/// the real failure behind a second one.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A protocol event. `session_id` is `None` for browser-level events.
#[derive(Clone, Debug)]
pub struct Event {
    pub method: String,
    pub params: Value,
    pub session_id: Option<String>,
}

/// Which events a subscription sees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every session and the browser itself.
    Any,
    /// Browser-level events only (no `sessionId`).
    Browser,
    /// One flat session.
    Session(String),
}

/// Handle to remove a handler with [`Conn::off`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubId(u64);

/// Runs on the reader thread: it must be quick and must not wait for a response (use [`Conn::fire`]). The
/// connection is passed in so a handler never has to capture one (which would be a reference cycle).
/// Returning `false` unsubscribes.
type Handler = Arc<dyn Fn(&Conn, &Event) -> bool + Send + Sync>;

struct Sub {
    id: u64,
    scope: Scope,
    /// `None` matches every method.
    method: Option<String>,
    handler: Handler,
}

struct Inner {
    writer: Mutex<TcpStream>,
    /// For shutdown from any thread: closing it unblocks the reader.
    shutdown: TcpStream,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Result<Value>>>>,
    subs: Mutex<Vec<Sub>>,
    next_sub: AtomicU64,
    closed: AtomicBool,
    mask_state: AtomicU64,
    /// The URL we connected to, for messages.
    url: String,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = self.shutdown.shutdown(std::net::Shutdown::Both);
    }
}

/// A connection to a browser. Cheap to clone; the socket closes when the last clone drops or on [`Conn::close`].
#[derive(Clone)]
pub struct Conn(Arc<Inner>);

/// A target session: `session_id` `None` is the browser itself. Cheap to clone.
#[derive(Clone)]
pub struct Session {
    pub conn: Conn,
    pub id: Option<String>,
}

/// Pseudo-event delivered (browser scope, then to every session scope handler) when the socket closes.
pub const CLOSED_EVENT: &str = "Connection.closed";

impl Conn {
    /// Opens the WebSocket at `ws://host:port/path` and starts the reader thread.
    pub fn connect_ws(url: &str, handshake_timeout: Duration) -> Result<Conn> {
        let rest = url.strip_prefix("ws://").ok_or_else(|| err!("{url}: not a ws:// URL"))?;
        let (hostport, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let mut stream = dial(hostport, Duration::from_secs(5)).ctx(format!("connecting to {url}"))?;
        let _ = stream.set_nodelay(true);
        let seed = entropy();
        let key = base64_encode(&[seed.to_le_bytes(), seed.rotate_left(17).to_le_bytes()].concat());
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {hostport}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.set_read_timeout(Some(handshake_timeout))?;
        stream.write_all(req.as_bytes()).ctx("sending the WebSocket handshake")?;
        let mut rd = BufReader::new(stream.try_clone()?);
        let mut status = String::new();
        rd.read_line(&mut status)
            .map_err(|e| err!("{url}: no WebSocket handshake answer ({e}); is the browser waiting for you to allow the connection?"))?;
        if !status.contains(" 101 ") {
            return Err(err!("{url}: WebSocket handshake refused ({})", status.trim()));
        }
        loop {
            let mut line = String::new();
            if rd.read_line(&mut line)? == 0 {
                return Err(err!("{url}: connection closed during the handshake"));
            }
            if line.trim().is_empty() {
                break;
            }
        }
        stream.set_read_timeout(None)?;
        let inner = Arc::new(Inner {
            writer: Mutex::new(stream.try_clone()?),
            shutdown: stream,
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            subs: Mutex::new(Vec::new()),
            next_sub: AtomicU64::new(1),
            closed: AtomicBool::new(false),
            mask_state: AtomicU64::new(seed | 1),
            url: url.to_string(),
        });
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("cdp-reader".into())
            .spawn(move || read_loop(weak, rd))
            .map_err(|e| err!("starting the CDP reader: {e}"))?;
        Ok(Conn(inner))
    }

    /// The browser-level session.
    pub fn browser(&self) -> Session {
        Session { conn: self.clone(), id: None }
    }

    /// A flat session on target `target_id`.
    pub fn attach(&self, target_id: &str) -> Result<Session> {
        let r = self.call(None, "Target.attachToTarget", json!({"targetId": target_id, "flatten": true}))?;
        let id = r.get("sessionId").and_then(Value::as_str).ok_or("Target.attachToTarget returned no sessionId")?;
        Ok(Session { conn: self.clone(), id: Some(id.to_string()) })
    }

    pub fn is_closed(&self) -> bool {
        self.0.closed.load(Ordering::SeqCst)
    }

    /// Closes the socket; pending calls fail with "Connection closed". Does not close the browser.
    pub fn close(&self) {
        self.0.closed.store(true, Ordering::SeqCst);
        let _ = self.0.shutdown.shutdown(std::net::Shutdown::Both);
    }

    /// Sends a command and waits for its result (default timeout [`CALL_TIMEOUT`]).
    pub fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        self.call_timeout(session, method, params, CALL_TIMEOUT)
    }

    pub fn call_timeout(&self, session: Option<&str>, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let (id, rx) = self.send(session, method, params, true)?;
        let Some(rx) = rx else { return Ok(Value::Null) };
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock(&self.0.pending).remove(&id);
                Err(err!("{method}: no answer from the browser within {}s", timeout.as_secs()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(err!("{method}: Connection closed")),
        }
    }

    /// Sends a command and does not wait: the only call safe inside an event handler. Failure is dropped.
    pub fn fire(&self, session: Option<&str>, method: &str, params: Value) {
        let _ = self.send(session, method, params, false);
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value, want: bool) -> Result<(u64, Option<Receiver<Result<Value>>>)> {
        if self.is_closed() {
            return Err(err!("{method}: Connection closed"));
        }
        let id = self.0.next_id.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let (Some(s), Some(o)) = (session, msg.as_object_mut()) {
            o.insert("sessionId".into(), Value::String(s.to_string()));
        }
        let rx = want.then(|| {
            let (tx, rx) = mpsc::channel();
            lock(&self.0.pending).insert(id, tx);
            rx
        });
        let text = serde_json::to_string(&msg)?;
        if let Err(e) = self.write_frame(0x1, text.as_bytes()) {
            lock(&self.0.pending).remove(&id);
            return Err(err!("{method}: {e}"));
        }
        Ok((id, rx))
    }

    fn write_frame(&self, opcode: u8, payload: &[u8]) -> std::io::Result<()> {
        // Client frames are masked (RFC 6455). The key only has to be unpredictable to proxies.
        let mut x = self.0.mask_state.load(Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0.mask_state.store(x, Ordering::Relaxed);
        let mask = (x as u32).to_le_bytes();
        let mut buf = Vec::with_capacity(payload.len() + 14);
        buf.push(0x80 | opcode);
        match payload.len() {
            n if n < 126 => buf.push(0x80 | n as u8),
            n if n <= 0xFFFF => {
                buf.push(0x80 | 126);
                buf.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                buf.push(0x80 | 127);
                buf.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        buf.extend_from_slice(&mask);
        buf.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
        lock(&self.0.writer).write_all(&buf)
    }

    /// Subscribes `f` to `method` events of `scope` (`None` = all methods). See [`Handler`] for the rules.
    pub fn on(&self, scope: Scope, method: Option<&str>, f: impl Fn(&Conn, &Event) + Send + Sync + 'static) -> SubId {
        self.on_until(scope, method, move |c, e| {
            f(c, e);
            true
        })
    }

    /// Like [`Conn::on`]; the handler returns `false` to unsubscribe itself.
    pub fn on_until(&self, scope: Scope, method: Option<&str>, f: impl Fn(&Conn, &Event) -> bool + Send + Sync + 'static) -> SubId {
        let id = self.0.next_sub.fetch_add(1, Ordering::SeqCst);
        lock(&self.0.subs).push(Sub { id, scope, method: method.map(str::to_string), handler: Arc::new(f) });
        SubId(id)
    }

    /// A channel of matching events; dropping the receiver unsubscribes.
    pub fn events(&self, scope: Scope, method: Option<&str>) -> Receiver<Event> {
        let (tx, rx) = mpsc::channel();
        self.on_until(scope, method, move |_, e| tx.send(e.clone()).is_ok());
        rx
    }

    pub fn off(&self, id: SubId) {
        lock(&self.0.subs).retain(|s| s.id != id.0);
    }

    fn dispatch(&self, ev: &Event) {
        let handlers: Vec<(u64, Handler)> = lock(&self.0.subs)
            .iter()
            .filter(|s| {
                s.method.as_deref().is_none_or(|m| m == ev.method)
                    && match (&s.scope, &ev.session_id) {
                        (Scope::Any, _) => true,
                        (Scope::Browser, None) => true,
                        (Scope::Session(a), Some(b)) => a == b,
                        _ => false,
                    }
            })
            .map(|s| (s.id, s.handler.clone()))
            .collect();
        for (id, h) in handlers {
            if !h(self, ev) {
                self.off(SubId(id));
            }
        }
    }

    fn fail_all(&self, why: &str) {
        let pending: Vec<_> = lock(&self.0.pending).drain().collect();
        for (_, tx) in pending {
            let _ = tx.send(Err(Error::new(why)));
        }
    }
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Conn({})", self.0.url)
    }
}

impl Session {
    pub fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.conn.call(self.id.as_deref(), method, params)
    }
    pub fn call_timeout(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        self.conn.call_timeout(self.id.as_deref(), method, params, timeout)
    }
    pub fn fire(&self, method: &str, params: Value) {
        self.conn.fire(self.id.as_deref(), method, params)
    }
    /// Handler for one method of this session only.
    pub fn on(&self, method: &str, f: impl Fn(&Conn, &Event) + Send + Sync + 'static) -> SubId {
        self.conn.on(self.scope(), Some(method), f)
    }
    pub fn events(&self, method: &str) -> Receiver<Event> {
        self.conn.events(self.scope(), Some(method))
    }
    pub fn scope(&self) -> Scope {
        self.id.clone().map_or(Scope::Browser, Scope::Session)
    }
}

fn dial(hostport: &str, timeout: Duration) -> Result<TcpStream> {
    let addrs = hostport.to_socket_addrs().map_err(|e| err!("{hostport}: {e}"))?;
    let mut last = err!("{hostport}: no address");
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => return Ok(s),
            Err(e) => last = err!("{hostport}: {e}"),
        }
    }
    Err(last)
}
/// Keeps the path of a browser's `ws://` URL but dials `hostport`: browsers behind a port forward report their
/// own host, which we cannot reach.
pub fn rewrite_authority(ws_url: &str, hostport: &str) -> String {
    match ws_url.strip_prefix("ws://") {
        Some(rest) => format!("ws://{hostport}{}", rest.find('/').map_or("", |i| &rest[i..])),
        None => ws_url.to_string(),
    }
}

/// `GET path` over plain HTTP/1.1 and parse the JSON body. Chrome's DevTools server answers with a Content-Length
/// (never chunked) and may keep the connection open, so the body is read to that length. Newer Chromes send an
/// empty reply to an HTTP/1.0 request.
pub fn http_get_json(hostport: &str, path: &str) -> Result<Value> {
    let mut s = dial(hostport, Duration::from_secs(3))?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {hostport}\r\nConnection: close\r\n\r\n").as_bytes())?;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, length) = loop {
        if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..i]).to_ascii_lowercase();
            let length = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok());
            break (i + 4, length);
        }
        match s.read(&mut chunk).map_err(|e| err!("{hostport}{path}: {e}"))? {
            0 => return Err(err!("{hostport}{path}: malformed HTTP answer")),
            n => raw.extend_from_slice(&chunk[..n]),
        }
    };
    // Without a length the body ends when the server closes.
    while length.is_none_or(|n| raw.len() < head_end + n) {
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(e) if length.is_some() => return Err(err!("{hostport}{path}: {e}")),
            Err(_) => break,
        }
    }
    let head = String::from_utf8_lossy(&raw[..head_end]);
    if !head.starts_with("HTTP/1.") || !head.lines().next().is_some_and(|l| l.contains(" 200")) {
        return Err(err!("{hostport}{path}: {}", head.lines().next().unwrap_or("no status")));
    }
    let end = length.map_or(raw.len(), |n| (head_end + n).min(raw.len()));
    serde_json::from_slice(&raw[head_end..end]).map_err(|e| err!("{hostport}{path}: not JSON ({e})"))
}

const MAX_MESSAGE: u64 = 512 << 20;

fn read_loop(weak: Weak<Inner>, mut rd: BufReader<TcpStream>) {
    let mut message: Vec<u8> = Vec::new();
    loop {
        let (fin, opcode, payload) = match read_frame(&mut rd) {
            Ok(f) => f,
            Err(_) => break,
        };
        let Some(inner) = weak.upgrade() else { return };
        let conn = Conn(inner);
        match opcode {
            0x0 | 0x1 | 0x2 => {
                message.extend_from_slice(&payload);
                if fin {
                    let bytes = std::mem::take(&mut message);
                    handle_message(&conn, &bytes);
                }
            }
            0x8 => break,
            0x9 => {
                let _ = conn.write_frame(0xA, &payload);
            }
            _ => {}
        }
    }
    let Some(inner) = weak.upgrade() else { return };
    let conn = Conn(inner);
    conn.0.closed.store(true, Ordering::SeqCst);
    conn.fail_all("Connection closed");
    conn.dispatch(&Event { method: CLOSED_EVENT.into(), params: Value::Null, session_id: None });
    // Session-scoped handlers learn of the close too.
    let sessions: Vec<String> = lock(&conn.0.subs).iter().filter_map(|s| if let Scope::Session(id) = &s.scope { Some(id.clone()) } else { None }).collect();
    for id in sessions {
        conn.dispatch(&Event { method: CLOSED_EVENT.into(), params: Value::Null, session_id: Some(id) });
    }
}

fn read_frame(rd: &mut impl Read) -> std::io::Result<(bool, u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    rd.read_exact(&mut h)?;
    let (fin, opcode) = (h[0] & 0x80 != 0, h[0] & 0x0F);
    let masked = h[1] & 0x80 != 0;
    let mut len = u64::from(h[1] & 0x7F);
    if len == 126 {
        let mut b = [0u8; 2];
        rd.read_exact(&mut b)?;
        len = u64::from(u16::from_be_bytes(b));
    } else if len == 127 {
        let mut b = [0u8; 8];
        rd.read_exact(&mut b)?;
        len = u64::from_be_bytes(b);
    }
    if len > MAX_MESSAGE {
        return Err(std::io::Error::other("WebSocket frame too large"));
    }
    let mut mask = [0u8; 4];
    if masked {
        rd.read_exact(&mut mask)?;
    }
    let mut payload = vec![0u8; len as usize];
    rd.read_exact(&mut payload)?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i & 3];
        }
    }
    Ok((fin, opcode, payload))
}

fn handle_message(conn: &Conn, bytes: &[u8]) {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return };
    if let Some(id) = v.get("id").and_then(Value::as_u64) {
        let Some(tx) = lock(&conn.0.pending).remove(&id) else { return };
        let r = match v.get("error") {
            Some(e) => {
                let msg = e.get("message").and_then(Value::as_str).unwrap_or("error");
                let data = e.get("data").and_then(Value::as_str).map(|d| format!(" ({d})")).unwrap_or_default();
                Err(err!("{msg}{data}"))
            }
            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
        };
        let _ = tx.send(r);
    } else if let Some(method) = v.get("method").and_then(Value::as_str) {
        let ev = Event {
            method: method.to_string(),
            params: v.get("params").cloned().unwrap_or(Value::Null),
            session_id: v.get("sessionId").and_then(Value::as_str).map(str::to_string),
        };
        conn.dispatch(&ev);
    }
}

/// Polls `f` until it returns `Some` or the timeout passes. For "wait until the browser says X".
pub fn wait_until<T>(timeout: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return Some(v);
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Not cryptographic: it only has to differ per connection so the WebSocket key and mask aren't a constant.
fn entropy() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut z = nanos ^ COUNTER.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
