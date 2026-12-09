//! Port of `packages/studio/src/api/client.ts`: one request function, one typed function per endpoint.
//!
//! Errors are values (`Failure`), not exceptions: the UI shows `Failure::message` next to the action that failed.

use d2d_api::body::{
    Act, Acted, AddProject, Choose, CopyText, CreateDemo, DraftNarration, GitSwitch, ImportFile, ImportPreview,
    LiveInputBody, LoginStarted, Narrations, Navigate, Point, Record, Replay, Repair, Rewrite, Rewritten,
    SaveLiveAuthProfile, SetAuthProfile, SetStartPoint, StartLogin, StartTeach, Teach, TeachFinished, TeachStarted,
    TeachStatus,
};
use d2d_api::live::{LiveInput, LiveResult, LiveTarget, PickVerb};
use d2d_api::{
    AuthProfileInfo, ClipInfo, DemoDetail, DemoSummary, Job, JobId, LiveInstance, LivePageView, Plan,
    ProjectConfigDTO, ProjectDetail, ProjectSummary,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{RequestInit, Response};

/// What the UI shows for a failed call: the server's `error` text (or a fixed fallback) and any `details` lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub details: Vec<String>,
    /// The HTTP status of a server answer; `None` when the server did not answer or its answer was unreadable.
    pub status: Option<u16>,
}

pub type Res<T> = Result<T, Failure>;

/// Message when the server did not answer at all (fetch rejected).
pub const UNREACHABLE: &str = "The Studio server is not reachable.";
/// Message when a 2xx answer is not the JSON the endpoint promises.
pub const UNREADABLE: &str = "The Studio server sent an unreadable response.";

impl Failure {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), details: Vec::new(), status: None }
    }
}

/// An empty body is `{}`, as in the TS client: a 204-style answer then fails only where a value is required.
/// `None` means the body is not JSON at all.
fn parse_body(text: &str) -> Option<Value> {
    if text.is_empty() {
        return Some(Value::Object(serde_json::Map::new()));
    }
    serde_json::from_str(text).ok()
}

/// The failure for a non-2xx answer: the server's `{error, details?}` when present, else the status line.
/// Non-string `details` entries are dropped, as in the TS client.
fn failure_for_status(status: u16, status_text: &str, data: Option<&Value>) -> Failure {
    if let Some(obj) = data.and_then(Value::as_object) {
        if let Some(message) = obj.get("error").and_then(Value::as_str) {
            let details = obj
                .get("details")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|d| d.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            return Failure { message: message.to_owned(), details, status: Some(status) };
        }
    }
    let fallback = if status_text.is_empty() {
        format!("Request failed ({status}).")
    } else {
        status_text.to_owned()
    };
    Failure { message: fallback, details: Vec::new(), status: Some(status) }
}

/// Turn one HTTP answer into the endpoint's value or a `Failure`. Pure: the transport only supplies the parts.
pub fn decode<T: DeserializeOwned>(ok: bool, status: u16, status_text: &str, text: &str) -> Res<T> {
    let data = parse_body(text);
    if !ok {
        return Err(failure_for_status(status, status_text, data.as_ref()));
    }
    let value = data.ok_or_else(|| Failure::new(UNREADABLE))?;
    serde_json::from_value(value).map_err(|_| Failure::new(UNREADABLE))
}

struct Raw {
    ok: bool,
    status: u16,
    status_text: String,
    text: String,
}

/// One fetch. A rejected fetch (no server) is `UNREACHABLE`; the body is read as text so `decode` owns the parsing.
async fn fetch_raw(method: &str, url: &str, body: Option<String>) -> Res<Raw> {
    let init = RequestInit::new();
    init.set_method(method);
    if let Some(body) = &body {
        init.set_body(&JsValue::from_str(body));
        let headers = js_sys::Object::new();
        js_sys::Reflect::set(&headers, &"content-type".into(), &"application/json".into())
            .map_err(|_| Failure::new(UNREACHABLE))?;
        init.set_headers(&headers);
    }
    let window = web_sys::window().ok_or_else(|| Failure::new(UNREACHABLE))?;
    let response: Response = JsFuture::from(window.fetch_with_str_and_init(url, &init))
        .await
        .map_err(|_| Failure::new(UNREACHABLE))?
        .dyn_into()
        .map_err(|_| Failure::new(UNREACHABLE))?;
    let text = JsFuture::from(response.text().map_err(|_| Failure::new(UNREACHABLE))?)
        .await
        .map_err(|_| Failure::new(UNREACHABLE))?
        .as_string()
        .unwrap_or_default();
    Ok(Raw { ok: response.ok(), status: response.status(), status_text: response.status_text(), text })
}

