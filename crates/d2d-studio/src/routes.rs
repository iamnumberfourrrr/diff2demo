//! The Studio's HTTP route table (TS `routes.ts`): projects, Demos, git actions, Auth Profiles, jobs and events.
//! The Live Page routes live in `live.rs`. Each handler answers with the TypeScript Studio's JSON and status codes,
//! because the UI reads both.
//!
//! Handlers are plain `fn`s, not closures over state: each gets the shared `Studio` and the request, so the table is
//! one flat list and the handlers stay testable through HTTP.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use d2d_api::{AuthProfileInfo, DemoState, JobKind, Plan, ProjectSummary, ServerEvent};
use d2d_http::{body, HttpError, HttpResult, Request, Response, Router};
use d2d_types::config::write_config;
use d2d_types::plan::validate_plan;
use d2d_types::user::user_dir;
use d2d_types::{Cancel, Log};
use serde_json::{json, Value};

use crate::config_watch::ConfigWatcher;
use crate::engine::{Engine, LoginWindow, NarrationRequest, PlanSource, RewriteRequest, TeachOptions, TeachWindow};
use crate::git;
use crate::jobs::{events_response, Bus, Queue};
use crate::live::{self, LiveHub};
use crate::pipelines::{
    announce, config_changed, effective, ensure_app, plan_job, record_job, render_job, voice_clip, DemoRef, Env,
};
use crate::store::{
    as_project_config, demo_dir, demo_detail, demo_state, empty_plan, find_demo, project_detail, project_summary,
    read_config, read_meta, read_plan, read_registry, repo_of, require_config, save_plan, takes_of, write_meta,
    write_registry, DemoMeta, StoredChange,
};
use crate::takes::TakeState;
use crate::util::{check_profile_name, first_line, iso_of, lock, now, origin_of, random_hex, resolve, Fail};

/// The state every route shares: the engine, the job machinery, the Live Pages and the Auth Profile sign-ins.
pub struct Studio {
    pub(crate) engine: Arc<dyn Engine>,
    pub(crate) env: Arc<Env>,
    pub(crate) bus: Arc<Bus>,
    pub(crate) queue: Arc<Queue>,
    pub(crate) live: LiveHub,
    pub(crate) watcher: ConfigWatcher,
    pub(crate) logins: Mutex<HashMap<String, Login>>,
    pub(crate) teaching: Mutex<HashMap<String, Teaching>>,
}

/// A browser window the author is showing a Demo in, by the id `POST /api/projects/:pid/teach` returned.
pub(crate) struct Teaching {
    pid: String,
    title: String,
    talk: bool,
    win: Arc<dyn TeachWindow>,
}

impl Studio {
    /// Closes every browser window an author is still teaching in (the Studio is stopping).
    pub(crate) fn close_teaching(&self) {
        for (_, t) in lock(&self.teaching).drain() {
            t.win.cancel();
        }
    }
}

/// An Auth Profile sign-in window still open, by the id `POST /api/auth-profiles` returned.
pub(crate) struct Login {
    name: String,
    win: Arc<dyn LoginWindow>,
}

/// A route handler: the shared state and the request in, the response or the error status out.
type Handler = fn(&Studio, &Request) -> HttpResult;

/// Builds the router for every `/api/` route. `live::add_routes` mounts the Live Page routes on it.
pub fn router(s: &Arc<Studio>) -> Router {
    let mut r = Router::new();
    let m = |r: &mut Router, method: &'static str, pattern: &'static str, h: Handler| {
        let st = s.clone();
        r.route(method, pattern, move |req| h(&st, req));
    };
    m(&mut r, "GET", "/api/projects", list_projects);
    m(&mut r, "POST", "/api/projects", add_project);
    m(&mut r, "GET", "/api/projects/:pid", project);
    m(&mut r, "DELETE", "/api/projects/:pid", remove_project);
    m(&mut r, "POST", "/api/projects/:pid/detect", detect);
    m(&mut r, "PUT", "/api/projects/:pid/config", put_config);
    m(&mut r, "POST", "/api/projects/:pid/git/switch", git_switch);
    m(&mut r, "POST", "/api/projects/:pid/git/fetch", git_fetch);
    m(&mut r, "POST", "/api/projects/:pid/git/pull", git_pull);
    m(&mut r, "POST", "/api/projects/:pid/demos", create_demo);
    m(&mut r, "POST", "/api/projects/:pid/import", import_preview);
    m(&mut r, "POST", "/api/projects/:pid/teach", start_teach);
    m(&mut r, "GET", "/api/teach/:teachId", teach_status);
    m(&mut r, "POST", "/api/teach/:teachId/finish", finish_teach);
    m(&mut r, "DELETE", "/api/teach/:teachId", cancel_teach);

    m(&mut r, "GET", "/api/demos/:did", demo);
    m(&mut r, "PUT", "/api/demos/:did/plan", put_plan);
    m(&mut r, "DELETE", "/api/demos/:did", remove_demo);
    m(&mut r, "POST", "/api/demos/:did/record", record);
    m(&mut r, "POST", "/api/demos/:did/repair", repair);
    m(&mut r, "POST", "/api/demos/:did/voice/:step", voice);
    m(&mut r, "PUT", "/api/demos/:did/auth-profile", put_auth_profile);
    m(&mut r, "PUT", "/api/demos/:did/start-point", put_start_point);
    m(&mut r, "POST", "/api/demos/:did/narration", narration);
    m(&mut r, "POST", "/api/demos/:did/rewrite", rewrite);
    m(&mut r, "POST", "/api/demos/:did/render", render);

    m(&mut r, "GET", "/api/jobs", jobs);
    m(&mut r, "POST", "/api/jobs/:id/cancel", cancel_job);
    m(&mut r, "GET", "/api/events", events);

    m(&mut r, "GET", "/api/auth-profiles", list_profiles);
    m(&mut r, "POST", "/api/auth-profiles", start_login);
    m(&mut r, "POST", "/api/auth-logins/:loginId/finish", finish_login);

    live::add_routes(&mut r, s);
    r
}

