//! Studio storage under `<user dir>/studio` (ADR 0007), a port of `store.ts`: the project registry, each Demo's
//! directory (`demo.json`, `plan.json`, `takes/`, `clips/`, `out/`), the DTO mapping for the API, and the check of a
//! config body. Every path and file name here is also read by the TypeScript Studio, so the layout must not change.

use std::fs;
use std::path::{Component, Path, PathBuf};

use d2d_api::{
    ChangeRef, ChangeInfo, ClipInfo, DemoDetail, DemoId, DemoMedia, DemoState, DemoSettings, DemoSummary,
    GitState, OutputFile, OutputKind, ProjectDetail, ProjectId, ProjectSummary, RecordRunView, TakeView, TimelineEntry,
    ViewportDTO,
};
use d2d_api::Plan;
use d2d_types::config::{self, BrowserConfig, PlannerConfig, ProjectConfig, DEFAULT_VIEWPORT};
use d2d_types::plan::validate_plan;
use d2d_types::user::user_dir;
use d2d_types::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::Engine;
use crate::git;
use crate::takes::{take_statuses, load_takes, takes_signature, TakeState, TakeStatus};
use crate::util::{encode_component, now, read_json, write_json, Fail};

/// What a Demo keeps about its Change. Demos planned from one commit stored `{sha, subject}`; a Change is a list of
/// commits, so those read as `{shas: [sha]}` (see `change_ref`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum StoredChange {
    Shas {
        shas: Vec<String>,
        subject: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uncommitted: Option<bool>,
    },
    One {
        sha: String,
        subject: String,
    },
}

/// The stored `demo.json`. Field names are the TypeScript ones; unknown fields (legacy ones) are dropped on rewrite.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DemoMeta {
    pub id: DemoId,
    pub project_id: ProjectId,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<StoredChange>,
    /// The Brief it was planned from, when there was no Change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
    /// How it was made when not planned: "Imported from tour.spec.ts", "Shown in a browser window".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_from: Option<String>,
    pub state: DemoState,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The current (or last) recording run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RecordRunView>,
    /// Which Takes the outputs in out/ were made from (see `takes_signature`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rendered: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<Vec<TimelineEntry>>,
    /// File names in out/ from the last render.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<String>>,
    /// Auth Profile for this Demo, overriding the project config's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_profile: Option<String>,
    /// False until the author confirms the Start Point. Absent on Demos made before Start Points existed: they count as set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_point_set: Option<bool>,
    /// Rehearsal, removed by ADR 0008. Read only to find and clear leftovers; never written.
    #[serde(default, skip_serializing)]
    pub rehearsal: Option<Value>,
}

/// A Narration clip's record (`clips/step-NN.json`), written by the pipelines and read back by the Studio.
#[derive(Serialize, Deserialize)]
pub struct ClipFile {
    #[serde(default)]
    pub file: String,
    pub duration: f64,
    pub narration: String,
}

/// Where the Studio keeps its state.
pub fn studio_dir() -> PathBuf {
    user_dir().join("studio")
}

pub fn narration_cache_dir() -> PathBuf {
    studio_dir().join("cache").join("narration")
}

/// `/media/<path under studio_dir>`, each component percent-encoded (the UI fetches these URLs as they are).
pub fn media_url(file: &Path) -> String {
    let base = studio_dir();
    let rel = file.strip_prefix(&base).unwrap_or(file);
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(encode_component(&s.to_string_lossy())),
            _ => None,
        })
        .collect();
    format!("/media/{}", parts.join("/"))
}

/// The two-digit number a Step is known by in file names: `step-01`.
pub fn pad(i: usize) -> String {
    format!("{:02}", i + 1)
}

pub fn takes_dir(dir: &Path) -> PathBuf {
    dir.join("takes")
}

fn clip_file(dir: &Path, i: usize) -> PathBuf {
    dir.join("clips").join(format!("step-{}.json", pad(i)))
}

fn io_err(path: &Path, e: std::io::Error) -> Error {
    Error(format!("{}: {e}", path.display()))
}

/// Names of the entries of a directory, unsorted.
fn read_names(dir: &Path) -> Result<Vec<String>> {
    let rd = fs::read_dir(dir).map_err(|e| io_err(dir, e))?;
    let mut names = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|e| io_err(dir, e))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    Ok(names)
}

/// Deletes a directory tree if it exists.
fn remove_tree(dir: &Path) -> Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|e| io_err(dir, e))?;
    }
    Ok(())
}

