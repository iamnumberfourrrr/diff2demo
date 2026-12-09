//! HTTP integration tests: every Studio route, served by the real `d2d-http` server on port 0.
//! The engine is `FakeEngine` (media and browser work are faked); all state on disk is real.
//! Tests share a process, so each one takes `SERIAL` and gets its own user directory.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use d2d_studio::testing::{FakeEngine, fixture_plan};
use d2d_studio::{StudioHandle, StudioOptions, start_studio};
use d2d_types::Log;
use d2d_types::config::{ProjectConfig, load_config, write_config};
use serde_json::{Value, json};

/// The Target App URL every project is configured with. Nothing listens there: the fake starts nothing.
const TARGET: &str = "http://127.0.0.1:9/";

static SERIAL: Mutex<()> = Mutex::new(());
static NEXT: AtomicU64 = AtomicU64::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A fresh, canonical directory under the system temp dir, unique within this test process.
fn scratch(kind: &str) -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("d2d-studio-{kind}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir.canonicalize().expect("canonical scratch dir")
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn parse(raw: &[u8]) -> Resp {
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("response has a header block");
        let head = String::from_utf8_lossy(&raw[..split]).into_owned();
        let mut lines = head.split("\r\n");
        let status = lines
            .next()
            .and_then(|l| l.split(' ').nth(1))
            .and_then(|s| s.parse().ok())
            .expect("status line");
        let headers = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))
            .collect();
        Resp { status, headers, body: raw[split + 4..].to_vec() }
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// One request over a fresh connection (`Connection: close`), read to the end.
fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect to the Studio");
    s.set_read_timeout(Some(Duration::from_secs(20))).expect("read timeout");
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nAccept-Encoding: identity\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).expect("write request head");
    // The server may answer (413) before reading a large body; a failed write is then expected.
    let _ = s.write_all(body);
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    Resp::parse(&raw)
}