async fn send<T: DeserializeOwned>(method: &str, url: &str, body: Option<String>) -> Res<T> {
    let raw = fetch_raw(method, url, body).await?;
    decode(raw.ok, raw.status, &raw.status_text, &raw.text)
}

fn json_body<B: Serialize>(body: &B) -> Res<String> {
    serde_json::to_string(body).map_err(|_| Failure::new("The request could not be encoded."))
}

async fn get<T: DeserializeOwned>(url: &str) -> Res<T> {
    send("GET", url, None).await
}

async fn post<T: DeserializeOwned>(url: &str) -> Res<T> {
    send("POST", url, None).await
}

async fn post_json<B: Serialize, T: DeserializeOwned>(url: &str, body: &B) -> Res<T> {
    send("POST", url, Some(json_body(body)?)).await
}

async fn put_json<B: Serialize, T: DeserializeOwned>(url: &str, body: &B) -> Res<T> {
    send("PUT", url, Some(json_body(body)?)).await
}

async fn delete<T: DeserializeOwned>(url: &str) -> Res<T> {
    send("DELETE", url, None).await
}

fn steps_or_none(steps: Option<&[u32]>) -> Option<Vec<u32>> {
    steps.map(<[u32]>::to_vec)
}

// The endpoint functions below mirror the `api` object in client.ts one-for-one, same URLs and bodies.
// Ids go into the URL unescaped, as in the TS client (they are server-generated tokens).

pub async fn projects() -> Res<Vec<ProjectSummary>> {
    get("/api/projects").await
}

pub async fn add_project(path: &str) -> Res<ProjectSummary> {
    post_json("/api/projects", &AddProject { path: path.to_owned() }).await
}

pub async fn project(pid: &str) -> Res<ProjectDetail> {
    get(&format!("/api/projects/{pid}")).await
}

pub async fn remove_project(pid: &str) -> Res<Value> {
    delete(&format!("/api/projects/{pid}")).await
}

pub async fn detect_config(pid: &str) -> Res<ProjectConfigDTO> {
    post(&format!("/api/projects/{pid}/detect")).await
}

pub async fn save_config(pid: &str, config: &ProjectConfigDTO) -> Res<ProjectSummary> {
    put_json(&format!("/api/projects/{pid}/config"), config).await
}

/// Plan a Demo from commits. The hint is omitted from the body when absent, as the server expects.
pub async fn plan_demo(pid: &str, shas: &[String], hint: Option<&str>) -> Res<DemoSummary> {
    let body = CreateDemo::Shas { shas: shas.to_vec(), hint: hint.map(str::to_owned) };
    post_json(&format!("/api/projects/{pid}/demos"), &body).await
}

pub async fn plan_uncommitted(pid: &str, hint: Option<&str>) -> Res<DemoSummary> {
    let body = CreateDemo::Uncommitted { uncommitted: true, hint: hint.map(str::to_owned) };
    post_json(&format!("/api/projects/{pid}/demos"), &body).await
}

pub async fn plan_brief(pid: &str, brief: &str) -> Res<DemoSummary> {
    post_json(&format!("/api/projects/{pid}/demos"), &CreateDemo::Brief { brief: brief.to_owned() }).await
}

pub async fn create_blank_demo(pid: &str, title: &str) -> Res<DemoSummary> {
    post_json(&format!("/api/projects/{pid}/demos"), &CreateDemo::Blank { title: title.to_owned() }).await
}

/// What a recording or a test would import as; creates nothing.
pub async fn import_preview(pid: &str, file: &ImportFile) -> Res<ImportPreview> {
    post_json(&format!("/api/projects/{pid}/import"), file).await
}

pub async fn import_demo(pid: &str, file: &ImportFile) -> Res<DemoSummary> {
    post_json(&format!("/api/projects/{pid}/demos"), &CreateDemo::Import { import: file.clone() }).await
}