// ---- helpers ----

fn bad(msg: impl Into<String>) -> HttpError {
    HttpError::bad_request(msg)
}

fn io_err(e: io::Error) -> HttpError {
    HttpError::new(500, e.to_string())
}

/// The response for a project's summary, which also goes to every open view (TS `bus.send` + the answer).
fn announce_project(s: &Studio, summary: ProjectSummary) -> Response {
    let resp = Response::ok(&summary);
    s.bus.send(&ServerEvent::Project { project: summary });
    resp
}

/// A Demo's project, repository and folder from its id (TS `demoOf`).
fn demo_of(did: &str) -> HttpResult<(String, PathBuf, String)> {
    let (pid, dir) = find_demo(did)?;
    let repo = repo_of(&pid)?;
    Ok((pid, dir, repo))
}

/// A path segment that must be a whole number (TS `index`).
fn index(v: &str, what: &str) -> HttpResult<usize> {
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad(format!("{what} must be a number")));
    }
    v.parse().map_err(|_| bad(format!("{what} must be a number")))
}

/// The Plan a Demo must have before it can be recorded or rendered (TS `plannedDemo`).
fn planned_demo(dir: &Path) -> HttpResult<Plan> {
    match read_plan(dir)? {
        Some(plan) if !plan.steps.is_empty() => Ok(plan),
        _ => Err(HttpError::new(409, "This Demo has no Plan yet")),
    }
}

/// The Plan in a request body, validated as a draft. A validation message is the first line as the error, the rest
/// as details, so the UI can list each problem (TS `draftPlan`).
fn draft_plan(v: &Value) -> HttpResult<Plan> {
    validate_plan(v, true).map_err(|e| {
        let mut lines = e.0.split('\n').map(str::trim);
        let head = lines.next().unwrap_or("Invalid plan");
        let head = head.strip_suffix(':').unwrap_or(head);
        HttpError::with_details(400, head, lines.map(str::to_owned).collect())
    })
}

/// The Step indexes in a request body, sorted and without repeats. `None` when the value is not a list of indexes
/// from 0 to `n - 1` (a JS number that is a whole number counts, as in the TS Studio).
fn step_indexes(raw: &Value, n: usize) -> Option<Vec<usize>> {
    let items = raw.as_array()?;
    let mut steps = items
        .iter()
        .map(|x| x.as_f64().filter(|f| f.fract() == 0.0 && *f >= 0.0 && *f < n as f64).map(|f| f as usize))
        .collect::<Option<Vec<usize>>>()?;
    steps.sort_unstable();
    steps.dedup();
    Some(steps)
}

/// An Auth Profile name that exists, or `None` for the project's own profile (TS `profileOrNull`). A missing key is an
/// error, unlike an explicit `null`.
fn profile_or_null(raw: Option<&Value>) -> HttpResult<Option<String>> {
    match raw {
        Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => {
            if !auth_profiles().iter().any(|a| &a.name == name) {
                return Err(bad(format!("No Auth Profile \"{name}\"")));
            }
            Ok(Some(name.clone()))
        }
        _ => Err(bad("The Auth Profile must be a saved profile name or null")),
    }
}