/// Reads from `s` until `needle` appears in the bytes so far.
fn read_until(s: &mut TcpStream, needle: &[u8]) -> Vec<u8> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    while !got.windows(needle.len()).any(|w| w == needle) {
        let n = s.read(&mut buf).expect("stream read");
        assert!(n > 0, "stream closed before {:?}", String::from_utf8_lossy(needle));
        got.extend_from_slice(&buf[..n]);
    }
    got
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("run git");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A git repo with one commit; returns the commit id.
fn git_repo(repo: &Path) -> String {
    git(repo, &["init", "-q"]);
    git(repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    git(repo, &["rev-parse", "HEAD"])
}

fn configure(repo: &Path) {
    let cfg: ProjectConfig = serde_json::from_value(json!({ "url": TARGET })).expect("project config");
    write_config(repo, &cfg).expect("write diff2demo.config.json");
}

fn plan_json() -> Value {
    serde_json::to_value(fixture_plan()).expect("fixture plan as JSON")
}

struct Harness {
    engine: Arc<FakeEngine>,
    port: u16,
    studio: Option<StudioHandle>,
    _serial: MutexGuard<'static, ()>,
}

impl Harness {
    /// Starts a Studio on port 0 with a fresh user directory and the scripted engine.
    fn new(setup: impl FnOnce(&mut FakeEngine)) -> Self {
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: every test holds SERIAL for its whole run, so no other thread of this binary touches the environment.
        unsafe { std::env::set_var("DIFF2DEMO_HOME", scratch("home")) };
        let mut engine = FakeEngine::new(TARGET);
        setup(&mut engine);
        let engine = Arc::new(engine);
        let log: Log = Arc::new(|_: &str| {});
        let studio = start_studio(StudioOptions { port: 0, repos: Vec::new(), log, engine: engine.clone() })
            .expect("start the Studio");
        let port = studio.url.trim_end_matches('/').rsplit(':').next().unwrap_or_default().parse().expect("port in the Studio URL");
        Harness { engine, port, studio: Some(studio), _serial: serial }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Resp {
        match body {
            Some(b) => send(self.port, method, path, &[("Content-Type", "application/json")], b.to_string().as_bytes()),
            None => send(self.port, method, path, &[], b""),
        }
    }

    /// A request that must succeed (200); returns its JSON body.
    fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let r = self.call(method, path, body);
        assert_eq!(r.status, 200, "{method} {path}: {}", r.text());
        r.json()
    }

    /// A request that must fail with `status`, whose error message contains `msg`.
    fn fails(&self, method: &str, path: &str, body: Option<Value>, status: u16, msg: &str) {
        let r = self.call(method, path, body);
        assert_eq!(r.status, status, "{method} {path}: {}", r.text());
        let error = r.json()["error"].as_str().unwrap_or_default().to_string();
        assert!(error.contains(msg), "{method} {path}: error {error:?} lacks {msg:?}");
    }

    /// Registers a project for `repo` and returns its id.
    fn project(&self, repo: &Path) -> String {
        let s = self.ok("POST", "/api/projects", Some(json!({ "path": repo.display().to_string() })));
        s["id"].as_str().expect("project id").to_string()
    }

    /// A blank Demo (empty Plan, state `draft`) in `pid`; returns its id.
    fn blank_demo(&self, pid: &str) -> String {
        let d = self.ok("POST", &format!("/api/projects/{pid}/demos"), Some(json!({ "title": "Demo" })));
        d["id"].as_str().expect("demo id").to_string()
    }

    /// Waits until no job is queued, running or waiting. A waiting Repair counts as busy, so call this after deciding it.
    fn wait_idle(&self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let jobs = self.ok("GET", "/api/jobs", None);
            let busy = jobs
                .as_array()
                .map(|js| js.iter().any(|j| !matches!(j["state"].as_str(), Some("done" | "failed" | "cancelled"))))
                .unwrap_or(false);
            if !busy {
                return jobs;
            }
            assert!(Instant::now() < deadline, "jobs never settled: {jobs}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until the Demo reports `state`; returns its detail.
    fn wait_state(&self, did: &str, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let d = self.ok("GET", &format!("/api/demos/{did}"), None);
            if d["state"].as_str() == Some(state) {
                return d;
            }
            assert!(Instant::now() < deadline, "demo {did} never reached {state}: {d}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn state(&self, did: &str) -> String {
        self.ok("GET", &format!("/api/demos/{did}"), None)["state"].as_str().unwrap_or_default().to_string()
    }

    fn calls(&self) -> Vec<String> {
        lock(&self.engine.calls).clone()
    }

    fn page(&self, i: usize) -> Arc<d2d_studio::testing::FakeLivePage> {
        lock(&self.engine.pages)[i].clone()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(s) = self.studio.take() {
            s.close();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------------------------

#[test]
fn projects_add_detail_config_detect_and_remove() {
    let h = Harness::new(|_| {});
    assert_eq!(h.ok("GET", "/api/projects", None), json!([]));

    h.fails("POST", "/api/projects", Some(json!({})), 400, "\"path\" must be a non-empty string");
    let missing = scratch("gone").join("nope");
    h.fails("POST", "/api/projects", Some(json!({ "path": missing.display().to_string() })), 400, "is not a folder");

    let repo = scratch("repo");
    let pid = h.project(&repo);
    assert_eq!(h.ok("GET", "/api/projects", None).as_array().map(Vec::len), Some(1));

    assert!(h.ok("GET", &format!("/api/projects/{pid}"), None).is_object());
    h.fails("GET", &format!("/api/projects/{pid}?limit=0"), None, 400, "\"limit\" must be a whole number from 1 to 500");
    h.fails("GET", "/api/projects/zzzz", None, 404, "No project zzzz");

    h.ok("PUT", &format!("/api/projects/{pid}/config"), Some(json!({ "url": TARGET })));
    assert!(load_config(&repo).expect("load config").is_some(), "PUT config writes the file");

    let detected = h.ok("POST", &format!("/api/projects/{pid}/detect"), None);
    assert_eq!(detected["url"], TARGET);

    h.ok("DELETE", &format!("/api/projects/{pid}"), None);
    assert_eq!(h.ok("GET", "/api/projects", None), json!([]));
}

#[test]
fn git_actions_refuse_plain_folders_and_switch_on_a_repo() {
    let h = Harness::new(|_| {});

    let plain = scratch("plain");
    let pid = h.project(&plain);
    for action in ["switch", "fetch", "pull"] {
        h.fails(
            "POST",
            &format!("/api/projects/{pid}/git/{action}"),
            Some(json!({ "branch": "main" })),
            400,
            "is not a git repository",
        );
    }

    let repo = scratch("git");
    git_repo(&repo);
    let gid = h.project(&repo);
    let branch = git(&repo, &["branch", "--show-current"]);
    h.ok("POST", &format!("/api/projects/{gid}/git/switch"), Some(json!({ "branch": branch })));
    h.fails("POST", &format!("/api/projects/{gid}/git/switch"), Some(json!({})), 400, "\"branch\" must be a non-empty string");
    h.ok("POST", &format!("/api/projects/{gid}/git/fetch"), None);
}

// ---------------------------------------------------------------------------------------------
// Demos: creation, detail, plan, delete
// ---------------------------------------------------------------------------------------------

#[test]
fn demo_creation_plan_and_delete() {
    let h = Harness::new(|_| {});
    let repo = scratch("repo");
    configure(&repo);
    let pid = h.project(&repo);
    let create = format!("/api/projects/{pid}/demos");

    // Without a config file the project cannot create Demos; this repo has one, so go straight to the body checks.
    h.fails("POST", &create, Some(json!({ "brief": "   " })), 400, "\"brief\" must be a non-empty string");
    h.fails("POST", &create, Some(json!({ "shas": [] })), 400, "\"shas\" must be a non-empty list of commit ids");
    h.fails("POST", &create, Some(json!({})), 400, "\"title\" must be a non-empty string");

    let did = h.blank_demo(&pid);
    assert_eq!(h.state(&did), "draft");
    let detail = h.ok("GET", &format!("/api/demos/{did}"), None);
    assert_eq!(detail["plan"]["steps"], json!([]));

    h.fails("PUT", &format!("/api/demos/{did}/plan"), Some(json!({ "version": 2 })), 400, "");

    let mut edited = plan_json();
    edited["title"] = json!("Edited");
    let put = h.ok("PUT", &format!("/api/demos/{did}/plan"), Some(edited));
    assert_eq!(put["plan"]["title"], "Edited");

    let removed = h.ok("DELETE", &format!("/api/demos/{did}"), None);
    assert_eq!(removed["pid"], pid.as_str());
    h.fails("GET", &format!("/api/demos/{did}"), None, 404, "No demo");
}

#[test]
fn import_previews_then_creates_a_draft_demo() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let file = json!({ "name": "tour.spec.ts", "text": "test('tour', async ({ page }) => {});" });

    let preview = h.ok("POST", &format!("/api/projects/{pid}/import"), Some(file.clone()));
    assert_eq!(preview["source"], "Playwright test");
    assert_eq!(preview["steps"], 2);
    assert_eq!(preview["notes"], json!(["one thing was left out"]));
    h.fails("POST", &format!("/api/projects/{pid}/import"), Some(json!({ "name": "x", "text": " " })), 400, "Choose a Chrome Recorder export");

    let demo = h.ok("POST", &format!("/api/projects/{pid}/demos"), Some(json!({ "import": file })));
    let did = demo["id"].as_str().expect("demo id");
    assert_eq!(h.state(did), "draft");
    let detail = h.ok("GET", &format!("/api/demos/{did}"), None);
    assert_eq!(detail["plan"]["steps"].as_array().map(Vec::len), Some(2));
    assert!(h.calls().iter().any(|c| c == "import:tour.spec.ts"));

    h.engine.fail("import", "tour.spec.ts is not a recording or a test diff2demo can read");
    h.fails("POST", &format!("/api/projects/{pid}/demos"), Some(json!({ "import": file })), 400, "not a recording or a test");
}

#[test]
fn teaching_in_a_browser_window_ends_in_a_draft_demo() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let start = format!("/api/projects/{pid}/teach");

    h.fails("POST", &start, Some(json!({ "title": " " })), 400, "\"title\" must be a non-empty string");
    h.fails("POST", &start, Some(json!({ "title": "Tour", "startPath": "tasks" })), 400, "The start page is a path");

    let started = h.ok("POST", &start, Some(json!({ "title": "Tour", "startPath": "/tasks", "talk": true })));
    let id = started["teachId"].as_str().expect("teach id");
    assert!(h.calls().iter().any(|c| c == "teach:/tasks:talk"), "{:?}", h.calls());
    let status = h.ok("GET", &format!("/api/teach/{id}"), None);
    assert_eq!(status["done"], true);
    assert_eq!(status["step"], 2);

    let finished = h.ok("POST", &format!("/api/teach/{id}/finish"), None);
    assert_eq!(finished["notes"], json!(["cut where you pressed New Step"]));
    assert_eq!(finished["demo"]["title"], "Tour");
    let did = finished["demo"]["id"].as_str().expect("demo id");
    assert_eq!(h.state(did), "draft");
    let detail = h.ok("GET", &format!("/api/demos/{did}"), None);
    assert_eq!(detail["plan"]["steps"][0]["narration"], "");
    h.fails("POST", &format!("/api/teach/{id}/finish"), None, 404, "already closed");

    // A window the author gives up on leaves no Demo behind.
    let again = h.ok("POST", &start, Some(json!({ "title": "Tour" })));
    let id = again["teachId"].as_str().expect("teach id");
    h.ok("DELETE", &format!("/api/teach/{id}"), None);
    h.fails("GET", &format!("/api/teach/{id}"), None, 404, "already closed");

    h.engine.fail("teach", "Chrome was not found");
    h.fails("POST", &start, Some(json!({ "title": "Tour" })), 409, "Chrome was not found");
}

#[test]
fn a_rewrite_answers_with_the_changed_plan_and_saves_nothing() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let did = h.blank_demo(&pid);
    let url = format!("/api/demos/{did}/rewrite");

    h.fails("POST", &url, Some(json!({ "plan": plan_json(), "say": " " })), 400, "\"say\" must be a non-empty string");
    let mut empty = plan_json();
    empty["steps"] = json!([]);
    h.fails("POST", &url, Some(json!({ "plan": empty, "say": "skip Step 2" })), 400, "no Steps to change");

    let got = h.ok("POST", &url, Some(json!({ "plan": plan_json(), "say": "skip Step 2" })));
    assert_eq!(got["plan"]["steps"].as_array().map(Vec::len), Some(1));
    assert_eq!(got["changes"].as_array().map(Vec::len), Some(1));
    assert!(h.calls().iter().any(|c| c == "rewrite:skip Step 2"));
    let detail = h.ok("GET", &format!("/api/demos/{did}"), None);
    assert_eq!(detail["plan"]["steps"], json!([]), "the view saves a Rewrite, not the route");

    h.engine.fail("rewrite", "no planner\nsecond line");
    h.fails("POST", &url, Some(json!({ "plan": plan_json(), "say": "skip Step 2" })), 502, "The planner could not change the Plan: no planner");
}

#[test]
fn demo_from_brief_and_shas_plans_in_a_job() {
    let repo = scratch("repo");
    let sha = git_repo(&repo);
    configure(&repo);
    let h = Harness::new(move |e| e.commits = vec![sha.clone()]);
    let pid = h.project(&repo);
    let create = format!("/api/projects/{pid}/demos");

    let by_brief = h.ok("POST", &create, Some(json!({ "brief": "Show the save button" })));
    let by_sha = h.ok("POST", &create, Some(json!({ "shas": [h.engine.commits[0].clone()] })));
    assert_ne!(by_brief["id"], by_sha["id"]);
    h.wait_idle();

    assert!(h.calls().iter().filter(|c| c.as_str() == "plan").count() >= 2, "both Demos planned: {:?}", h.calls());
    assert_ne!(h.state(by_sha["id"].as_str().unwrap_or_default()), "planning");
}

#[test]
fn uncommitted_demo_needs_changes_in_a_git_repo() {
    let repo = scratch("repo");
    git_repo(&repo);
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    h.fails(
        "POST",
        &format!("/api/projects/{pid}/demos"),
        Some(json!({ "uncommitted": true })),
        400,
        "Nothing is uncommitted under this project folder",
    );
}

#[test]
fn uncommitted_demo_plans_the_changes() {
    let repo = scratch("repo");
    git_repo(&repo);
    configure(&repo);
    let h = Harness::new(|e| e.changed = vec![serde_json::from_value(json!({ "path": "ui.tsx", "added": 1, "removed": 0 })).expect("changed file")]);
    let pid = h.project(&repo);
    let demo = h.ok("POST", &format!("/api/projects/{pid}/demos"), Some(json!({ "uncommitted": true })));
    assert_eq!(demo["change"]["uncommitted"], true);
    h.wait_idle();
    assert!(h.calls().iter().any(|c| c == "plan"));
}

#[test]
fn uncommitted_demo_refuses_a_plain_folder() {
    let repo = scratch("plain");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    h.fails("POST", &format!("/api/projects/{pid}/demos"), Some(json!({ "uncommitted": true })), 400, "is not a git repository");
}

#[test]
fn failed_plan_job_leaves_the_demo_in_error() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|e| e.fail("plan", "the planner is offline"));
    let pid = h.project(&repo);
    let demo = h.ok("POST", &format!("/api/projects/{pid}/demos"), Some(json!({ "brief": "Show it" })));
    let did = demo["id"].as_str().unwrap_or_default().to_string();
    h.wait_idle();
    let detail = h.wait_state(&did, "error");
    assert!(detail.to_string().contains("the planner is offline"), "error text kept: {detail}");
}

// ---------------------------------------------------------------------------------------------
// Recording, repairs, voice, narration, render
// ---------------------------------------------------------------------------------------------

#[test]
fn record_films_stale_takes_and_reports_gaps() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let did = h.blank_demo(&pid);
    let record = format!("/api/demos/{did}/record");

    h.fails("POST", &record, None, 409, "This Demo has no Plan yet");

    h.ok("PUT", &format!("/api/demos/{did}/plan"), Some(plan_json()));
    h.fails("POST", &record, Some(json!({ "steps": [] })), 400, "\"steps\" must list Step indexes from 0 to 1");
    h.fails("POST", &record, Some(json!({ "steps": [5] })), 400, "\"steps\" must list Step indexes from 0 to 1");

    let job = h.ok("POST", &record, Some(json!({})));
    assert_eq!(job["kind"], "record");
    h.wait_idle();
    assert!(h.calls().iter().any(|c| c == "record:0,1"), "every stale Step filmed: {:?}", h.calls());
    assert_eq!(h.state(&did), "recorded");

    h.fails("POST", &record, Some(json!({})), 409, "Every Step already has a fresh Take");
    h.ok("POST", &record, Some(json!({ "steps": [0] })));
    h.wait_idle();
    assert!(h.calls().iter().any(|c| c == "record:0"));

    let mut silent = plan_json();
    silent["steps"][1]["narration"] = json!("");
    h.ok("PUT", &format!("/api/demos/{did}/plan"), Some(silent));
    h.fails("POST", &record, Some(json!({ "steps": [1] })), 409, "Step 2 has no Narration yet");
}

#[test]
fn repair_accept_and_reject() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|e| e.ask_repair = true);
    let pid = h.project(&repo);

    let accepted = h.blank_demo(&pid);
    h.ok("PUT", &format!("/api/demos/{accepted}/plan"), Some(plan_json()));
    h.ok("POST", &format!("/api/demos/{accepted}/record"), Some(json!({})));
    h.wait_state(&accepted, "needs-repair-decision");

    h.fails("POST", &format!("/api/demos/{accepted}/repair"), Some(json!({ "accept": "yes" })), 400, "must be true or false");
    h.ok("POST", &format!("/api/demos/{accepted}/repair"), Some(json!({ "accept": true })));
    h.wait_idle();
    assert_eq!(h.state(&accepted), "recorded");
    h.fails("POST", &format!("/api/demos/{accepted}/repair"), Some(json!({ "accept": true })), 409, "No Repair is waiting for a decision");

    let rejected = h.blank_demo(&pid);
    h.ok("PUT", &format!("/api/demos/{rejected}/plan"), Some(plan_json()));
    h.ok("POST", &format!("/api/demos/{rejected}/record"), Some(json!({})));
    h.wait_state(&rejected, "needs-repair-decision");
    h.ok("POST", &format!("/api/demos/{rejected}/repair"), Some(json!({ "accept": false })));
    h.wait_idle();
    // A refused repair ends the run as failed; the Takes already filmed keep the Demo recorded.
    let detail = h.ok("GET", &format!("/api/demos/{rejected}"), None);
    assert_eq!(detail["run"]["passed"], false, "the run records the refusal");
    assert!(h.ok("GET", "/api/jobs", None).to_string().contains("could not be filmed"), "the job fails with the reason");
}

