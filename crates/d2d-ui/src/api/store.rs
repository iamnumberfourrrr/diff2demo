//! Port of `packages/studio/src/api/store.ts`: the one place the UI's server state lives.
//!
//! `State` holds plain data and its reducers are pure methods, so they are host-tested. `commit` publishes a new
//! `State` through one reactive signal; loaders and the SSE stream are the only effects.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use d2d_api::{
    DemoDetail, DemoId, DemoSummary, Job, JobId, LivePageView, ProjectDetail, ProjectId, ProjectSummary, ServerEvent,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen_futures::spawn_local;
use web_sys::{EventSource, MessageEvent};

use crate::api::client::{self, Failure, Res};
use crate::rt::Signal;
use crate::support::open_demos;

/// A Job keeps only its last lines: the Studio shows a tail, and an unbounded log would grow with every render.
pub const LOG_LIMIT: usize = 200;

/// The stream state the top bar and the reconnect banner read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Connecting,
    Live,
    Reconnecting,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub projects: Option<Vec<ProjectSummary>>,
    pub projects_error: Option<Failure>,
    pub project_details: BTreeMap<ProjectId, ProjectDetail>,
    pub project_errors: BTreeMap<ProjectId, Failure>,
    pub demos: BTreeMap<DemoId, DemoDetail>,
    pub demo_errors: BTreeMap<DemoId, Failure>,
    pub jobs: Option<Vec<Job>>,
    pub jobs_error: Option<Failure>,
    pub connection: Connection,
    /// The Live Page of each Demo that has one, as last reported.
    pub lives: BTreeMap<DemoId, LivePageView>,
}

impl State {
    /// Mirror a Demo's summary into its project's list: replace in place when known, else prepend (newest first).
    /// Does nothing until the project list has loaded, as in the TS store.
    fn upsert_demo_summary(&mut self, summary: DemoSummary) {
        let Some(projects) = self.projects.as_mut() else { return };
        let Some(project) = projects.iter_mut().find(|p| p.id == summary.project_id) else { return };
        match project.demos.iter().position(|d| d.id == summary.id) {
            Some(i) => project.demos[i] = summary,
            None => project.demos.insert(0, summary),
        }
    }

    pub fn put_project(&mut self, project: ProjectSummary) {
        let list = self.projects.get_or_insert_with(Vec::new);
        match list.iter().position(|p| p.id == project.id) {
            Some(i) => list[i] = project,
            None => list.push(project),
        }
    }

    pub fn drop_project(&mut self, pid: &str) {
        let Some(list) = self.projects.as_mut() else { return };
        list.retain(|p| p.id != pid);
        self.project_details.remove(pid);
    }

    pub fn put_demo(&mut self, demo: DemoDetail) {
        let summary = demo.summary.clone();
        self.demo_errors.remove(&summary.id);
        self.demos.insert(summary.id.clone(), demo);
        self.upsert_demo_summary(summary);
    }

    pub fn drop_demo(&mut self, did: &str) {
        if let Some(list) = self.projects.as_mut() {
            for project in list.iter_mut() {
                project.demos.retain(|d| d.id != did);
            }
        }
        self.demos.remove(did);
    }

    pub fn put_live(&mut self, live: LivePageView) {
        self.lives.insert(live.demo_id.clone(), live);
    }

    /// Replace the Job with the same id and keep the list newest first. Ids are unique, so the sort is stable
    /// with the incoming Job placed first, as in the TS store.
    pub fn put_job(&mut self, job: Job) {
        let others = self.jobs.take().unwrap_or_default();
        let mut jobs = Vec::with_capacity(others.len() + 1);
        jobs.push(job.clone());
        jobs.extend(others.into_iter().filter(|j| j.id != job.id));
        jobs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        self.jobs = Some(jobs);
    }

    /// Append a log line to a Job, keeping the last `LOG_LIMIT`. Ignored until jobs have loaded.
    fn append_log(&mut self, job_id: &str, line: &str) {
        let Some(jobs) = self.jobs.as_mut() else { return };
        for job in jobs.iter_mut().filter(|j| j.id == job_id) {
            job.log.push(line.to_owned());
            let excess = job.log.len().saturating_sub(LOG_LIMIT);
            job.log.drain(..excess);
        }
    }

