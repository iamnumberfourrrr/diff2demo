//! The whole pipeline behind `diff2demo produce`: port of `produce.ts`.
//!
//! Change or Brief → Plan → Narration per Step → Takes (filmed where stale or asked, Repaired on failure) →
//! joined Recording → Demo, captions, Preview and Guide. A Plan file skips planning. `stop_after_plan` stops
//! once the Plan is saved.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use d2d_ai::author::{PlanRequest, plan_demo, planner_repairer};
use d2d_ai::change::{ChangeSpec, read_change, read_uncommitted};
use d2d_ai::planner::{Planner, create_planner, default_planner_config};
use d2d_cdp::auth::load_profile;
use d2d_cdp::browser::SessionOptions;
use d2d_cdp::snapshot::explore_pages;
use d2d_media::{Clip, FfmpegPath, RecordReport, create_voice_with, default_voice, narrate_clip, render_report, write_outputs};
use d2d_types::config::{BrowserSource, DEFAULT_OUT_WIDTH, DEFAULT_REPAIR_ATTEMPTS, ProjectConfig};
use d2d_types::ledger::{self, Baseline, Entry, Kind, Outcome, baseline_beside, load_baseline};
use d2d_types::plan::{Plan, Step, validate_plan};
use d2d_types::user::{Keys, load_keys};
use d2d_types::util::{Cancel, Log, now_millis};
use d2d_types::{Error, Result, err};

use crate::app::{android_driver, prepare_android};
use crate::record::{RecordOptions, record_takes};
use crate::server::{TargetApp, start_target_app};
use crate::takes::{Take, TakeState, join_takes, load_takes, prune_takes, take_shots, take_statuses};

/// How long a Target App may take to answer after `start` (`startTargetApp`'s default, in seconds).
const APP_TIMEOUT_S: u64 = 90;

/// Options of one `produce` run (`ProduceOptions`).
pub struct ProduceOptions {
    pub repo: PathBuf,
    pub config: ProjectConfig,
    /// Demo file, `.mp4`; siblings share its base name, Takes live in `<base>.takes/`.
    pub out: PathBuf,
    /// Use this Plan (updated in place with Fingerprints and Repairs) instead of planning from a Change.
    pub plan_file: Option<PathBuf>,
    /// git range of the Change, when planning. Default `HEAD~1`.
    pub range: Option<String>,
    /// Plan from the work not yet committed instead of a range.
    pub uncommitted: bool,
    /// Plan from this Brief and the start page as it is now: no Change, no git needed.
    pub brief: Option<String>,
    pub hint: Option<String>,
    /// Stop once the Plan is saved.
    pub stop_after_plan: bool,
    /// Film these Steps (0-based) again even when their Takes are fresh.
    pub retake: Vec<usize>,
    /// Record this run in the run ledger (`diff2demo stats`). Off for tests, which must not write the user's.
    pub ledger: bool,
    pub log: Log,
    pub cancel: Cancel,
}

/// What `produce` made. `report_file` is set only when this run filmed Steps.
#[derive(Debug, Clone, PartialEq)]
pub struct ProduceResult {
    pub passed: bool,
    pub plan_file: PathBuf,
    pub report_file: Option<PathBuf>,
    pub outputs: Vec<PathBuf>,
}

/// Why `produce` failed. `RecordingFailed` is a Step that could not be filmed, so no Demo was written; the CLI
/// exits 3 for it and 1 for anything else, which is why it is its own variant.
#[derive(Debug)]
pub enum ProduceError {
    RecordingFailed(String),
    Other(Error),
}

impl From<Error> for ProduceError {
    fn from(e: Error) -> Self {
        Self::Other(e)
    }
}

impl From<std::io::Error> for ProduceError {
    fn from(e: std::io::Error) -> Self {
        Self::Other(e.into())
    }
}

impl From<serde_json::Error> for ProduceError {
    fn from(e: serde_json::Error) -> Self {
        Self::Other(e.into())
    }
}

impl fmt::Display for ProduceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RecordingFailed(msg) => f.write_str(msg),
            Self::Other(e) => write!(f, "{e}"),
        }
    }
}