#[test]
fn voice_clips_and_narration_drafts() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let did = h.blank_demo(&pid);
    h.ok("PUT", &format!("/api/demos/{did}/plan"), Some(plan_json()));

    h.ok("POST", &format!("/api/demos/{did}/voice/0"), None);
    h.fails("POST", &format!("/api/demos/{did}/voice/x"), None, 400, "Step must be a number");

    // Narration: a plan whose Steps have no text yet gets a draft for each.
    let mut bare = plan_json();
    bare["steps"][0]["narration"] = json!("");
    bare["steps"][1]["narration"] = json!("");
    let drafted = h.ok("POST", &format!("/api/demos/{did}/narration"), Some(json!({ "plan": bare })));
    assert_eq!(drafted["narrations"].as_array().map(Vec::len), Some(2));

    h.fails("POST", &format!("/api/demos/{did}/narration"), Some(json!({ "plan": plan_json() })), 400, "Every Step already has Narration");
    let one = h.ok("POST", &format!("/api/demos/{did}/narration"), Some(json!({ "plan": plan_json(), "steps": [1] })));
    assert_eq!(one["narrations"].as_array().map(Vec::len), Some(1));
    h.fails("POST", &format!("/api/demos/{did}/narration"), Some(json!({ "plan": {} })), 400, "");

    h.engine.fail("draft", "no planner key");
    h.fails("POST", &format!("/api/demos/{did}/narration"), Some(json!({ "plan": bare })), 502, "The planner could not draft Narration: no planner key");

    h.engine.fail("narrate", "tts is down");
    h.fails("POST", &format!("/api/demos/{did}/voice/0"), None, 400, "tts is down");
}

