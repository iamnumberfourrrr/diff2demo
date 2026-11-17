//! Acme Tasks: a demo Target App for exercising the Studio's Live Page. No dependencies: `cargo run -q -p demo-app`.
//! Signed-in pages refuse to be framed (X-Frame-Options, frame-ancestors), so only the Live Page's streaming can show them.

mod pages;

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::process::exit;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use d2d_http::{Body, Request, Response, Server};
use pages::{Profile, Task, js_string};
use serde_json::Value;

const REPORT_MS: u64 = 2500;
const PROFILE_SAVE_MS: u64 = 800;
const DEFAULT_PORT: u16 = 4610;

/// (title, status, done). The last field of a seed is what `{ id, done: false, ...t }` overrides.
const SEED: [(&str, &str, bool); 5] = [
    ("Write the launch post", "doing", false),
    ("Review the pricing page", "todo", false),
    ("Buy milk for the office", "todo", false),
    ("Fix the export button", "done", true),
    ("Plan the team offsite", "todo", false),
];

struct State {
    tasks: Vec<Task>,
    next_id: u32,
    profile: Profile,
    /// session id → email
    sessions: HashMap<String, String>,
}

impl State {
    fn new() -> Self {
        let mut s = State { tasks: Vec::new(), next_id: 1, profile: Vec::new(), sessions: HashMap::new() };
        s.reset();
        s
    }

    /// Restores the seed data. Sessions survive, as in the Node original.
    fn reset(&mut self) {
        let mut next_id = 1;
        self.tasks = SEED
            .iter()
            .map(|(title, status, done)| {
                let id = next_id;
                next_id += 1;
                Task { id, title: title.to_string(), status: status.to_string(), done: *done, seeded: true }
            })
            .collect();
        self.next_id = next_id;
        self.profile = vec![
            ("name".into(), Value::String("Ann Example".into())),
            ("bio".into(), Value::String("Product manager at Acme.".into())),
            ("digest".into(), Value::Bool(true)),
            ("day".into(), Value::String("Monday".into())),
        ];
    }
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::new()));

/// Locks are never held across a sleep. A poisoned lock still holds consistent data here.
fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn main() {
    let port = match std::env::var("PORT") {
        Ok(s) => parse_port(&s).unwrap_or_else(|| {
            eprintln!("Invalid PORT: {s}");
            exit(1)
        }),
        Err(_) => DEFAULT_PORT,
    };
    let _server = Server::start(port, handle).unwrap_or_else(|e| {
        eprintln!("{e}");
        exit(1)
    });
    println!("Acme Tasks on http://127.0.0.1:{port}");
    loop {
        thread::park();
    }
}

/// `Number(process.env.PORT)`: blank is 0, surrounding whitespace is ignored.
fn parse_port(s: &str) -> Option<u16> {
    let t = s.trim();
    if t.is_empty() { Some(0) } else { t.parse().ok() }
}

fn handle(req: &mut Request) -> Response {
    route(req).unwrap_or_else(|msg| json(500, format!(r#"{{"error":{}}}"#, json_str(&msg))))
}

fn json_str(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

/// Every response from the HTML routes: the framing headers first, then `extra` (overriding in place).
fn send(status: u16, html: &str, extra: &[(&str, &str)]) -> Response {
    let mut headers: Vec<(String, String)> = vec![
        ("content-type".into(), "text/html; charset=utf-8".into()),
        ("x-frame-options".into(), "DENY".into()),
        ("content-security-policy".into(), "frame-ancestors 'none'".into()),
    ];
    for (k, v) in extra {
        match headers.iter_mut().find(|(hk, _)| hk == k) {
            Some(h) => h.1 = v.to_string(),
            None => headers.push((k.to_string(), v.to_string())),
        }
    }
    Response { status, headers, body: Body::Bytes(html.as_bytes().to_vec()) }
}

fn json(status: u16, body: String) -> Response {
    Response::bytes(status, "application/json", body.into_bytes())
}

/// The request body as ordered fields: JSON when the content type says so, otherwise a form.
/// An error is the JSON parse failure message.
fn body(req: &Request) -> Result<Vec<(String, Value)>, String> {
    let text = String::from_utf8_lossy(&req.body);
    if req.header("content-type").unwrap_or("").contains("application/json") {
        if text.is_empty() {
            return Ok(Vec::new());
        }
        return match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(m)) => Ok(m.into_iter().collect()),
            Ok(_) => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        };
    }
    // URLSearchParams → Object.fromEntries: the first key keeps its place, the last value wins.
    let mut out: Vec<(String, Value)> = Vec::new();
    for part in text.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        let (k, v) = (form_decode(k), form_decode(v));
        set_field(&mut out, k, Value::String(v));
    }
    Ok(out)
}

fn form_decode(s: &str) -> String {
    d2d_http::percent_decode(s).unwrap_or_else(|| s.replace('+', " "))
}

fn field<'a>(fields: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `obj[key] = value`: an existing key keeps its position.
fn set_field(fields: &mut Vec<(String, Value)>, key: String, value: Value) {
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(f) => f.1 = value,
        None => fields.push((key, value)),
    }
}