type ProduceResultT = std::result::Result<ProduceResult, ProduceError>;

/// What a run learned about itself, for the run ledger.
#[derive(Default)]
struct Note {
    provider: Option<String>,
    /// The planner's own Plan: written by this run, or found beside the Plan file.
    baseline: Option<Baseline>,
    steps: u32,
    report: Option<RecordReport>,
    filming: Option<Duration>,
    demo_ms: Option<u64>,
    final_plan: Option<Plan>,
}

/// Runs the pipeline and records it in the run ledger (`diff2demo stats`). See [`produce_inner`].
pub fn produce(o: &ProduceOptions) -> ProduceResultT {
    let started = Instant::now();
    let mut note = Note::default();
    let result = produce_inner(o, &mut note);
    if o.ledger && !o.stop_after_plan {
        let outcome = match &result {
            Ok(_) => Outcome::Rendered,
            Err(ProduceError::RecordingFailed(_)) => Outcome::Failed,
            Err(ProduceError::Other(_)) if o.cancel.is_cancelled() => Outcome::Abandoned,
            Err(ProduceError::Other(_)) => Outcome::Failed,
        };
        let mut e = Entry::new(Kind::Render, outcome, "cli", &o.out.to_string_lossy());
        e.provider = note.provider.clone();
        e.steps = note.steps;
        e.wall_ms = Some(started.elapsed().as_millis() as u64);
        e.filming_ms = note.filming.map(|d| d.as_millis() as u64);
        if let Some(r) = &note.report {
            r.note_in(&mut e);
        }
        if outcome == Outcome::Rendered {
            e.demo_ms = note.demo_ms;
            e.edited_steps = note.baseline.as_ref().zip(note.final_plan.as_ref()).map(|(b, p)| ledger::edited_steps(&b.plan, p));
        }
        ledger::record(&e);
    }
    result
}