#[test]
fn render_needs_fresh_takes_then_renders() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let did = h.blank_demo(&pid);
    h.ok("PUT", &format!("/api/demos/{did}/plan"), Some(plan_json()));
    h.fails("POST", &format!("/api/demos/{did}/render"), None, 409, "Render needs a fresh Take of every Step");

    h.ok("POST", &format!("/api/demos/{did}/record"), Some(json!({})));
    h.wait_idle();
    let job = h.ok("POST", &format!("/api/demos/{did}/render"), None);
    assert_eq!(job["kind"], "render");
    h.wait_idle();
    assert_eq!(h.state(&did), "rendered");
    assert!(h.calls().iter().any(|c| c == "join") && h.calls().iter().any(|c| c == "outputs"));
}

// ---------------------------------------------------------------------------------------------
// Jobs and events
// ---------------------------------------------------------------------------------------------

#[test]
fn jobs_list_cancel_and_events_stream() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    assert_eq!(h.ok("GET", "/api/jobs", None), json!([]));
    h.fails("POST", "/api/jobs/nope/cancel", None, 404, "No job nope");

    let mut events = TcpStream::connect(("127.0.0.1", h.port)).expect("connect for events");
    events.set_read_timeout(Some(Duration::from_secs(20))).expect("read timeout");
    events
        .write_all(b"GET /api/events HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\n\r\n")
        .expect("request events");
    // The Studio writes ": connected" once the subscriber is registered, so changes after it are seen.
    read_until(&mut events, b": connected");

    h.project(&repo);
    let seen = read_until(&mut events, b"project");
    assert!(String::from_utf8_lossy(&seen).contains("data:"), "an SSE data line arrived");
}