/// The saved Auth Profiles, sorted by name. Each lists the origins its cookies and storage cover; a profile that
/// cannot be read still lists, with no origins (TS `authProfiles`).
fn auth_profiles() -> Vec<AuthProfileInfo> {
    let Ok(entries) = fs::read_dir(user_dir().join("auth")) else {
        return Vec::new();
    };
    let mut out: Vec<AuthProfileInfo> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
            let saved = e.metadata().ok()?.modified().ok()?;
            let mut origins: Vec<String> = Vec::new();
            let mut add = |o: String| {
                if !origins.contains(&o) {
                    origins.push(o);
                }
            };
            if let Some(state) = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                for c in state["cookies"].as_array().into_iter().flatten() {
                    if let Some(d) = c["domain"].as_str().filter(|d| !d.is_empty()) {
                        add(d.strip_prefix('.').unwrap_or(d).to_string());
                    }
                }
                for o in state["origins"].as_array().into_iter().flatten() {
                    if let Some(o) = o["origin"].as_str().filter(|o| !o.is_empty()) {
                        add(o.to_string());
                    }
                }
            }
            Some(AuthProfileInfo { name, saved_at: iso_of(saved), origins })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The `?limit=` of a project detail: how many commits it lists (default 30, at most 500).
fn limit_of(req: &Request) -> HttpResult<usize> {
    match req.query("limit") {
        None => Ok(30),
        Some(raw) => match raw.trim().parse::<f64>() {
            Ok(n) if n.fract() == 0.0 && (1.0..=500.0).contains(&n) => Ok(n as usize),
            _ => Err(bad("\"limit\" must be a whole number from 1 to 500")),
        },
    }
}

/// A project's repository, for git actions: 400 when the folder is not a git repository.
fn git_repo(pid: &str) -> HttpResult<String> {
    let repo = repo_of(pid)?;
    if !git::inside_git(Path::new(&repo)) {
        return Err(bad(format!("{repo} is not a git repository")));
    }
    Ok(repo)
}

/// Git actions move the working tree, so they wait for the project's jobs (which read it) to finish.
fn assert_idle(s: &Studio, pid: &str) -> HttpResult<()> {
    if s.queue.list().iter().any(|j| j.project_id == pid && j.state.is_active()) {
        return Err(HttpError::new(409, "A job is running in this project; git actions wait until it finishes"));
    }
    Ok(())
}

/// Answers a git action with the project's fresh detail, and tells every open view of it.
fn answer_git(s: &Studio, repo: &str, req: &Request) -> HttpResult {
    let detail = project_detail(s.engine.as_ref(), repo, limit_of(req)?)?;
    s.bus.send(&ServerEvent::Project { project: project_summary(repo)? });
    Ok(Response::ok(&detail))
}

/// The Demo summary the list of a project shows, for a Demo just created.
fn new_demo_summary(repo: &str, did: &str) -> HttpResult {
    project_summary(repo)?
        .demos
        .into_iter()
        .find(|d| d.id == did)
        .map(|d| Response::ok(&d))
        .ok_or_else(|| HttpError::new(500, "The new Demo is not listed"))
}

/// A Demo's stored record with nothing set but its identity and state.
fn new_meta(did: &str, pid: &str, title: &str, state: DemoState) -> DemoMeta {
    DemoMeta {
        id: did.to_string(),
        project_id: pid.to_string(),
        title: title.to_string(),
        change: None,
        brief: None,
        made_from: None,
        state,
        updated_at: now(),
        error: None,
        run: None,
        rendered: None,
        timeline: None,
        outputs: None,
        auth_profile: None,
        start_point_set: None,
        rehearsal: None,
    }
}

// ---- projects ----

fn list_projects(_: &Studio, _: &Request) -> HttpResult {
    let mut list = Vec::new();
    for repo in read_registry()?.iter().filter(|r| Path::new(r).exists()) {
        list.push(project_summary(repo)?);
    }
    Ok(Response::ok(&list))
}

fn add_project(s: &Studio, req: &Request) -> HttpResult {
    let repo = resolve(body::str(&req.json_object()?, "path")?).to_string_lossy().into_owned();
    if !Path::new(&repo).is_dir() {
        return Err(bad(format!("{repo} is not a folder")));
    }
    let mut reg = read_registry()?;
    if !reg.contains(&repo) {
        reg.push(repo.clone());
        write_registry(&reg)?;
    }
    s.watcher.watch(&repo);
    Ok(announce_project(s, project_summary(&repo)?))
}

fn project(s: &Studio, req: &Request) -> HttpResult {
    let repo = repo_of(req.param("pid"))?;
    Ok(Response::ok(&project_detail(s.engine.as_ref(), &repo, limit_of(req)?)?))
}

fn remove_project(s: &Studio, req: &Request) -> HttpResult {
    let repo = repo_of(req.param("pid"))?;
    let rest: Vec<String> = read_registry()?.into_iter().filter(|r| *r != repo).collect();
    write_registry(&rest)?;
    s.watcher.unwatch(&repo);
    Ok(Response::ok(&json!({})))
}