/// Runs the pipeline. Every file goes beside `o.out`; scratch files live in a temp dir removed on exit, and a
/// Target App this run started is stopped on exit.
fn produce_inner(o: &ProduceOptions, note: &mut Note) -> ProduceResultT {
    let c = &o.config;
    let log = &o.log;
    let cancel = &o.cancel;
    let base = without_mp4(&o.out);
    if let Some(dir) = Path::new(&base).parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let keys = load_keys();
    // Created on first use: a Plan file needs no planner, and the TS build only looks one up when planning.
    let mut planner: Option<Box<dyn Planner>> = None;

    let plan_file: PathBuf;
    let mut plan: Plan;
    if let Some(pf) = &o.plan_file {
        plan_file = std::path::absolute(pf)?;
        plan = validate_plan(&serde_json::from_str(&fs::read_to_string(&plan_file)?)?, false)?;
        log(&format!("• Plan {} (\"{}\", {} Steps)", display_path(&plan_file), plan.title, plan.steps.len()));
        note.baseline = load_baseline(&baseline_beside(&plan_file));
        note.provider = note.baseline.as_ref().map(|b| b.provider.clone());
    } else {
        let p = planner_of(&mut planner, c, &keys)?;
        let provider = planner_label(p).to_string();
        if let Some(brief) = &o.brief {
            // No code change: the planner reads the start page and the pages it links to, as they are now.
            let browser = c.browser.clone().unwrap_or_default();
            let auth = auth_state(c)?;
            let page = match c.app.as_ref().filter(|a| a.platform.is_native()) {
                // An app: what its launch screen shows.
                Some(a) => {
                    prepare_android(a, &o.repo, log, cancel)?;
                    let mut d = android_driver(a, cancel)?;
                    d.launch()?;
                    d.observe(None)
                }
                None => {
                    let mut app = AppGuard(None);
                    app.0 = Some(start_target_app(&c.url, c.start.as_deref(), &o.repo, log, APP_TIMEOUT_S)?);
                    log("• Reading the start page and the pages it links to …");
                    explore_pages(&browser, session(c, auth), &c.url, &|m| log(m))?
                }
            };
            log(&format!("• Planning from the Brief with {} …", planner_label(p)));
            plan = plan_demo(&PlanRequest {
                planner: p,
                repo: &o.repo,
                change: None,
                brief: Some(brief),
                page: Some(&page),
                base_url: &c.url,
                app: c.app.as_ref(),
                hint: o.hint.as_deref(),
                stages: c.stages.as_ref(),
                log,
                cancel,
            })?;
        } else {
            let ui_paths = c.ui_paths.clone().unwrap_or_default();
            let change = if o.uncommitted {
                read_uncommitted(&o.repo, &ui_paths)?
            } else {
                let range = o.range.clone().unwrap_or_else(|| "HEAD~1".to_string());
                read_change(&o.repo, &ChangeSpec::Range(range), &ui_paths)?
            };
            let source = if o.uncommitted { "uncommitted changes".to_string() } else { format!("git diff {}", change.range) };
            log(&format!("• Planning from {source} ({} files) with {} …", change.files.len(), planner_label(p)));
            plan = plan_demo(&PlanRequest {
                planner: p,
                repo: &o.repo,
                change: Some(&change),
                brief: None,
                page: None,
                base_url: &c.url,
                app: c.app.as_ref(),
                hint: o.hint.as_deref(),
                stages: c.stages.as_ref(),
                log,
                cancel,
            })?;
        }
        plan_file = PathBuf::from(format!("{base}.plan.json"));
        save_plan(&plan_file, &plan)?;
        log(&format!("  Plan saved → {} (\"{}\", {} Steps)", display_path(&plan_file), plan.title, plan.steps.len()));
        // The planner's own Plan stays beside the one the author may edit, so `stats` can count the edits.
        let baseline = Baseline { provider: provider.clone(), plan: plan.clone() };
        if let Err(e) = ledger::save_baseline(&baseline_beside(&plan_file), &baseline) {
            log(&format!("  (could not keep the planner's Plan for `stats`: {e})"));
        }
        if o.ledger {
            let mut e = Entry::new(Kind::Plan, Outcome::Planned, "cli", &o.out.to_string_lossy());
            e.provider = Some(provider.clone());
            e.steps = plan.steps.len() as u32;
            ledger::record(&e);
        }
        note.provider = Some(provider);
        note.baseline = Some(baseline);
    }
    note.steps = plan.steps.len() as u32;
    if o.stop_after_plan {
        return Ok(ProduceResult { passed: true, plan_file, report_file: None, outputs: Vec::new() });
    }

    let takes_dir = PathBuf::from(format!("{base}.takes"));
    let work = WorkDir::create()?;
    let voice_cfg = c.voice.clone().unwrap_or_else(default_voice);
    let ffmpeg = FfmpegPath::resolve()?;
    let voice = create_voice_with(&voice_cfg, &keys, Some(ffmpeg.clone()));

    // One clip per distinct Narration text, memoised. `narration-<n>` is numbered by how many clips were made.
    let made: RefCell<HashMap<String, Clip>> = RefCell::new(HashMap::new());
    let narrate_step = |step: &Step| -> Result<Clip> {
        if let Some(clip) = made.borrow().get(&step.narration) {
            return Ok(clip.clone());
        }
        let n = made.borrow().len();
        let base = work.0.join(format!("narration-{n}"));
        let clip = narrate_clip(voice.as_ref(), &voice_cfg, &step.narration, &base, None)?;
        made.borrow_mut().insert(step.narration.clone(), clip.clone());
        Ok(clip)
    };

    let mut app = AppGuard(None);
    log(&format!("• Narrating with {}{} …", d2d_media::provider_name(voice_cfg.provider), voice_cfg.voice.as_deref().map(|v| format!(" ({v})")).unwrap_or_default()));
    for s in &plan.steps {
        narrate_step(s)?;
    }
    let clip_lengths: Vec<Option<f64>> = plan.steps.iter().map(|s| made.borrow().get(&s.narration).map(|c| c.duration)).collect();
    let statuses = take_statuses(&plan, &load_takes(&takes_dir)?, &clip_lengths);
    let steps: Vec<usize> = statuses
        .iter()
        .enumerate()
        .filter(|(i, s)| s.state != TakeState::Fresh || o.retake.contains(i))
        .map(|(i, _)| i)
        .collect();
    let report_file = PathBuf::from(format!("{base}.report.md"));

    let mut filmed = false;
    if steps.is_empty() {
        log("• Every Step already has a Take; joining them");
    } else {
        let native = plan.platform().is_native();
        let app_cfg = if native {
            let a = c.app.as_ref().filter(|a| a.platform == plan.platform()).ok_or_else(|| {
                err!("This Plan films an {} app: set \"app\" in diff2demo.config.json (platform, id, path)", plan.platform().name())
            })?;
            prepare_android(a, &o.repo, log, cancel)?;
            Some(a)
        } else {
            app.0 = Some(start_target_app(&c.url, c.start.as_deref(), &o.repo, log, APP_TIMEOUT_S)?);
            None
        };
        let open_app = || -> Result<d2d_android::AndroidDriver> {
            android_driver(app_cfg.ok_or_else(|| err!("no app"))?, cancel)
        };
        let browser = c.browser.clone().unwrap_or_default();
        let auth = auth_state(c)?;
        let repairer = match planner_of(&mut planner, c, &keys) {
            Ok(p) => Some(planner_repairer(p, &o.repo, &c.url, log, cancel)),
            Err(e) => {
                let msg = e.to_string();
                log(&format!("  (no planner, so no Repair: {})", msg.lines().next().unwrap_or("")));
                None
            }
        };
        let kept = plan.steps.len() - steps.len();
        let keeping = if kept > 0 { format!(", keeping {}", plural(kept, "Take")) } else { String::new() };
        let target = match app_cfg {
            Some(a) => format!("{} ({})", a.id, a.platform.name()),
            None => format!("{} ({})", c.url, source_name(browser.source)),
        };
        log(&format!("• Recording {target}: filming {}{keeping} …", plural(steps.len(), "Step")));

        let session_opts = || session(c, auth.clone());
        let on_narrate = |_: usize, step: &Step| narrate_step(step);
        let save_err: RefCell<Option<Error>> = RefCell::new(None);
        let on_take = |p: &Plan, _: usize, _: &Take| {
            if let Err(e) = save_plan(&plan_file, p)
                && save_err.borrow().is_none()
            {
                *save_err.borrow_mut() = Some(e);
            }
        };
        let film_started = Instant::now();
        let report: RecordReport = record_takes(
            &mut plan,
            &RecordOptions {
                browser: &browser,
                session: &session_opts,
                ffmpeg: &ffmpeg,
                base_url: &c.url,
                out_width: c.out_width.unwrap_or(DEFAULT_OUT_WIDTH),
                log,
                dir: &takes_dir,
                steps: &steps,
                narrate: &on_narrate,
                repairer: repairer.as_deref(),
                attempts: c.repair_attempts.unwrap_or(DEFAULT_REPAIR_ATTEMPTS),
                cancel,
                on_progress: None,
                on_take: Some(&on_take),
                decide: None,
                on_repair: None,
                open_app: if native { Some(&open_app) } else { None },
            },
        )?;
        note.filming = Some(film_started.elapsed());
        note.report = Some(report.clone());
        if let Some(e) = save_err.into_inner() {
            return Err(e.into());
        }
        save_plan(&plan_file, &plan)?;
        fs::write(&report_file, render_report(&plan, &report))?;
        if !report.passed {
            return Err(ProduceError::RecordingFailed(format!(
                "A Step could not be filmed; no Demo was written. See {}",
                display_path(&report_file)
            )));
        }
        filmed = true;
    }
    prune_takes(&takes_dir, &plan)?;

    log("• Writing the Demo, captions, Preview and Guide …");
    let mut step_clips = Vec::with_capacity(plan.steps.len());
    for s in &plan.steps {
        step_clips.push(narrate_step(s)?);
    }
    let rec = join_takes(&ffmpeg, &plan, &takes_dir, &step_clips, &work.0.join("recording.mp4"))?;
    note.demo_ms = rec.timeline.last().map(|t| (t.end * 1000.0) as u64);
    note.final_plan = Some(plan.clone());
    let shots = take_shots(&plan, &takes_dir)?;
    let outputs = write_outputs(&ffmpeg, &plan, &rec, &step_clips, &shots, &o.out, &work.0)?;
    Ok(ProduceResult { passed: true, plan_file, report_file: filmed.then_some(report_file), outputs })
}