// ---------------------------------------------------------------------------------------------
// Auth profiles and Demo settings that use them
// ---------------------------------------------------------------------------------------------

#[test]
fn auth_profile_login_and_demo_settings() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    assert_eq!(h.ok("GET", "/api/auth-profiles", None), json!([]));

    h.fails("POST", "/api/auth-profiles", Some(json!({ "name": "../x", "url": "https://app.test/" })), 400, "");
    h.fails("POST", "/api/auth-profiles", Some(json!({ "name": "alice", "url": "ftp://app.test/" })), 400, "\"url\" must be an http(s) URL");

    let login = h.ok("POST", "/api/auth-profiles", Some(json!({ "name": "alice", "url": "https://app.test/login" })));
    let login_id = login["loginId"].as_str().expect("loginId").to_string();
    let saved = h.ok("POST", &format!("/api/auth-logins/{login_id}/finish"), None);
    assert_eq!(saved["name"], "alice");
    h.fails("POST", &format!("/api/auth-logins/{login_id}/finish"), None, 404, "That sign-in has already ended");

    let profiles = h.ok("GET", "/api/auth-profiles", None);
    assert_eq!(profiles[0]["name"], "alice");

    let pid = h.project(&repo);
    let did = h.blank_demo(&pid);
    h.fails("PUT", &format!("/api/demos/{did}/auth-profile"), Some(json!({ "name": "ghost" })), 400, "No Auth Profile \"ghost\"");
    h.fails("PUT", &format!("/api/demos/{did}/auth-profile"), Some(json!({})), 400, "The Auth Profile must be a saved profile name or null");
    h.ok("PUT", &format!("/api/demos/{did}/auth-profile"), Some(json!({ "name": "alice" })));
    h.ok("PUT", &format!("/api/demos/{did}/auth-profile"), Some(json!({ "name": null })));

    h.ok("PUT", &format!("/api/demos/{did}/start-point"), Some(json!({ "authProfile": "alice" })));
    h.fails("PUT", &format!("/api/demos/{did}/start-point"), Some(json!({})), 400, "");
}