/// Opens a browser window on the Target App and watches what the author shows in it.
pub async fn start_teach(pid: &str, title: &str, start_path: &str, talk: bool) -> Res<TeachStarted> {
    let start_path = Some(start_path.trim().to_owned()).filter(|p| !p.is_empty());
    post_json(&format!("/api/projects/{pid}/teach"), &StartTeach { title: title.to_owned(), start_path, talk }).await
}

pub async fn teach_status(teach_id: &str) -> Res<TeachStatus> {
    get(&format!("/api/teach/{teach_id}")).await
}

pub async fn finish_teach(teach_id: &str) -> Res<TeachFinished> {
    post(&format!("/api/teach/{teach_id}/finish")).await
}

pub async fn cancel_teach(teach_id: &str) -> Res<Value> {
    delete(&format!("/api/teach/{teach_id}")).await
}

/// A Rewrite: the Plan changed the way `say` asks. The caller writes it into the editor, which saves it.
pub async fn rewrite_plan(did: &str, plan: &Plan, say: &str) -> Res<Rewritten> {
    post_json(&format!("/api/demos/{did}/rewrite"), &Rewrite { plan: plan.clone(), say: say.to_owned() }).await
}

pub async fn git_switch(pid: &str, branch: &str) -> Res<ProjectDetail> {
    post_json(&format!("/api/projects/{pid}/git/switch"), &GitSwitch { branch: branch.to_owned() }).await
}

pub async fn git_fetch(pid: &str) -> Res<ProjectDetail> {
    post(&format!("/api/projects/{pid}/git/fetch")).await
}

pub async fn git_pull(pid: &str) -> Res<ProjectDetail> {
    post(&format!("/api/projects/{pid}/git/pull")).await
}

pub async fn demo(did: &str) -> Res<DemoDetail> {
    get(&format!("/api/demos/{did}")).await
}

pub async fn save_plan(did: &str, plan: &Plan) -> Res<DemoDetail> {
    put_json(&format!("/api/demos/{did}/plan"), plan).await
}

pub async fn set_auth_profile(did: &str, name: Option<&str>) -> Res<DemoDetail> {
    let body = SetAuthProfile { name: name.map(str::to_owned) };
    put_json(&format!("/api/demos/{did}/auth-profile"), &body).await
}

pub async fn set_start_point(did: &str, auth_profile: Option<&str>) -> Res<DemoDetail> {
    let body = SetStartPoint { auth_profile: auth_profile.map(str::to_owned) };
    put_json(&format!("/api/demos/{did}/start-point"), &body).await
}

/// One planner-written line per Step (all Steps when `steps` is `None`); the caller writes them into the Plan.
pub async fn draft_narration(did: &str, plan: &Plan, steps: Option<&[u32]>) -> Res<Narrations> {
    let body = DraftNarration { plan: plan.clone(), steps: steps_or_none(steps) };
    post_json(&format!("/api/demos/{did}/narration"), &body).await
}

pub async fn remove_demo(did: &str) -> Res<Value> {
    delete(&format!("/api/demos/{did}")).await
}

/// Film these Steps (default: every Step without a fresh Take).
pub async fn record(did: &str, steps: Option<&[u32]>) -> Res<Job> {
    post_json(&format!("/api/demos/{did}/record"), &Record { steps: steps_or_none(steps) }).await
}

pub async fn decide_repair(did: &str, accept: bool) -> Res<DemoDetail> {
    post_json(&format!("/api/demos/{did}/repair"), &Repair { accept }).await
}

pub async fn synthesize_voice(did: &str, step: u32) -> Res<ClipInfo> {
    post(&format!("/api/demos/{did}/voice/{step}")).await
}

pub async fn render(did: &str) -> Res<Job> {
    post(&format!("/api/demos/{did}/render")).await
}

pub async fn live_list() -> Res<Vec<LiveInstance>> {
    get("/api/live").await
}

pub async fn open_live(did: &str) -> Res<LivePageView> {
    post(&format!("/api/live/{did}")).await
}

pub async fn close_live(did: &str) -> Res<Value> {
    delete(&format!("/api/live/{did}")).await
}

pub async fn live_input(did: &str, events: Vec<LiveInput>) -> Res<LiveResult> {
    post_json(&format!("/api/live/{did}/input"), &LiveInputBody { events }).await
}

pub async fn live_choose(did: &str, value: &str) -> Res<LiveResult> {
    post_json(&format!("/api/live/{did}/choose"), &Choose { value: value.to_owned() }).await
}