/// The planner, created on first use from the config or the default for the keys present.
fn planner_of<'a>(slot: &'a mut Option<Box<dyn Planner>>, c: &ProjectConfig, keys: &Keys) -> Result<&'a dyn Planner> {
    if slot.is_none() {
        let cfg = match &c.planner {
            Some(p) => p.clone(),
            None => default_planner_config(keys)?,
        };
        *slot = Some(create_planner(&cfg, keys)?);
    }
    slot.as_deref().ok_or_else(|| err!("no planner"))
}

/// The Auth Profile's signed-in state, when the config names one. A missing profile is an error here, as the
/// TS `openSession` made it.
fn auth_state(c: &ProjectConfig) -> Result<Option<d2d_cdp::auth::State>> {
    c.auth_profile.as_deref().map(load_profile).transpose()
}

/// Options for one browser session at the config's viewport, signed in with `auth` when set.
fn session(c: &ProjectConfig, auth: Option<d2d_cdp::auth::State>) -> SessionOptions {
    SessionOptions {
        viewport: c.effective_viewport(),
        auth,
        device_scale_factor: None,
        chrome: None,
        device: c.device_preset().ok().flatten(),
    }
}

/// Stops a Target App when dropped, so the App stops however the run ends (the TS `finally`).
struct AppGuard(Option<TargetApp>);