fn detect(s: &Studio, req: &Request) -> HttpResult {
    let repo = repo_of(req.param("pid"))?;
    Ok(Response::ok(&s.engine.detect_project(Path::new(&repo))?))
}

fn put_config(s: &Studio, req: &Request) -> HttpResult {
    let repo = repo_of(req.param("pid"))?;
    let cfg = as_project_config(&req.json()?)?;
    write_config(Path::new(&repo), &cfg)?;
    // The watcher would notice too; this answers before its settle delay.
    config_changed(&s.env, &repo)?;
    Ok(Response::ok(&project_summary(&repo)?))
}

// ---- git actions ----

fn git_switch(s: &Studio, req: &Request) -> HttpResult {
    let pid = req.param("pid");
    let repo = git_repo(pid)?;
    let branch = body::str(&req.json_object()?, "branch")?.to_string();
    assert_idle(s, pid)?;
    git::switch_branch(Path::new(&repo), &branch)?;
    // A switched tree may no longer match the Target App's pages: stop it (the next job restarts it).
    s.env.stop_app(&repo);
    answer_git(s, &repo, req)
}

fn git_fetch(s: &Studio, req: &Request) -> HttpResult {
    let pid = req.param("pid");
    let repo = git_repo(pid)?;
    assert_idle(s, pid)?;
    git::fetch_remotes(Path::new(&repo))?;
    answer_git(s, &repo, req)
}

fn git_pull(s: &Studio, req: &Request) -> HttpResult {
    let pid = req.param("pid");
    let repo = git_repo(pid)?;
    assert_idle(s, pid)?;
    git::pull_fast_forward(Path::new(&repo))?;
    s.env.stop_app(&repo);
    answer_git(s, &repo, req)
}

// ---- Demo creation ----

/// Creates a Demo: planned from a Change (`shas`), from the working tree (`uncommitted`), from a Brief, or blank
/// (`title`, written by hand on the Live Page). A planned Demo's Plan job runs in the background.
fn create_demo(s: &Studio, req: &Request) -> HttpResult {
    let pid = req.param("pid").to_string();
    let repo = repo_of(&pid)?;
    let body = req.json_object()?;
    let c = require_config(&repo)?;
    let did = random_hex(6)?;
    let dir = demo_dir(&pid, &did);
    let hint = body::opt_str(&body, "hint")?.map(str::to_owned);
    let repo_path = Path::new(&repo);

    // With a Project Auth Profile, a planned Demo already knows as whom it starts.
    let planned = |title: String, change: Option<StoredChange>, brief: Option<String>, source: PlanSource| -> HttpResult {
        fs::create_dir_all(&dir).map_err(io_err)?;
        let meta = DemoMeta {
            change,
            brief,
            start_point_set: Some(c.auth_profile.is_some()),
            ..new_meta(&did, &pid, &title, DemoState::Planning)
        };
        write_meta(&dir, &meta)?;
        s.queue.enqueue(
            JobKind::Plan,
            &pid,
            &did,
            &format!("Plan {title}"),
            plan_job(DemoRef::new(s.env.clone(), pid.clone(), did.clone(), repo.clone()), source, hint.clone()),
        )?;
        announce(&s.env, &pid, &repo, &dir)?;
        new_demo_summary(&repo, &did)
    };

    if matches!(body.get("uncommitted"), Some(Value::Bool(true))) {
        if !git::inside_git(repo_path) {
            return Err(bad(format!("{repo} is not a git repository")));
        }
        if git::list_uncommitted(s.engine.as_ref(), repo_path)?.is_empty() {
            return Err(bad("Nothing is uncommitted under this project folder"));
        }
        let subject = "Uncommitted changes".to_string();
        let change = StoredChange::Shas { shas: Vec::new(), subject: subject.clone(), uncommitted: Some(true) };
        return planned(subject, Some(change), None, PlanSource::Uncommitted);
    }
    if body.contains_key("brief") {
        let brief = body::str(&body, "brief")?.trim().to_string();
        if brief.is_empty() {
            return Err(bad("Write what the Demo should show"));
        }
        // The planner names the Demo; until then its title is the Brief's opening words.
        let title = if brief.chars().count() > 60 {
            format!("{}…", brief.chars().take(57).collect::<String>().trim_end())
        } else {
            brief.clone()
        };
        return planned(title, None, Some(brief.clone()), PlanSource::Brief(brief));
    }
    if let Some(raw) = body.get("shas") {
        let shas = match raw {
            Value::Array(items) if !items.is_empty() => {
                items.iter().map(|x| x.as_str().map(str::to_owned)).collect::<Option<Vec<String>>>()
            }
            _ => None,
        }
        .ok_or_else(|| bad("\"shas\" must be a non-empty list of commit ids"))?;
        let (shas, subject) = git::resolve_change(s.engine.as_ref(), repo_path, &shas)?;
        let change = StoredChange::Shas { shas: shas.clone(), subject: subject.clone(), uncommitted: None };
        return planned(subject, Some(change), None, PlanSource::Shas(shas));
    }

    if let Some(file) = body.get("import") {
        let (name, text) = import_file(file)?;
        let got = s.engine.import_plan(&name, &text, &c.url).map_err(|e| bad(e.0))?;
        return draft_demo(s, &pid, &repo, &did, got.plan, format!("Imported from {name}"));
    }

    // A Blank Demo: written by hand on the Live Page, no Change and no planner.
    let title = body::str(&body, "title")?.trim().to_string();
    fs::create_dir_all(&dir).map_err(io_err)?;
    save_plan(&dir, &empty_plan(&title))?;
    let meta = DemoMeta { start_point_set: Some(false), ..new_meta(&did, &pid, &title, DemoState::Draft) };
    write_meta(&dir, &meta)?;
    announce(&s.env, &pid, &repo, &dir)?;
    new_demo_summary(&repo, &did)
}

