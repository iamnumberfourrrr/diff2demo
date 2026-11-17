//! Planner providers against a fake HTTP server (no model API keys needed): the tool loop,
//! transient-error retry honouring `Retry-After`, non-transient errors, and provider resolution.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use d2d_ai::planner::{PlannerRequest, create_planner};
use d2d_types::config::{PlannerConfig, PlannerProviderId};
use d2d_types::user::Keys;
use d2d_types::util::{Cancel, null_log};

/// One scripted reply: status, extra headers, body.
struct Reply {
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    body: String,
}

fn reply(status: u16, body: &str) -> Reply {
    Reply { status, headers: Vec::new(), body: body.to_string() }
}

/// Serves `replies` in order, one per connection, and records every request (head + body).
fn serve(replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake server");
    let addr = listener.local_addr().expect("local addr");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    thread::spawn(move || {
        for r in replies {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                let done = line == "\r\n";
                head.push_str(&line);
                if done {
                    break;
                }
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            if let Ok(mut all) = log.lock() {
                all.push(format!("{head}{}", String::from_utf8_lossy(&body)));
            }
            let mut out = format!("HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n", r.status, r.body.len());
            for (k, v) in &r.headers {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            out.push_str(&r.body);
            let mut stream = reader.into_inner();
            let _ = stream.write_all(out.as_bytes());
        }
    });
    (format!("http://{addr}"), seen)
}

fn keys(anthropic: Option<&str>) -> Keys {
    Keys {
        anthropic: anthropic.map(str::to_string),
        openai: None,
        openrouter: None,
        elevenlabs: None,
    }
}

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("d2d-ai-planner-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir");
    fs::write(dir.join("page.js"), "export const x = 1;\n").expect("write page");
    dir
}

fn run(planner: &dyn d2d_ai::planner::Planner, cwd: &PathBuf, prompt: &str) -> d2d_types::Result<String> {
    let log = null_log();
    let cancel = Cancel::default();
    planner.run(&PlannerRequest { system: "sys", prompt, cwd, log: &log, cancel: &cancel })
}

#[test]
fn anthropic_tool_loop_feeds_tool_results_back_then_returns_the_answer() {
    let (base, seen) = serve(vec![
        reply(200, r#"{"content":[{"type":"tool_use","id":"t1","name":"list_files","input":{}}]}"#),
        reply(200, r#"{"content":[{"type":"text","text":"{\"done\":true}"}]}"#),
    ]);
    let cfg = PlannerConfig { provider: PlannerProviderId::Anthropic, model: None, base_url: Some(base) };
    let planner = create_planner(&cfg, &keys(Some("sk-test"))).expect("anthropic planner");
    let cwd = scratch_dir("anthropic");

    let answer = run(planner.as_ref(), &cwd, "plan it").expect("run");
    assert_eq!(answer, r#"{"done":true}"#);

    let requests = seen.lock().expect("lock").clone();
    assert_eq!(requests.len(), 2, "one request per model turn");
    assert!(requests[0].to_ascii_lowercase().contains("x-api-key: sk-test"));
    assert!(requests[1].contains(r#""tool_use_id":"t1""#), "second turn carries the tool result: {}", requests[1]);
}

#[test]
fn transient_429_is_retried_after_the_server_s_retry_after() {
    let mut limited = reply(429, r#"{"error":"slow down"}"#);
    limited.headers.push(("Retry-After", "0"));
    let (base, seen) = serve(vec![limited, reply(200, r#"{"content":[{"type":"text","text":"ok"}]}"#)]);
    let cfg = PlannerConfig { provider: PlannerProviderId::Anthropic, model: None, base_url: Some(base) };
    let planner = create_planner(&cfg, &keys(Some("sk-test"))).expect("anthropic planner");
    let cwd = scratch_dir("retry");

    assert_eq!(run(planner.as_ref(), &cwd, "go").expect("retried run"), "ok");
    assert_eq!(seen.lock().expect("lock").len(), 2);
}

#[test]
fn client_error_is_reported_once_with_the_status_and_body() {
    let (base, seen) = serve(vec![reply(400, "bad request body")]);
    let cfg = PlannerConfig { provider: PlannerProviderId::Anthropic, model: None, base_url: Some(base.clone()) };
    let planner = create_planner(&cfg, &keys(Some("sk-test"))).expect("anthropic planner");
    let cwd = scratch_dir("client-error");

    let err = run(planner.as_ref(), &cwd, "go").expect_err("400 must fail");
    assert_eq!(err.0, format!("HTTP 400 from {base}/v1/messages: bad request body"));
    assert_eq!(seen.lock().expect("lock").len(), 1, "non-transient errors are not retried");
}

#[test]
fn openai_compatible_planner_reads_the_first_choice() {
    let (base, _seen) = serve(vec![reply(200, r#"{"choices":[{"message":{"content":"{\"a\":1}"}}]}"#)]);
    let cfg = PlannerConfig {
        provider: PlannerProviderId::Openai,
        model: Some("llama3.1".into()),
        base_url: Some(base),
    };
    let planner = create_planner(&cfg, &keys(None)).expect("openai planner with baseUrl needs no key");
    let cwd = scratch_dir("openai");

    assert_eq!(run(planner.as_ref(), &cwd, "go").expect("run"), r#"{"a":1}"#);
}

#[test]
fn openai_base_url_without_model_is_refused_with_the_ts_wording() {
    let cfg = PlannerConfig {
        provider: PlannerProviderId::Openai,
        model: None,
        base_url: Some("http://127.0.0.1:9".into()),
    };
    let err = create_planner(&cfg, &keys(None)).err().expect("must refuse");
    assert!(err.0.starts_with("openai planner: \"model\" is required when baseUrl is set"), "error: {}", err.0);
}

#[test]
fn anthropic_without_a_key_is_refused() {
    let cfg = PlannerConfig { provider: PlannerProviderId::Anthropic, model: None, base_url: None };
    let err = create_planner(&cfg, &keys(Some(""))).err().expect("must refuse");
    assert_eq!(err.0, "anthropic planner needs ANTHROPIC_API_KEY (env or the nearest .env)");
}