/// Length of each Step's Narration clip, when one was made from its current text.
pub fn clip_lengths(dir: &Path, plan: &Plan) -> Result<Vec<Option<f64>>> {
    let mut out = Vec::with_capacity(plan.steps.len());
    for (i, step) in plan.steps.iter().enumerate() {
        let file = clip_file(dir, i);
        if !file.exists() {
            out.push(None);
            continue;
        }
        let clip: ClipFile = read_json(&file)?;
        out.push((clip.narration == step.narration).then_some(clip.duration));
    }
    Ok(out)
}

/// Each Step's Take status for the Demo's current Plan.
pub fn takes_of(dir: &Path, plan: &Plan) -> Result<Vec<TakeStatus>> {
    let set = load_takes(&takes_dir(dir))?;
    take_statuses(plan, &set, &clip_lengths(dir, plan)?)
}

/// Statuses that a job holds on a Demo (stored while it works); anything else follows from the Takes and outputs.
fn is_job_state(state: DemoState) -> bool {
    matches!(
        state,
        DemoState::Planning | DemoState::Recording | DemoState::NeedsRepairDecision | DemoState::Rendering | DemoState::Error
    )
}

pub fn demo_state(meta: &DemoMeta, statuses: &[TakeStatus]) -> DemoState {
    if is_job_state(meta.state) {
        return meta.state;
    }
    let sig = takes_signature(statuses);
    if sig.is_empty() {
        return DemoState::Draft;
    }
    let rendered_now = meta.rendered.as_deref() == Some(sig.as_str()) && meta.outputs.as_ref().is_some_and(|o| !o.is_empty());
    if rendered_now { DemoState::Rendered } else { DemoState::Recorded }
}

// ---- project registry ----

/// The id of a project: the first 12 hex digits of the SHA-256 of its repo path.
pub fn project_id(repo: &str) -> ProjectId {
    d2d_media::digest(repo)[..12].to_string()
}

fn registry_file() -> PathBuf {
    studio_dir().join("projects.json")
}

pub fn read_registry() -> Result<Vec<String>> {
    let file = registry_file();
    if !file.exists() {
        return Ok(vec![]);
    }
    let v: Value = read_json(&file)?;
    Ok(match v {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|x| match x {
                Value::String(s) => Some(s),
                _ => None,
            })
            .collect(),
        _ => vec![],
    })
}

pub fn write_registry(paths: &[String]) -> Result<()> {
    write_json(&registry_file(), &paths)
}

/// The repo path of a registered project, or a 404.
pub fn repo_of(pid: &str) -> std::result::Result<String, Fail> {
    read_registry()?
        .into_iter()
        .find(|p| project_id(p) == pid)
        .ok_or_else(|| Fail::new(404, format!("No project {pid}")))
}

// ---- demos ----

fn projects_dir() -> PathBuf {
    studio_dir().join("projects")
}

pub fn demos_dir(pid: &str) -> PathBuf {
    projects_dir().join(pid).join("demos")
}

pub fn demo_dir(pid: &str, did: &str) -> PathBuf {
    demos_dir(pid).join(did)
}

/// Locates a Demo by id across projects (Demo ids are random, so they are unique).
pub fn find_demo(did: &str) -> std::result::Result<(ProjectId, PathBuf), Fail> {
    let well_formed = did.len() == 12 && did.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !well_formed {
        return Err(Fail::new(404, format!("No demo {did}")));
    }
    let root = projects_dir();
    if root.exists() {
        for pid in read_names(&root)? {
            let dir = demo_dir(&pid, did);
            if dir.join("demo.json").exists() {
                return Ok((pid, dir));
            }
        }
    }
    Err(Fail::new(404, format!("No demo {did}")))
}

pub fn read_meta(dir: &Path) -> Result<DemoMeta> {
    read_json(&dir.join("demo.json"))
}

pub fn write_meta(dir: &Path, meta: &DemoMeta) -> Result<()> {
    write_json(&dir.join("demo.json"), meta)
}

/// Updates the state (and error) and persists. `None` clears the error.
pub fn set_state(dir: &Path, state: DemoState, error: Option<&str>) -> Result<DemoMeta> {
    let mut meta = read_meta(dir)?;
    meta.state = state;
    meta.updated_at = now();
    meta.error = error.map(str::to_string);
    write_meta(dir, &meta)?;
    Ok(meta)
}