/// A Demo that starts with a Plan nobody planned: one that was imported or taught. It is a draft: its Steps may
/// still need Narration, and none has a Take.
fn draft_demo(s: &Studio, pid: &str, repo: &str, did: &str, plan: Plan, made_from: String) -> HttpResult {
    Ok(Response::ok(&make_draft_demo(s, pid, repo, did, plan, made_from)?))
}

fn make_draft_demo(s: &Studio, pid: &str, repo: &str, did: &str, plan: Plan, made_from: String) -> HttpResult<d2d_api::DemoSummary> {
    let dir = demo_dir(pid, did);
    fs::create_dir_all(&dir).map_err(io_err)?;
    save_plan(&dir, &plan)?;
    let meta = DemoMeta {
        made_from: Some(made_from),
        start_point_set: Some(false),
        ..new_meta(did, pid, &plan.title, DemoState::Draft)
    };
    write_meta(&dir, &meta)?;
    announce(&s.env, pid, repo, &dir)?;
    project_summary(repo)?.demos.into_iter().find(|d| d.id == did).ok_or_else(|| HttpError::new(500, "The new Demo is not listed"))
}

/// The `{name, text}` of a file to Import. Recordings and tests are small; a megabyte is a wrong file.
fn import_file(v: &Value) -> HttpResult<(String, String)> {
    let name = v.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let text = v.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
    if text.trim().is_empty() {
        return Err(bad("Choose a Chrome Recorder export (.json), a Playwright test or a Cypress test"));
    }
    if text.len() > 1_000_000 {
        return Err(bad("That file is too large to be a recording or a test"));
    }
    Ok((if name.is_empty() { "recording".to_string() } else { name }, text))
}

/// What a file would import as, without creating a Demo.
fn import_preview(s: &Studio, req: &Request) -> HttpResult {
    let repo = repo_of(req.param("pid"))?;
    let c = require_config(&repo)?;
    let (name, text) = import_file(&req.json()?)?;
    let got = s.engine.import_plan(&name, &text, &c.url).map_err(|e| bad(e.0))?;
    Ok(Response::ok(&json!({
        "title": got.plan.title,
        "source": got.source,
        "steps": got.plan.steps.len(),
        "notes": got.notes,
    })))
}

// ---- Teach in a browser window ----

/// Opens a browser window on the Target App and watches what the author shows in it.
fn start_teach(s: &Studio, req: &Request) -> HttpResult {
    let pid = req.param("pid").to_string();
    let repo = repo_of(&pid)?;
    let body = req.json_object()?;
    let c = require_config(&repo)?;
    let title = body::str(&body, "title")?.trim().to_string();
    let start_path = body::opt_str(&body, "startPath")?.map(str::trim).filter(|p| !p.is_empty()).unwrap_or("/").to_string();
    if !start_path.starts_with('/') {
        return Err(bad("The start page is a path on the Target App, e.g. /tasks"));
    }
    let talk = matches!(body.get("talk"), Some(Value::Bool(true)));
    let noop: Log = Arc::new(|_: &str| {});
    ensure_app(&s.env, &repo, &c, &noop, &Cancel::new()).map_err(|e| HttpError::new(409, e.0))?;
    let win = s
        .engine
        .open_teach_window(&TeachOptions { repo: Path::new(&repo), config: &c, start_path: &start_path, talk })
        .map_err(|e| HttpError::new(409, e.0))?;
    let teach_id = random_hex(6)?;
    lock(&s.teaching).insert(teach_id.clone(), Teaching { pid, title, talk, win });
    Ok(Response::ok(&json!({ "teachId": teach_id })))
}