/// JavaScript truthiness of an optional JSON value.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_none_or(|f| f != 0.0),
        Some(_) => true,
    }
}

/// `req.headers.cookie` matched by `(?:^|; )name=([^;]+)`.
fn cookie_value(header: Option<&str>, name: &str) -> Option<String> {
    let h = header?;
    let needle = format!("{name}=");
    let starts = std::iter::once(0).chain(h.match_indices("; ").map(|(i, _)| i + 2));
    for s in starts {
        if let Some(rest) = h[s..].strip_prefix(needle.as_str()) {
            let value = rest.split(';').next().unwrap_or("");
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Like `Math.random().toString(36).slice(2)`.
fn new_session_id() -> String {
    const B36: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    (0..11)
        .map(|_| B36[(RandomState::new().build_hasher().finish() % 36) as usize] as char)
        .collect()
}

/// JavaScript's `encodeURIComponent`.
fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `url.search`. The server keeps only the decoded query, so this is rebuilt from it.
fn search_of(req: &Request) -> String {
    if req.query.is_empty() {
        return String::new();
    }
    let pairs: Vec<String> = req.query.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("?{}", pairs.join("&"))
}

/// `/api/tasks/:id` with digits only (JS `\d+`).
fn task_id(path: &str) -> Option<u64> {
    let digits = path.strip_prefix("/api/tasks/")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn route(req: &Request) -> Result<Response, String> {
    let method = req.method.as_str();
    let path = req.path.as_str();
    let cookie = req.header("cookie");

    if path == "/login" && method == "GET" {
        return Ok(send(200, &pages::login_page(req.query("next").unwrap_or("/"), None), &[]));
    }
    if path == "/login" && method == "POST" {
        let b = body(req)?;
        let (email, password, next) = (field(&b, "email"), field(&b, "password"), field(&b, "next"));
        if !truthy(email) || !truthy(password) {
            let next = match next {
                None | Some(Value::Null) => "/".to_string(),
                Some(v) => js_string(v),
            };
            let page = pages::login_page(&next, Some("Enter an email and a password."));
            return Ok(send(400, &page, &[]));
        }
        let sid = new_session_id();
        state().sessions.insert(sid.clone(), js_string(email.unwrap_or(&Value::Null)));
        let location = match next {
            Some(Value::String(s)) if s.starts_with('/') => s.clone(),
            _ => "/".to_string(),
        };
        let set_cookie = format!("acme_session={sid}; Path=/; HttpOnly; SameSite=Lax");
        return Ok(send(303, "", &[("location", location.as_str()), ("set-cookie", set_cookie.as_str())]));
    }
    if path == "/logout" {
        if let Some(sid) = cookie_value(cookie, "acme_session") {
            state().sessions.remove(&sid);
        }
        return Ok(send(
            303,
            "",
            &[("location", "/login"), ("set-cookie", "acme_session=; Path=/; Max-Age=0")],
        ));
    }

    let user = cookie_value(cookie, "acme_session").and_then(|sid| state().sessions.get(&sid).cloned());
    let Some(user) = user else {
        if path.starts_with("/api/") {
            return Ok(json(401, r#"{"error":"Sign in first"}"#.to_string()));
        }
        let next = encode_uri_component(&format!("{path}{}", search_of(req)));
        return Ok(send(303, "", &[("location", format!("/login?next={next}").as_str())]));
    };

    if let Some(res) = signed_in_route(req, &user) {
        return res;
    }
    if let Some(id) = task_id(path) {
        let mut st = state();
        if let Some(i) = st.tasks.iter().position(|t| u64::from(t.id) == id) {
            match method {
                "PATCH" => {
                    let b = body(req)?;
                    let t = &mut st.tasks[i];
                    if let Some(Value::Bool(done)) = field(&b, "done") {
                        t.done = *done;
                    }
                    if let Some(Value::String(status)) = field(&b, "status") {
                        if ["todo", "doing", "done"].contains(&status.as_str()) {
                            t.status = status.clone();
                        }
                    }
                    return Ok(json(200, t.to_json()));
                }
                "DELETE" => {
                    st.tasks.remove(i);
                    return Ok(json(200, "{}".to_string()));
                }
                _ => {}
            }
        }
    }
    Ok(send(404, "<h1>Not found</h1>", &[]))
}

/// The signed-in routes. `None` when no route matches the method and path.
fn signed_in_route(req: &Request, user: &str) -> Option<Result<Response, String>> {
    let path = req.path.as_str();
    let res = match (req.method.as_str(), path) {
        ("GET", "/") => send(200, &pages::dashboard(user, &state().tasks), &[]),
        ("GET", "/tasks") => send(200, &pages::tasks_page(user, &state().tasks), &[]),
        ("POST", "/tasks") => {
            let b = match body(req) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let title = match field(&b, "title") {
                None | Some(Value::Null) => String::new(),
                Some(v) => js_string(v),
            };
            let title = title.trim();
            if !title.is_empty() {
                let mut st = state();
                let id = st.next_id;
                st.next_id += 1;
                st.tasks.push(Task { id, title: title.to_string(), status: "todo".into(), done: false, seeded: false });
            }
            send(303, "", &[("location", "/tasks")])
        }
        ("GET", "/board") => send(200, &pages::board_page(user, &state().tasks), &[]),
        ("GET", "/settings") => send(200, &pages::settings_page(user, &state().profile), &[]),
        ("GET", "/changelog") => send(200, &pages::changelog_page(user), &[]),
        ("GET", "/help") => send(200, &pages::help_page(), &[]),
        // The dashboard frames its own widget: allowed from the same origin only.
        ("GET", "/widget") => send(
            200,
            &pages::widget(),
            &[("x-frame-options", "SAMEORIGIN"), ("content-security-policy", "frame-ancestors 'self'")],
        ),
        // A Setup Action can start every Demo from the same data: { "action": "goto", "path": "/reset" }.
        ("GET", "/reset") => {
            state().reset();
            send(303, "", &[("location", "/")])
        }
        ("GET", "/api/report") => {
            thread::sleep(Duration::from_millis(REPORT_MS));
            let st = state();
            let open = st.tasks.iter().filter(|t| !t.done).count();
            json(200, format!(r#"{{"total":{},"open":{open}}}"#, st.tasks.len()))
        }
        ("GET", "/api/report.csv") => {
            let st = state();
            let mut lines = vec!["title,status,done".to_string()];
            lines.extend(st.tasks.iter().map(|t| format!("\"{}\",{},{}", t.title, t.status, t.done)));
            let mut res = Response::bytes(200, "text/csv", lines.join("\n").into_bytes());
            res.headers.push(("content-disposition".into(), "attachment; filename=\"tasks.csv\"".into()));
            res
        }
        ("PUT", "/api/profile") => {
            thread::sleep(Duration::from_millis(PROFILE_SAVE_MS));
            let b = match body(req) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let mut st = state();
            for (k, v) in b {
                set_field(&mut st.profile, k, v);
            }
            json(200, pages::profile_json(&st.profile))
        }
        _ => return None,
    };
    Some(Ok(res))
}