    pub fn put_project_detail(&mut self, pid: &str, detail: ProjectDetail) {
        self.project_errors.remove(pid);
        self.project_details.insert(pid.to_owned(), detail);
    }

    /// The Demo's title for tabs and rows: its loaded detail, else its entry in the project list.
    pub fn demo_title(&self, did: &str) -> String {
        if let Some(demo) = self.demos.get(did) {
            return demo.summary.title.clone();
        }
        self.demo_project(did)
            .and_then(|p| p.demos.iter().find(|d| d.id == did))
            .map_or_else(|| "Demo".to_owned(), |d| d.title.clone())
    }

    /// The project a Demo belongs to: by its loaded detail, else by which listed project holds it.
    pub fn demo_project(&self, did: &str) -> Option<&ProjectSummary> {
        let projects = self.projects.as_ref()?;
        match self.demos.get(did) {
            Some(demo) => projects.iter().find(|p| p.id == demo.summary.project_id),
            None => projects.iter().find(|p| p.demos.iter().any(|d| d.id == did)),
        }
    }
}

thread_local! {
    static STATE: Signal<State> = Signal::new(State::default());
}

fn state() -> Signal<State> {
    STATE.with(Clone::clone)
}

/// Apply one reducer and notify every reader. Each reducer commits once, as each TS `commit` did.
fn commit(f: impl FnOnce(&mut State)) {
    state().update(f);
}

/// Read the store inside a reactive scope; the reader re-runs when anything commits.
pub fn with_state<R>(f: impl FnOnce(&State) -> R) -> R {
    state().with(f)
}

pub fn put_project(project: ProjectSummary) {
    commit(|s| s.put_project(project));
}

pub fn drop_project(pid: &str) {
    commit(|s| s.drop_project(pid));
}

pub fn put_demo(demo: DemoDetail) {
    commit(|s| s.put_demo(demo));
}

/// Forget a Demo and its open-tab entry; the server side (closing the Live Page) is the caller's job.
pub fn drop_demo(did: &str) {
    commit(|s| s.drop_demo(did));
    open_demos::close(did);
}

pub fn put_live(live: LivePageView) {
    commit(|s| s.put_live(live));
}

pub fn put_job(job: Job) {
    commit(|s| s.put_job(job));
}

/// Store a project's fresh detail, e.g. the answer to a git action.
pub fn put_project_detail(pid: &str, detail: ProjectDetail) {
    commit(|s| s.put_project_detail(pid, detail));
}

fn append_log(job_id: &JobId, line: &str) {
    commit(|s| s.append_log(job_id, line));
}

pub async fn load_projects() {
    match client::projects().await {
        Ok(projects) => commit(|s| {
            s.projects = Some(projects);
            s.projects_error = None;
        }),
        Err(e) => commit(|s| s.projects_error = Some(e)),
    }
}

pub async fn load_project(pid: &str) {
    match client::project(pid).await {
        Ok(detail) => put_project_detail(pid, detail),
        Err(e) => commit(|s| {
            s.project_errors.insert(pid.to_owned(), e);
        }),
    }
}

async fn load_jobs() {
    match client::jobs().await {
        Ok(jobs) => commit(|s| {
            s.jobs = Some(jobs);
            s.jobs_error = None;
        }),
        Err(e) => commit(|s| s.jobs_error = Some(e)),
    }
}

pub async fn load_demo(did: &str) {
    match client::demo(did).await {
        Ok(demo) => put_demo(demo),
        Err(e) => commit(|s| {
            s.demo_errors.insert(did.to_owned(), e);
        }),
    }
}

/// Fetch a Demo after a mutation whose response is not the Demo itself. Errors go to the caller.
pub async fn refresh_demo(did: &str) -> Res<()> {
    put_demo(client::demo(did).await?);
    Ok(())
}

/// Reload everything the UI shows; used on first connect and after the stream drops.
fn resync() {
    spawn_local(load_projects());
    spawn_local(load_jobs());
    let (pids, dids) = with_state(|s| {
        (
            s.project_details.keys().cloned().collect::<Vec<_>>(),
            s.demos.keys().cloned().collect::<Vec<_>>(),
        )
    });
    for pid in pids {
        spawn_local(async move { load_project(&pid).await });
    }
    for did in dids {
        spawn_local(async move { load_demo(&did).await });
    }
}