fn teach_status(s: &Studio, req: &Request) -> HttpResult {
    let teaching = lock(&s.teaching);
    let t = teaching.get(req.param("teachId")).ok_or_else(|| HttpError::new(404, "That window has already closed"))?;
    let (actions, step, done) = t.win.status();
    Ok(Response::ok(&json!({ "actions": actions, "step": step, "done": done })))
}

/// Stops watching and makes what was taught a Demo.
fn finish_teach(s: &Studio, req: &Request) -> HttpResult {
    let t = lock(&s.teaching)
        .remove(req.param("teachId"))
        .ok_or_else(|| HttpError::new(404, "That window has already closed"))?;
    let repo = repo_of(&t.pid)?;
    let taught = t.win.finish(&t.title).map_err(|e| HttpError::new(409, e.0))?;
    let did = random_hex(6)?;
    let made = if t.talk { "Shown and talked through in a browser window" } else { "Shown in a browser window" };
    let demo = make_draft_demo(s, &t.pid, &repo, &did, taught.plan, made.to_string())?;
    Ok(Response::ok(&json!({ "demo": demo, "notes": taught.notes })))
}

fn cancel_teach(s: &Studio, req: &Request) -> HttpResult {
    if let Some(t) = lock(&s.teaching).remove(req.param("teachId")) {
        t.win.cancel();
    }
    Ok(Response::ok(&json!({})))
}

// ---- Demos ----

fn demo(s: &Studio, req: &Request) -> HttpResult {
    let (pid, dir, _) = demo_of(req.param("did"))?;
    Ok(Response::ok(&demo_detail(&pid, &dir, || s.engine.default_planner())?))
}

fn put_plan(s: &Studio, req: &Request) -> HttpResult {
    let did = req.param("did");
    let (pid, dir, repo) = demo_of(did)?;
    if s.queue.busy(did) {
        return Err(HttpError::new(409, "A job is running for this Demo; edit the Plan when it finishes"));
    }
    let plan = draft_plan(&req.json()?)?;
    save_plan(&dir, &plan)?;
    let mut meta = read_meta(&dir)?;
    meta.title = plan.title.clone();
    meta.updated_at = now();
    // An edit settles a failed job: what the Demo is now follows from its Takes.
    if matches!(meta.state, DemoState::Error) {
        meta.state = DemoState::Draft;
        meta.error = None;
    }
    write_meta(&dir, &meta)?;
    announce(&s.env, &pid, &repo, &dir)?;
    Ok(Response::ok(&demo_detail(&pid, &dir, || s.engine.default_planner())?))
}

fn remove_demo(s: &Studio, req: &Request) -> HttpResult {
    let did = req.param("did");
    let (pid, dir, repo) = demo_of(did)?;
    if s.queue.busy(did) {
        return Err(HttpError::new(409, "A job is running for this Demo"));
    }
    match fs::remove_dir_all(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_err(e)),
    }
    s.bus.send(&ServerEvent::Project { project: project_summary(&repo)? });
    Ok(Response::ok(&json!({ "pid": pid })))
}

/// Films Steps. Without `steps`, every Step without a fresh Take; each Step needs Narration first.
fn record(s: &Studio, req: &Request) -> HttpResult {
    let did = req.param("did").to_string();
    let (pid, dir, repo) = demo_of(&did)?;
    let plan = planned_demo(&dir)?;
    let n = plan.steps.len();
    let body = req.json_object()?;
    let steps = match body.get("steps") {
        None => {
            let stale: Vec<usize> = takes_of(&dir, &plan)?
                .iter()
                .enumerate()
                .filter(|(_, t)| t.state != TakeState::Fresh)
                .map(|(i, _)| i)
                .collect();
            if stale.is_empty() {
                return Err(HttpError::new(409, "Every Step already has a fresh Take; pick the Steps to film again"));
            }
            stale
        }
        Some(raw) => match step_indexes(raw, n) {
            Some(steps) if !steps.is_empty() => steps,
            _ => return Err(bad(format!("\"steps\" must list Step indexes from 0 to {}", n.saturating_sub(1)))),
        },
    };
    let silent: Vec<usize> = steps
        .iter()
        .copied()
        .filter(|&i| plan.steps.get(i).is_none_or(|st| st.narration.trim().is_empty()))
        .collect();
    if !silent.is_empty() {
        let list = silent.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ");
        let one = silent.len() == 1;
        return Err(HttpError::new(
            409,
            format!(
                "{} {list} {} no Narration yet; write or draft it first",
                if one { "Step" } else { "Steps" },
                if one { "has" } else { "have" }
            ),
        ));
    }
    let what = if steps.len() == 1 {
        format!("Step {}", steps[0] + 1)
    } else if steps.len() == n {
        "every Step".to_string()
    } else {
        format!("{} Steps", steps.len())
    };
    let title = read_meta(&dir)?.title;
    let job = s.queue.enqueue(
        JobKind::Record,
        &pid,
        &did,
        &format!("Record {what} of {title}"),
        record_job(DemoRef::new(s.env.clone(), pid.clone(), did.clone(), repo), steps),
    )?;
    Ok(Response::ok(&job))
}