/// Jobs and pending Repair decisions live in memory: after a restart, Demos left mid-job are settled honestly.
/// Returns how many were recovered.
pub fn recover_interrupted() -> Result<usize> {
    let root = projects_dir();
    if !root.exists() {
        return Ok(0);
    }
    let mut n = 0;
    for pid in read_names(&root)? {
        let demos = demos_dir(&pid);
        if !demos.exists() {
            continue;
        }
        for did in read_names(&demos)? {
            let dir = demos.join(&did);
            if !dir.join("demo.json").exists() {
                continue;
            }
            let mut meta = read_meta(&dir)?;
            // Rehearsal and whole-Plan Recordings are gone (ADR 0008): their leftovers go once.
            let leftovers = dir.join("recording").exists() || dir.join("shots").exists();
            let legacy = meta.rehearsal.is_some() || leftovers;
            if legacy {
                remove_tree(&dir.join("recording"))?;
                remove_tree(&dir.join("shots"))?;
            }
            let interrupted = is_job_state(meta.state) && meta.state != DemoState::Error;
            if !legacy && !interrupted {
                continue;
            }
            if let Some(run) = meta.run.as_mut() {
                run.proposal = None;
            }
            if meta.state == DemoState::Planning {
                meta.state = DemoState::Error;
                meta.error = Some("The Studio stopped while planning; plan the Change again".to_string());
            } else if interrupted || !is_job_state(meta.state) {
                meta.state = DemoState::Draft;
            }
            write_meta(&dir, &meta)?;
            n += 1;
        }
    }
    Ok(n)
}

/// The Demo's Plan, validated as a draft (the author may be mid-edit).
pub fn read_plan(dir: &Path) -> Result<Option<Plan>> {
    let file = dir.join("plan.json");
    if !file.exists() {
        return Ok(None);
    }
    let v: Value = read_json(&file)?;
    validate_plan(&v, true).map(Some)
}

pub fn save_plan(dir: &Path, plan: &Plan) -> Result<()> {
    write_json(&dir.join("plan.json"), plan)
}

pub fn empty_plan(title: &str) -> Plan {
    Plan::new(title, "/")
}