/// Parse one SSE `data:` line. Unknown or malformed events are ignored, so one bad line cannot stop the stream.
fn parse_event(text: &str) -> Option<ServerEvent> {
    serde_json::from_str(text).ok()
}

fn apply(event: ServerEvent) {
    match event {
        ServerEvent::Job { job } => put_job(job),
        ServerEvent::Demo { demo } => put_demo(*demo),
        ServerEvent::Project { project } => put_project(project),
        ServerEvent::Log { job_id, line } => append_log(&job_id, &line),
        ServerEvent::Live { live } => put_live(live),
    }
}

/// The open stream and the closures that serve it. Dropping this frees the closures; `close` stops callbacks first.
struct Stream {
    source: EventSource,
    _open: Closure<dyn FnMut()>,
    _error: Closure<dyn FnMut()>,
    _message: Closure<dyn FnMut(MessageEvent)>,
}

thread_local! {
    static STREAM: RefCell<Option<Stream>> = const { RefCell::new(None) };
    static USERS: Cell<usize> = const { Cell::new(0) };
    /// True after an error until the next open; that open reloads everything the stream may have missed.
    static DROPPED: Cell<bool> = const { Cell::new(false) };
}

fn connect() {
    let source = match EventSource::new("/api/events") {
        Ok(source) => source,
        Err(_) => {
            DROPPED.with(|d| d.set(true));
            commit(|s| s.connection = Connection::Reconnecting);
            return;
        }
    };
    resync();
    let open = Closure::<dyn FnMut()>::new(|| {
        commit(|s| s.connection = Connection::Live);
        if DROPPED.with(|d| d.replace(false)) {
            resync();
        }
    });
    let error = Closure::<dyn FnMut()>::new(|| {
        DROPPED.with(|d| d.set(true));
        commit(|s| s.connection = Connection::Reconnecting);
    });
    let message = Closure::<dyn FnMut(MessageEvent)>::new(|event: MessageEvent| {
        if let Some(event) = event.data().as_string().as_deref().and_then(parse_event) {
            apply(event);
        }
    });
    source.set_onopen(Some(open.as_ref().unchecked_ref()));
    source.set_onerror(Some(error.as_ref().unchecked_ref()));
    source.set_onmessage(Some(message.as_ref().unchecked_ref()));
    let stream = Stream { source, _open: open, _error: error, _message: message };
    STREAM.with(|cell| *cell.borrow_mut() = Some(stream));
}

/// Register one consumer of the live event stream. The stream opens with the first consumer; pair every call with
/// `release_live` (the TS `startLive` returned its stop function; Rust callers call this pair from an effect cleanup).
pub fn acquire_live() {
    USERS.with(|u| u.set(u.get() + 1));
    if STREAM.with(|cell| cell.borrow().is_none()) {
        connect();
    }
}