/// Answers the Repair the recording job is waiting on: accept applies the proposal, reject keeps the Step as it was.
fn repair(s: &Studio, req: &Request) -> HttpResult {
    let did = req.param("did").to_string();
    let (pid, dir, _) = demo_of(&did)?;
    let accept = body::boolean(&req.json_object()?, "accept")?;
    let mut meta = read_meta(&dir)?;
    // The decision is checked here, not only in the job: a waiting job exists only while its Demo says so.
    if !s.env.decision_waiting(&did) || !matches!(meta.state, DemoState::NeedsRepairDecision) {
        return Err(HttpError::new(409, "No Repair is waiting for a decision"));
    }
    meta.state = DemoState::Recording;
    if let Some(run) = meta.run.as_mut() {
        run.proposal = None;
    }
    write_meta(&dir, &meta)?;
    s.env.decide(&did, accept);
    Ok(Response::ok(&demo_detail(&pid, &dir, || s.engine.default_planner())?))
}

/// Narrates one Step aloud (the clip Studio plays back). Engine errors other than HTTP ones read as bad requests, as
/// the TS Studio reports them.
fn voice(s: &Studio, req: &Request) -> HttpResult {
    let (_, dir, repo) = demo_of(req.param("did"))?;
    let i = index(req.param("step"), "Step")?;
    voice_clip(&s.env, &repo, &dir, i).map(|c| Response::ok(&c)).map_err(|f: Fail| match f.0.status {
        500 => HttpError::new(400, f.0.message),
        _ => f.0,
    })
}

/// Sets a Demo's Auth Profile (`key` in the body). A Live Page that would sign in differently reopens.
fn put_profile(s: &Studio, req: &Request, key: &str, start_point: bool) -> HttpResult {
    let did = req.param("did").to_string();
    let (pid, dir, repo) = demo_of(&did)?;
    if s.queue.busy(&did) {
        return Err(HttpError::new(409, "A job is running for this Demo"));
    }
    let name = profile_or_null(req.json_object()?.get(key))?;
    let c = require_config(&repo)?;
    let before = effective(&c, &dir)?.session.auth_profile;
    let mut meta = read_meta(&dir)?;
    meta.auth_profile = name;
    if start_point {
        meta.start_point_set = Some(true);
    }
    // Takes keep showing who was signed in when they were filmed; film them again to change it.
    meta.updated_at = now();
    write_meta(&dir, &meta)?;
    let after = effective(&c, &dir)?.session.auth_profile;
    if before != after {
        s.live.close(&did);
    }
    announce(&s.env, &pid, &repo, &dir)?;
    Ok(Response::ok(&demo_detail(&pid, &dir, || s.engine.default_planner())?))
}

fn put_auth_profile(s: &Studio, req: &Request) -> HttpResult {
    put_profile(s, req, "name", false)
}

fn put_start_point(s: &Studio, req: &Request) -> HttpResult {
    put_profile(s, req, "authProfile", true)
}

/// Drafts Narration for the Steps given, or for every Step without any. The planner sees the live page's snapshot.
fn narration(s: &Studio, req: &Request) -> HttpResult {
    let (_, _, repo) = demo_of(req.param("did"))?;
    let did = req.param("did").to_string();
    let body = req.json_object()?;
    let plan = draft_plan(body.get("plan").unwrap_or(&Value::Null))?;
    let n = plan.steps.len();
    let empty: Vec<usize> = plan
        .steps
        .iter()
        .enumerate()
        .filter(|(_, st)| st.narration.trim().is_empty())
        .map(|(i, _)| i)
        .collect();
    let steps = match body.get("steps") {
        None => empty,
        Some(raw) => step_indexes(raw, n).ok_or_else(|| {
            bad(format!("\"steps\" must list Step indexes from 0 to {}", n.saturating_sub(1)))
        })?,
    };
    if steps.is_empty() {
        return Err(bad("Every Step already has Narration"));
    }
    let config = require_config(&repo)?;
    let snapshot = s.live.snapshot(&did);
    let request = NarrationRequest {
        repo: Path::new(&repo),
        config: &config,
        plan: &plan,
        steps: &steps,
        snapshot: snapshot.as_deref(),
    };
    match s.engine.draft_narration(&request, &Cancel::new()) {
        Ok(narrations) => Ok(Response::ok(&json!({ "narrations": narrations }))),
        Err(e) => Err(HttpError::new(
            502,
            format!("The planner could not draft Narration: {}", first_line(&e.0)),
        )),
    }
}