/// The Demos of a project, most recently updated first.
pub fn list_demos(pid: &str) -> Result<Vec<DemoSummary>> {
    let root = demos_dir(pid);
    if !root.exists() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    for did in read_names(&root)? {
        let dir = root.join(&did);
        if !dir.join("demo.json").exists() {
            continue;
        }
        let meta = read_meta(&dir)?;
        out.push(demo_summary(pid, &dir, &meta)?);
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(out)
}

fn change_ref(stored: &StoredChange) -> ChangeRef {
    match stored {
        StoredChange::Shas { shas, subject, uncommitted } => ChangeRef {
            shas: shas.clone(),
            subject: subject.clone(),
            uncommitted: *uncommitted,
        },
        StoredChange::One { sha, subject } => ChangeRef { shas: vec![sha.clone()], subject: subject.clone(), uncommitted: None },
    }
}

pub fn demo_summary(pid: &str, dir: &Path, meta: &DemoMeta) -> Result<DemoSummary> {
    let plan = read_plan(dir)?;
    let takes = match &plan {
        Some(p) => takes_of(dir, p)?,
        None => vec![],
    };
    let shot = takes.first().and_then(|t| t.take.as_ref()).and_then(|t| t.shot.clone());
    Ok(DemoSummary {
        id: meta.id.clone(),
        project_id: pid.to_string(),
        title: meta.title.clone(),
        change: meta.change.as_ref().map(change_ref),
        brief: meta.brief.clone(),
        made_from: meta.made_from.clone(),
        state: demo_state(meta, &takes),
        updated_at: meta.updated_at.clone(),
        steps: plan.as_ref().map_or(0, |p| p.steps.len() as u32),
        thumb_url: shot.map(|s| media_url(&takes_dir(dir).join(s))),
    })
}

// ---- config ----

/// The project's config file read: the config, or why it could not be read.
pub struct ConfigRead {
    pub config: Option<ProjectConfig>,
    pub error: Option<String>,
}

pub fn read_config(repo: &str) -> ConfigRead {
    match config::load_config(Path::new(repo)) {
        Ok(config) => ConfigRead { config, error: None },
        Err(e) => ConfigRead { config: None, error: Some(e.0) },
    }
}

/// The config a job needs; a missing or broken config is a 400 at the route.
pub fn require_config(repo: &str) -> std::result::Result<ProjectConfig, Fail> {
    let read = read_config(repo);
    if let Some(e) = read.error {
        return Err(Fail::new(400, format!("Config error: {e}")));
    }
    read.config.ok_or_else(|| Fail::new(400, "This project has no diff2demo.config.json yet; save its config first"))
}

// ---- projects ----

pub fn project_summary(repo: &str) -> Result<ProjectSummary> {
    let pid = project_id(repo);
    let read = read_config(repo);
    Ok(ProjectSummary {
        name: Path::new(repo).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        path: repo.to_string(),
        is_git: git::inside_git(Path::new(repo)),
        config: read.config,
        config_error: read.error,
        demos: list_demos(&pid)?,
        id: pid,
    })
}

/// The project with its recent Changes (at most `limit`), uncommitted files and git state.
pub fn project_detail(engine: &dyn Engine, repo: &str, limit: usize) -> std::result::Result<ProjectDetail, Fail> {
    let summary = project_summary(repo)?;
    let path = Path::new(repo);
    let changes: Vec<ChangeInfo> = git::list_changes(path, limit)?;
    let uncommitted = git::list_uncommitted(engine, path)?;
    let git: Option<GitState> = if summary.is_git { Some(git::git_state(path)?) } else { None };
    Ok(ProjectDetail { summary, changes, uncommitted, git })
}

// ---- demo detail ----

const OUTPUT_KINDS: [(&str, OutputKind); 4] = [
    (".preview.gif", OutputKind::Preview),
    (".guide.md", OutputKind::Guide),
    (".srt", OutputKind::Captions),
    (".mp4", OutputKind::Demo),
];

fn kind_of(name: &str) -> OutputKind {
    OUTPUT_KINDS.iter().find(|(suffix, _)| name.ends_with(suffix)).map_or(OutputKind::Demo, |(_, kind)| *kind)
}

fn output_file(file: &Path, kind: OutputKind) -> Option<OutputFile> {
    if !file.exists() {
        return None;
    }
    let bytes = fs::metadata(file).ok()?.len();
    Some(OutputFile { kind, name: file.file_name()?.to_string_lossy().into_owned(), url: media_url(file), bytes })
}

fn take_view(tdir: &Path, s: &TakeStatus) -> Option<TakeView> {
    let take = s.take.as_ref()?;
    let status = match s.state {
        TakeState::Fresh => d2d_api::TakeStatus::Fresh,
        TakeState::Stale => d2d_api::TakeStatus::Stale,
        TakeState::Missing => return None,
    };
    Some(TakeView {
        url: media_url(&tdir.join(&take.file)),
        length: take.length,
        recorded_at: take.at.clone(),
        status,
        reason: s.reason.clone(),
        drifted: s.drifted.then_some(true),
    })
}

fn clip_info(dir: &Path, i: usize) -> Result<Option<ClipInfo>> {
    let info = clip_file(dir, i);
    if !info.exists() {
        return Ok(None);
    }
    let clip: ClipFile = read_json(&info)?;
    Ok(Some(ClipInfo { url: media_url(&dir.join("clips").join(&clip.file)), duration: clip.duration, narration: clip.narration }))
}

/// Everything the Demo view shows. `default_planner` is the planner a project without one would use (none when the
/// machine has no key and no `claude`); it is asked only when the config names none.
pub fn demo_detail(pid: &str, dir: &Path, default_planner: impl FnOnce() -> Option<PlannerConfig>) -> std::result::Result<DemoDetail, Fail> {
    let meta = read_meta(dir)?;
    let repo = repo_of(pid)?;
    let config = read_config(&repo).config;
    let plan = match read_plan(dir)? {
        Some(p) => p,
        None => empty_plan(&meta.title),
    };
    let summary = demo_summary(pid, dir, &meta)?;

    let statuses = takes_of(dir, &plan)?;
    let tdir = takes_dir(dir);
    let shots = statuses
        .iter()
        .map(|s| s.take.as_ref().and_then(|t| t.shot.as_ref()).map(|sh| media_url(&tdir.join(sh))))
        .collect();
    let takes = statuses.iter().map(|s| take_view(&tdir, s)).collect();
    let mut clips = Vec::with_capacity(plan.steps.len());
    for i in 0..plan.steps.len() {
        clips.push(clip_info(dir, i)?);
    }

    let mut outputs: Vec<OutputFile> = meta
        .outputs
        .iter()
        .flatten()
        .filter_map(|name| output_file(&dir.join("out").join(name), kind_of(name)))
        .collect();
    outputs.extend(output_file(&dir.join("report.md"), OutputKind::Report));
    outputs.extend(output_file(&dir.join("plan.json"), OutputKind::Plan));

    let config_ref = config.as_ref();
    let viewport = config_ref.and_then(|c| c.viewport).unwrap_or(DEFAULT_VIEWPORT);
    Ok(DemoDetail {
        summary,
        plan,
        run: meta.run.clone(),
        media: DemoMedia { shots, takes, clips },
        timeline: meta.timeline.clone(),
        outputs: if outputs.is_empty() { None } else { Some(outputs) },
        settings: DemoSettings {
            voice: config_ref.and_then(|c| c.voice.clone()).unwrap_or_else(d2d_media::voice::default_voice),
            planner: config_ref.and_then(|c| c.planner.clone()).or_else(default_planner),
            browser: config_ref.and_then(|c| c.browser.clone()).unwrap_or_else(BrowserConfig::default),
            auth_profile: meta.auth_profile.clone().or_else(|| config_ref.and_then(|c| c.auth_profile.clone())),
        },
        viewport: ViewportDTO { width: viewport.width, height: viewport.height },
        start_point_set: meta.start_point_set.unwrap_or(true),
        error: meta.error.clone(),
    })
}

// ---- config body validation ----

const CONFIG_KEYS: [&str; 11] =
    ["url", "start", "uiPaths", "stages", "viewport", "browser", "authProfile", "voice", "planner", "repairAttempts", "outWidth"];
const VOICE_PROVIDERS: [&str; 4] = ["kokoro", "say", "openai", "elevenlabs"];
const PLANNER_PROVIDERS: [&str; 4] = ["anthropic", "openai", "openrouter", "claude-code"];

fn is_str(v: &Value) -> bool {
    v.is_string()
}

fn is_strs(v: &Value) -> bool {
    v.as_array().is_some_and(|a| a.iter().all(Value::is_string))
}

/// An object (or array) whose values are all strings.
fn is_str_map(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.values().all(Value::is_string),
        Value::Array(a) => a.iter().all(Value::is_string),
        _ => false,
    }
}