/// Drop one consumer; the stream closes when the last one leaves.
pub fn release_live() {
    let remaining = USERS.with(|u| {
        let n = u.get().saturating_sub(1);
        u.set(n);
        n
    });
    if remaining == 0 {
        let stream = STREAM.with(|cell| cell.borrow_mut().take());
        if let Some(stream) = stream {
            stream.source.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn job(id: &str, created: &str, log: &[&str]) -> Job {
        serde_json::from_value(json!({
            "id": id,
            "kind": "render",
            "projectId": "p1",
            "demoId": "d1",
            "label": "Render",
            "state": "running",
            "createdAt": created,
            "log": log,
        }))
        .expect("sample job parses")
    }

    fn project(id: &str, demos: serde_json::Value) -> ProjectSummary {
        serde_json::from_value(json!({
            "id": id,
            "name": id,
            "path": "/tmp/x",
            "isGit": true,
            "config": null,
            "demos": demos,
        }))
        .expect("sample project parses")
    }

    fn demo_summary(id: &str, project_id: &str, title: &str) -> DemoSummary {
        serde_json::from_value(json!({
            "id": id,
            "projectId": project_id,
            "title": title,
            "state": "draft",
            "updatedAt": "2026-01-01T00:00:00.000Z",
            "steps": 2,
        }))
        .expect("sample summary parses")
    }

    #[test]
    fn put_job_replaces_by_id_and_sorts_newest_first() {
        let mut s = State::default();
        s.put_job(job("a", "2026-01-01T00:00:00.000Z", &[]));
        s.put_job(job("b", "2026-01-03T00:00:00.000Z", &[]));
        s.put_job(job("c", "2026-01-02T00:00:00.000Z", &[]));
        s.put_job(job("a", "2026-01-01T00:00:00.000Z", &["x"]));
        let ids: Vec<&str> = s.jobs.as_ref().expect("loaded").iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
        assert_eq!(s.jobs.as_ref().expect("loaded")[2].log, ["x"]);
    }

    #[test]
    fn append_log_keeps_only_the_last_lines() {
        let mut s = State::default();
        s.put_job(job("a", "2026-01-01T00:00:00.000Z", &[]));
        for i in 0..(LOG_LIMIT + 5) {
            s.append_log("a", &format!("line {i}"));
        }
        let log = &s.jobs.as_ref().expect("loaded")[0].log;
        assert_eq!(log.len(), LOG_LIMIT);
        assert_eq!(log[0], "line 5");
        assert_eq!(log[LOG_LIMIT - 1], format!("line {}", LOG_LIMIT + 4));
    }

    #[test]
    fn append_log_is_ignored_before_jobs_load_and_for_unknown_jobs() {
        let mut s = State::default();
        s.append_log("a", "early");
        assert!(s.jobs.is_none());
        s.put_job(job("a", "2026-01-01T00:00:00.000Z", &[]));
        s.append_log("zzz", "other");
        assert!(s.jobs.as_ref().expect("loaded")[0].log.is_empty());
    }

    #[test]
    fn put_project_appends_new_and_replaces_known() {
        let mut s = State::default();
        s.put_project(project("p1", json!([])));
        s.put_project(project("p2", json!([])));
        s.put_project(project("p1", json!([{"id":"d1","projectId":"p1","title":"T","state":"draft","updatedAt":"x","steps":0}])));
        let list = s.projects.as_ref().expect("loaded");
        assert_eq!(list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p1", "p2"]);
        assert_eq!(list[0].demos.len(), 1);
    }

    #[test]
    fn upsert_demo_summary_prepends_then_replaces_in_place() {
        let mut s = State::default();
        s.put_project(project("p1", json!([{"id":"old","projectId":"p1","title":"Old","state":"draft","updatedAt":"x","steps":0}])));
        s.upsert_demo_summary(demo_summary("new", "p1", "New"));
        s.upsert_demo_summary(demo_summary("old", "p1", "Renamed"));
        let demos = &s.projects.as_ref().expect("loaded")[0].demos;
        assert_eq!(demos.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["new", "old"]);
        assert_eq!(demos[1].title, "Renamed");
    }

    #[test]
    fn upsert_demo_summary_waits_for_the_project_list() {
        let mut s = State::default();
        s.upsert_demo_summary(demo_summary("d", "p1", "T"));
        assert!(s.projects.is_none());
    }

    #[test]
    fn drop_project_removes_summary_and_detail() {
        let mut s = State::default();
        s.put_project(project("p1", json!([])));
        s.put_project(project("p2", json!([])));
        s.drop_project("p1");
        let list = s.projects.as_ref().expect("loaded");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "p2");
    }

    #[test]
    fn drop_project_before_load_changes_nothing() {
        let mut s = State::default();
        s.drop_project("p1");
        assert!(s.projects.is_none());
    }

    #[test]
    fn parse_event_reads_known_events_and_ignores_the_rest() {
        let log = parse_event(r#"{"type":"log","jobId":"j1","line":"hi"}"#);
        assert!(matches!(log, Some(ServerEvent::Log { ref line, .. }) if line == "hi"));
        assert!(parse_event(r#"{"type":"unknown"}"#).is_none());
        assert!(parse_event("not json").is_none());
        assert!(parse_event(r#"{"no":"type"}"#).is_none());
    }

    #[test]
    fn demo_title_and_project_come_from_the_project_list() {
        let mut s = State::default();
        let demos = serde_json::to_value(vec![demo_summary("d1", "p1", "Login flow")]).expect("serializes");
        s.put_project(project("p1", demos));
        assert_eq!(s.demo_title("d1"), "Login flow");
        assert_eq!(s.demo_project("d1").map(|p| p.id.as_str()), Some("p1"));
        assert_eq!(s.demo_title("missing"), "Demo");
        assert!(s.demo_project("missing").is_none());
    }
}