pub async fn live_navigate(did: &str, to: &str) -> Res<LiveResult> {
    post_json(&format!("/api/live/{did}/navigate"), &Navigate { to: to.to_owned() }).await
}

pub async fn live_teach(did: &str, on: bool) -> Res<LiveResult> {
    post_json(&format!("/api/live/{did}/teach"), &Teach { on }).await
}

/// `None` when nothing is under the pointer.
pub async fn live_hover(did: &str, x: f64, y: f64) -> Res<Option<LiveTarget>> {
    post_json(&format!("/api/live/{did}/hover"), &Point { x, y }).await
}

pub async fn live_pick(did: &str, x: f64, y: f64) -> Res<LiveTarget> {
    post_json(&format!("/api/live/{did}/pick"), &Point { x, y }).await
}

pub async fn live_copy(did: &str) -> Res<CopyText> {
    post(&format!("/api/live/{did}/copy")).await
}

pub async fn live_act(did: &str, verb: PickVerb, value: Option<&str>, to: Option<Point>) -> Res<Acted> {
    let body = Act { verb, value: value.map(str::to_owned), to };
    post_json(&format!("/api/live/{did}/act"), &body).await
}

pub async fn live_replay(did: &str, plan: &Plan, step: i32, action: u32) -> Res<LivePageView> {
    let body = Replay { plan: plan.clone(), step, action };
    post_json(&format!("/api/live/{did}/replay"), &body).await
}

pub async fn save_live_auth_profile(did: &str, name: &str) -> Res<DemoDetail> {
    post_json(&format!("/api/live/{did}/auth-profile"), &SaveLiveAuthProfile { name: name.to_owned() }).await
}

pub async fn jobs() -> Res<Vec<Job>> {
    get("/api/jobs").await
}

pub async fn cancel_job(id: &JobId) -> Res<Job> {
    post(&format!("/api/jobs/{id}/cancel")).await
}

pub async fn auth_profiles() -> Res<Vec<AuthProfileInfo>> {
    get("/api/auth-profiles").await
}

pub async fn start_login(name: &str, url: &str) -> Res<LoginStarted> {
    let body = StartLogin { name: name.to_owned(), url: url.to_owned() };
    post_json("/api/auth-profiles", &body).await
}

pub async fn finish_login(login_id: &str) -> Res<AuthProfileInfo> {
    post(&format!("/api/auth-logins/{login_id}/finish")).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_body_becomes_message_and_string_details() {
        let body = r#"{"error":"Nope","details":["a",3,"b"]}"#;
        let err = decode::<Value>(false, 400, "Bad Request", body).expect_err("non-2xx must fail");
        assert_eq!(err, Failure { message: "Nope".into(), details: vec!["a".into(), "b".into()], status: Some(400) });
    }

    #[test]
    fn non_api_error_falls_back_to_status_text_or_code() {
        let err = decode::<Value>(false, 500, "Internal Server Error", "<html>").expect_err("fails");
        assert_eq!(err.message, "Internal Server Error");
        let err = decode::<Value>(false, 502, "", "").expect_err("fails");
        assert_eq!(err.message, "Request failed (502).");
        assert!(err.details.is_empty());
    }

    #[test]
    fn error_field_must_be_a_string() {
        let err = decode::<Value>(false, 409, "Conflict", r#"{"error":5}"#).expect_err("fails");
        assert_eq!(err.message, "Conflict");
    }

    #[test]
    fn unparseable_success_body_is_unreadable() {
        let err = decode::<Value>(true, 200, "OK", "not json").expect_err("fails");
        assert_eq!(err.message, UNREADABLE);
    }

    #[test]
    fn empty_success_body_is_an_empty_object() {
        let value: Value = decode(true, 204, "No Content", "").expect("empty body is {}");
        assert_eq!(value, serde_json::json!({}));
        let err = decode::<Vec<u32>>(true, 200, "OK", "").expect_err("{} is not a list");
        assert_eq!(err.message, UNREADABLE);
    }

    #[test]
    fn success_body_is_parsed_into_the_requested_type() {
        let list: Vec<u32> = decode(true, 200, "OK", "[1,2]").expect("parses");
        assert_eq!(list, vec![1, 2]);
    }

    #[test]
    fn unreachable_message_matches_ts() {
        assert_eq!(UNREACHABLE, "The Studio server is not reachable.");
    }
}