fn is_dims(v: &Value) -> bool {
    v.as_object().is_some_and(|m| m.get("width").is_some_and(Value::is_number) && m.get("height").is_some_and(Value::is_number))
}

fn is_browser(v: &Value) -> bool {
    v.as_object().is_some_and(|m| matches!(m.get("source").and_then(Value::as_str), Some("launch" | "attach" | "remote")))
}

fn is_provider(v: &Value, providers: &[&str]) -> bool {
    v.as_object().is_some_and(|m| m.get("provider").and_then(Value::as_str).is_some_and(|p| providers.contains(&p)))
}

/// A JSON integer (a number with no fraction), as its value.
fn integer(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.fract() == 0.0)
}

fn is_natural(v: &Value) -> bool {
    integer(v).is_some_and(|x| x >= 0.0)
}

fn is_positive_int(v: &Value) -> bool {
    integer(v).is_some_and(|x| x > 0.0)
}

/// Checks a PUT config body: known keys with the right shapes, then the full config check that `loadConfig` also
/// makes on read (a failure there is a 500, as the TypeScript `writeConfig` throw is).
pub fn as_project_config(body: &Value) -> std::result::Result<ProjectConfig, Fail> {
    let Value::Object(map) = body else {
        return Err(Fail::new(400, "Expected a config object"));
    };
    for k in map.keys() {
        if !CONFIG_KEYS.contains(&k.as_str()) {
            return Err(Fail::new(400, format!("Unknown config key \"{k}\"")));
        }
    }
    let url_ok = map.get("url").and_then(Value::as_str).is_some_and(|u| u.starts_with("http://") || u.starts_with("https://"));
    if !url_ok {
        return Err(Fail::new(400, "\"url\" must be an http(s) URL"));
    }
    // Same order as the object literal of `asProjectConfig`, so the first bad field is the one named.
    let checks: [(&str, fn(&Value) -> bool, &str); 10] = [
        ("start", is_str, "must be a string"),
        ("authProfile", is_str, "must be a string"),
        ("uiPaths", is_strs, "must be an array of strings"),
        ("stages", is_str_map, "must map names to strings"),
        ("viewport", is_dims, "must be {width, height}"),
        ("browser", is_browser, "must be {source: 'launch' | 'attach' | 'remote', …}"),
        ("voice", |v| is_provider(v, &VOICE_PROVIDERS), "must be {provider, …}"),
        ("planner", |v| is_provider(v, &PLANNER_PROVIDERS), "must be {provider, …}"),
        ("repairAttempts", is_natural, "must be a non-negative integer"),
        ("outWidth", is_positive_int, "must be a positive integer"),
    ];
    for (key, guard, what) in checks {
        if let Some(v) = map.get(key) {
            if !guard(v) {
                return Err(Fail::new(400, format!("\"{key}\" {what}")));
            }
        }
    }
    config::parse_config(body).map_err(Fail::from)
}