// ---------------------------------------------------------------------------------------------
// Live Pages
// ---------------------------------------------------------------------------------------------

#[test]
fn live_page_routes_drive_the_page() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let did = h.blank_demo(&pid);
    h.ok("PUT", &format!("/api/demos/{did}/plan"), Some(plan_json()));
    let live = |rest: &str| format!("/api/live/{did}{rest}");

    assert_eq!(h.ok("GET", "/api/live", None), json!([]));
    h.fails("GET", &live("/stream"), None, 404, "The Live Page is not open");
    h.fails("POST", &live("/copy"), None, 409, "The Live Page is not open");

    h.ok("POST", &live(""), None);
    assert_eq!(h.ok("GET", "/api/live", None).as_array().map(Vec::len), Some(1));

    h.ok("POST", &live("/input"), Some(json!({ "events": [] })));
    h.fails("POST", &live("/input"), Some(json!({ "events": "x" })), 400, "list of at most 500 input events");
    h.ok("POST", &live("/choose"), Some(json!({ "value": "a" })));
    h.fails("POST", &live("/choose"), Some(json!({})), 400, "must be a");
    h.ok("POST", &live("/navigate"), Some(json!({ "to": "/settings" })));
    h.ok("POST", &live("/teach"), Some(json!({ "on": true })));
    h.fails("POST", &live("/teach"), Some(json!({})), 400, "must be true or false");
    assert!(h.ok("POST", &live("/copy"), None)["text"].is_string());

    h.ok("POST", &live("/hover"), Some(json!({ "x": 1, "y": 2 })));
    h.fails("POST", &live("/hover"), Some(json!({ "x": "a", "y": 1 })), 400, "\"x\" must be a number");

    let picked = h.ok("POST", &live("/pick"), Some(json!({ "x": 10, "y": 20 })));
    assert_eq!(picked["selector"], "#save");

    let acted = h.ok("POST", &live("/act"), Some(json!({ "verb": "click" })));
    assert!(acted["action"].is_object());
    h.fails("POST", &live("/act"), Some(json!({ "verb": "teleport" })), 400, "\"verb\" must be one of");

    h.ok("POST", &live("/replay"), Some(json!({ "plan": plan_json(), "step": 0, "action": 0 })));
    h.fails("POST", &live("/replay"), Some(json!({ "plan": plan_json(), "step": 9, "action": 0 })), 400, "No such Step or Action in the Plan");
    h.fails("POST", &live("/replay"), Some(json!({ "plan": {}, "step": 0, "action": 0 })), 400, "");

    let profile = d2d_types::user::auth_profile_path("alice").expect("profile path");
    std::fs::create_dir_all(profile.parent().expect("profile dir")).expect("create auth dir");
    std::fs::write(&profile, "{}").expect("write profile");
    let detail = h.ok("POST", &live("/auth-profile"), Some(json!({ "name": "alice" })));
    assert_eq!(detail["id"], did.as_str());

    // A busy page refuses calls with 409; the page is still open afterwards.
    h.page(0).busy.store(true, Ordering::SeqCst);
    h.fails("POST", &live("/copy"), None, 409, "The Live Page is busy: filming or replaying");
    h.page(0).busy.store(false, Ordering::SeqCst);

    h.ok("DELETE", &live(""), None);
    assert_eq!(h.ok("GET", "/api/live", None), json!([]));
}