impl Drop for AppGuard {
    fn drop(&mut self) {
        if let Some(app) = self.0.as_mut() {
            app.stop();
        }
    }
}

/// Makes every work directory name unique within the process. Two runs in the same millisecond (the Studio runs
/// jobs on threads; `cargo test` runs tests in parallel) must not share a directory, since each run deletes its own.
static WORK_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// A scratch directory removed when dropped (the TS `mkdtempSync` + `rmSync` in `finally`).
struct WorkDir(PathBuf);

impl WorkDir {
    fn create() -> Result<Self> {
        let seq = WORK_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("diff2demo-{}-{}-{seq}", std::process::id(), now_millis()));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes the Plan as JSON with two-space indentation and a final newline (the TS `savePlan`).
pub fn save_plan(file: &Path, plan: &Plan) -> Result<()> {
    fs::write(file, format!("{}\n", serde_json::to_string_pretty(plan)?))?;
    Ok(())
}

/// `base` without a trailing `.mp4` (case-insensitive), as the TS `o.out.replace(/\.mp4$/i, '')`.
fn without_mp4(out: &Path) -> String {
    let s = out.to_string_lossy();
    if s.to_ascii_lowercase().ends_with(".mp4") { s[..s.len() - 4].to_string() } else { s.into_owned() }
}

/// Relative to the working directory when inside it, else absolute (the TS `displayPath`).
pub fn display_path(file: &Path) -> String {
    let abs = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let rel = std::env::current_dir().ok().and_then(|cwd| abs.strip_prefix(&cwd).ok().map(Path::to_path_buf));
    match rel {
        Some(rel) if !rel.as_os_str().is_empty() && !rel.to_string_lossy().starts_with("..") => rel.display().to_string(),
        _ => file.display().to_string(),
    }
}

fn planner_label(p: &dyn Planner) -> &'static str {
    use d2d_types::config::PlannerProviderId as P;
    match p.id() {
        P::Anthropic => "anthropic",
        P::Openai => "openai",
        P::Openrouter => "openrouter",
        P::ClaudeCode => "claude-code",
    }
}

fn source_name(source: BrowserSource) -> &'static str {
    match source {
        BrowserSource::Launch => "launch",
        BrowserSource::Attach => "attach",
        BrowserSource::Remote => "remote",
    }
}

/// `1 Step`, `2 Steps`.
fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}