/// A Rewrite: the planner changes the Plan the way the author says. The answer is not saved: the view shows what
/// changed and saves it like any other edit, so it can be undone there.
fn rewrite(s: &Studio, req: &Request) -> HttpResult {
    let did = req.param("did");
    let (_, _, repo) = demo_of(did)?;
    if s.queue.busy(did) {
        return Err(HttpError::new(409, "A job is running for this Demo; change the Plan when it finishes"));
    }
    let body = req.json_object()?;
    let plan = draft_plan(body.get("plan").unwrap_or(&Value::Null))?;
    let say = body::str(&body, "say")?.trim().to_string();
    if plan.steps.is_empty() {
        return Err(bad("This Demo has no Steps to change yet"));
    }
    let config = require_config(&repo)?;
    let noop: Log = Arc::new(|_: &str| {});
    let request = RewriteRequest { repo: Path::new(&repo), config: &config, plan: &plan, say: &say };
    match s.engine.rewrite(&request, &noop, &Cancel::new()) {
        Ok(r) => Ok(Response::ok(&json!({ "plan": r.plan, "changes": r.changes }))),
        Err(e) => Err(HttpError::new(502, format!("The planner could not change the Plan: {}", first_line(&e.0)))),
    }
}

/// Renders the outputs. Needs a fresh Take of every Step.
fn render(s: &Studio, req: &Request) -> HttpResult {
    let did = req.param("did").to_string();
    let (pid, dir, repo) = demo_of(&did)?;
    let plan = planned_demo(&dir)?;
    let state = demo_state(&read_meta(&dir)?, &takes_of(&dir, &plan)?);
    if !matches!(state, DemoState::Recorded | DemoState::Rendered) {
        return Err(HttpError::new(409, "Render needs a fresh Take of every Step; record the missing ones first"));
    }
    let title = read_meta(&dir)?.title;
    let job = s.queue.enqueue(
        JobKind::Render,
        &pid,
        &did,
        &format!("Render {title}"),
        render_job(DemoRef::new(s.env.clone(), pid.clone(), did.clone(), repo)),
    )?;
    Ok(Response::ok(&job))
}

// ---- jobs and events ----

fn jobs(s: &Studio, _: &Request) -> HttpResult {
    Ok(Response::ok(&s.queue.list()))
}

fn cancel_job(s: &Studio, req: &Request) -> HttpResult {
    Ok(Response::ok(&s.queue.cancel(req.param("id"))?))
}

fn events(s: &Studio, _: &Request) -> HttpResult {
    Ok(events_response(s.bus.clone()))
}

// ---- Auth Profiles ----

fn list_profiles(_: &Studio, _: &Request) -> HttpResult {
    Ok(Response::ok(&auth_profiles()))
}

/// Opens a sign-in window on the profile's Target App. The window saves as it closes, so Finish has a profile to
/// report even when the author never presses it.
fn start_login(s: &Studio, req: &Request) -> HttpResult {
    let body = req.json_object()?;
    let name = body::str(&body, "name")?.to_string();
    let url = body::str(&body, "url")?.to_string();
    check_profile_name(&name).map_err(|e| bad(e.0))?;
    let origin = origin_of(&url);
    if !(url.starts_with("http://") || url.starts_with("https://")) || origin.is_none() {
        return Err(bad("\"url\" must be an http(s) URL"));
    }
    // A registered project's Target App may not be running yet: start it, as a Live Page would.
    let noop: Log = Arc::new(|_: &str| {});
    for repo in read_registry()?.iter().filter(|r| Path::new(r).exists()) {
        let Some(c) = read_config(repo).config else { continue };
        if origin_of(&c.url).is_some() && origin_of(&c.url) == origin {
            ensure_app(&s.env, repo, &c, &noop, &Cancel::new()).map_err(|e| HttpError::new(409, e.0))?;
            break;
        }
    }
    let win: Arc<dyn LoginWindow> = Arc::from(s.engine.open_login(&name, &url).map_err(|e| HttpError::new(409, e.0))?);
    let login_id = random_hex(6)?;
    lock(&s.logins).insert(login_id.clone(), Login { name, win: win.clone() });
    std::thread::spawn(move || {
        win.wait_closed();
        let _ = win.save();
    });
    Ok(Response::ok(&json!({ "loginId": login_id })))
}

fn finish_login(s: &Studio, req: &Request) -> HttpResult {
    let login = lock(&s.logins)
        .remove(req.param("loginId"))
        .ok_or_else(|| HttpError::new(404, "That sign-in has already ended"))?;
    login
        .win
        .save()
        .map_err(|e| HttpError::new(500, format!("Saving the Auth Profile failed: {}", e.0)))?;
    let info = auth_profiles()
        .into_iter()
        .find(|a| a.name == login.name)
        .ok_or_else(|| HttpError::new(500, "The Auth Profile was not saved"))?;
    Ok(Response::ok(&info))
}