#[test]
fn live_stream_sends_the_latest_frame_to_a_new_viewer() {
    let repo = scratch("repo");
    configure(&repo);
    let h = Harness::new(|_| {});
    let pid = h.project(&repo);
    let did = h.blank_demo(&pid);
    h.ok("POST", &format!("/api/live/{did}"), None);
    h.page(0).push_frame(b"JPEG-FRAME-1");

    let mut s = TcpStream::connect(("127.0.0.1", h.port)).expect("connect for stream");
    s.set_read_timeout(Some(Duration::from_secs(20))).expect("read timeout");
    s.write_all(format!("GET /api/live/{did}/stream HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
        .expect("request stream");
    let got = read_until(&mut s, b"JPEG-FRAME-1");
    assert!(String::from_utf8_lossy(&got).contains("multipart"), "a multipart stream");
}

// ---------------------------------------------------------------------------------------------
// Static UI, media, routing and HTTP error mapping
// ---------------------------------------------------------------------------------------------

#[test]
fn ui_is_served_gzipped_with_spa_fallback() {
    let h = Harness::new(|_| {});

    let index = h.call("GET", "/", None);
    assert_eq!(index.status, 200);
    assert!(index.header("content-type").unwrap_or_default().starts_with("text/html"));
    assert_eq!(index.header("content-encoding"), Some("gzip"));
    assert_eq!(&index.body[..2], &[0x1f, 0x8b], "the asset is served as stored gzip");
    assert_eq!(index.header("cache-control"), Some("no-cache"), "index.html is revalidated");

    let app = h.call("GET", "/app.wasm", None);
    assert_eq!(app.status, 200);
    assert_eq!(app.header("content-type"), Some("application/wasm"));

    let deep = h.call("GET", "/projects/some/route", None);
    assert_eq!(deep.status, 200, "unknown paths fall back to index.html");
    assert!(deep.header("content-type").unwrap_or_default().starts_with("text/html"));

    h.fails("POST", "/", None, 405, "POST is not allowed here");
    h.fails("GET", "/api/missing", None, 404, "No route GET /api/missing");
    h.fails("DELETE", "/api/projects", None, 405, "DELETE is not allowed here");
}

#[test]
fn media_files_are_served_with_ranges_and_no_escape() {
    let h = Harness::new(|_| {});
    let dir = d2d_studio::store::studio_dir();
    std::fs::create_dir_all(&dir).expect("create studio dir");
    std::fs::write(dir.join("hello.txt"), "0123456789").expect("write media file");

    let whole = h.call("GET", "/media/hello.txt", None);
    assert_eq!(whole.status, 200);
    assert_eq!(whole.text(), "0123456789");

    let ranged = send(h.port, "GET", "/media/hello.txt", &[("Range", "bytes=0-3")], b"");
    assert_eq!(ranged.status, 206);
    assert_eq!(ranged.text(), "0123");

    let escaped = send(h.port, "GET", "/media/%2e%2e/%2e%2e/etc/passwd", &[], b"");
    assert_ne!(escaped.status, 200, "media paths cannot leave the studio directory");
}

#[test]
fn request_bodies_are_checked() {
    let h = Harness::new(|_| {});
    let json_ct = [("Content-Type", "application/json")];

    let not_json = send(h.port, "POST", "/api/projects", &json_ct, b"{");
    assert_eq!(not_json.status, 400);
    assert_eq!(not_json.json()["error"], "Request body is not valid JSON");

    let not_object = send(h.port, "POST", "/api/projects", &json_ct, b"[]");
    assert_eq!(not_object.status, 400);
    assert_eq!(not_object.json()["error"], "Expected a JSON object");

    let huge = vec![b' '; 2_100_000];
    let too_big = send(h.port, "POST", "/api/projects", &json_ct, &huge);
    assert_eq!(too_big.status, 413);
    assert_eq!(too_big.json()["error"], "Request body too large");
}
