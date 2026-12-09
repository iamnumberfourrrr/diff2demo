//! The production [`Engine`]: the Studio's seam wired to the real crates (`d2d-ai` planner and Change reader,
//! `d2d-run` Takes, `d2d-media` voices and outputs, `d2d-cdp` browser, `d2d-live` Live Page).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use d2d_ai::author::{self, planner_repairer};
use d2d_ai::change::{ChangeSpec, read_change, read_uncommitted};
use d2d_ai::planner::{Planner, create_planner, default_planner_config};
use d2d_api::body::StepNarration;
use d2d_api::{ChangedFile, RunRepair, SetupStatus, StepOrActions, StepStatus};
use d2d_cdp::auth::load_profile;
use d2d_cdp::browser::SessionOptions;
use d2d_media::{Clip, FfmpegPath, RecordReport, Recording, create_voice_with};
use d2d_run::record::{RecordOptions, RecordProgress as RunProgress, RepairDecision as RunDecision, SetupState, TakeRunState, record_takes};
use d2d_studio::engine::{
    Engine, ImportedPlan, LiveOptions, LivePage, LoginWindow, NarrationRequest, PlanRequest, PlanSource, Planned, RecordObserver,
    RecordProgress, RecordRequest, RepairDecision, RewriteRequest, Rewritten, SessionSettings, TargetApp, TaughtPlan, TeachOptions,
    TeachWindow, cancelled,
};
use d2d_types::config::{BrowserConfig, BrowserSource, PlannerConfig, PlannerProviderId, ProjectConfig, VoiceConfig};
use d2d_types::plan::Plan;
use d2d_types::user::load_keys;
use d2d_types::{Cancel, Error, Log, Result};

/// How long a Target App may take to answer after its start command.
const APP_TIMEOUT_S: u64 = 90;

pub struct RealEngine;

/// A teach window of the Studio: the CLI's `teach` session, ending in a Plan with Narration when a planner can
/// write it.
struct Taught {
    session: crate::teach::Session,
    config: ProjectConfig,
    repo: PathBuf,
}

impl TeachWindow for Taught {
    fn status(&self) -> (usize, usize, bool) {
        self.session.status()
    }

    fn finish(&self, title: &str) -> Result<TaughtPlan> {
        let log: Log = Arc::new(|_| {});
        let (mut plan, mut notes) = self.session.finish(title, &log)?;
        if let Some(why) = crate::teach::fill_narration(&mut plan, &self.config, &self.repo, &log, &Cancel::new()) {
            notes.push(format!("The Steps have no Narration yet ({why}): write the lines, or use Draft Narration"));
        }
        Ok(TaughtPlan { plan, notes })
    }

    fn cancel(&self) {
        self.session.cancel();
    }
}

fn planner_for(config: &ProjectConfig) -> Result<Box<dyn Planner>> {
    let keys = load_keys();
    let cfg = match &config.planner {
        Some(c) => c.clone(),
        None => default_planner_config(&keys)?,
    };
    create_planner(&cfg, &keys)
}

fn provider_name(id: PlannerProviderId) -> &'static str {
    match id {
        PlannerProviderId::Anthropic => "anthropic",
        PlannerProviderId::Openai => "openai",
        PlannerProviderId::Openrouter => "openrouter",
        PlannerProviderId::ClaudeCode => "claude-code",
    }
}

/// Options for one browser session: the Demo's viewport, signed in as its Auth Profile (never for `attach`: it
/// uses the author's own Chrome and sign-in).
fn session_options(browser: &BrowserConfig, s: &SessionSettings) -> Result<SessionOptions> {
    let auth = match s.auth_profile.as_deref() {
        Some(name) if browser.source != BrowserSource::Attach => Some(load_profile(name)?),
        _ => None,
    };
    Ok(SessionOptions { viewport: s.viewport, auth, device: s.device, ..SessionOptions::default() })
}

struct App(Mutex<d2d_run::server::TargetApp>);

impl TargetApp for App {
    fn stop(&self) {
        if let Ok(mut a) = self.0.lock() {
            a.stop();
        }
    }
}

struct Login {
    window: Mutex<Option<d2d_cdp::auth::LoginWindow>>,
    saved: Mutex<Option<std::result::Result<PathBuf, Error>>>,
}

impl LoginWindow for Login {
    fn wait_closed(&self) {
        loop {
            match self.window.lock() {
                Ok(w) => match w.as_ref() {
                    Some(win) if !win.is_closed() => {}
                    _ => return,
                },
                Err(_) => return,
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    fn save(&self) -> Result<PathBuf> {
        let mut saved = self.saved.lock().map_err(|_| Error::new("sign-in window lock poisoned"))?;
        if saved.is_none() {
            let taken = self.window.lock().map_err(|_| Error::new("sign-in window lock poisoned"))?.take();
            *saved = Some(match taken {
                Some(w) => w.save(),
                None => Err(Error::new("The sign-in window is already closed")),
            });
        }
        saved.clone().unwrap_or_else(|| Err(Error::new("sign-in not saved")))
    }
}

fn step_or_actions(v: &serde_json::Value) -> Result<StepOrActions> {
    Ok(serde_json::from_value(v.clone())?)
}

fn step_status(s: TakeRunState) -> StepStatus {
    match s {
        TakeRunState::Idle => StepStatus::Idle,
        TakeRunState::Pending => StepStatus::Pending,
        TakeRunState::Replaying => StepStatus::Replaying,
        TakeRunState::Replayed => StepStatus::Replayed,
        TakeRunState::Filming => StepStatus::Filming,
        TakeRunState::Filmed => StepStatus::Filmed,
        TakeRunState::Failed => StepStatus::Failed,
        TakeRunState::NotReached => StepStatus::NotReached,
    }
}

impl Engine for RealEngine {
    fn ordered_commits(&self, repo: &Path, revs: &[String]) -> Result<Vec<String>> {
        d2d_ai::change::ordered_commits(repo, revs)
    }

    fn uncommitted_files(&self, repo: &Path) -> Result<Vec<ChangedFile>> {
        Ok(d2d_ai::change::uncommitted_files(repo)?
            .into_iter()
            .map(|f| ChangedFile { path: f.path, added: f.added as u32, removed: f.removed as u32 })
            .collect())
    }

    fn detect_project(&self, repo: &Path) -> Result<ProjectConfig> {
        Ok(d2d_ai::detect::detect_project(repo)?.config)
    }

    fn default_planner(&self) -> Option<PlannerConfig> {
        default_planner_config(&load_keys()).ok()
    }

    fn planner_id(&self, config: &ProjectConfig) -> Result<String> {
        Ok(provider_name(planner_for(config)?.id()).to_string())
    }

    fn snapshot_page(&self, browser: &BrowserConfig, session: &SessionSettings, url: &str, _cancel: &Cancel) -> Result<String> {
        d2d_cdp::snapshot::explore_pages(browser, session_options(browser, session)?, url, &|_| {})
    }

    fn plan(&self, req: &PlanRequest, log: &Log, cancel: &Cancel) -> Result<Planned> {
        let c = req.config;
        let planner = planner_for(c)?;
        let label = provider_name(planner.id());
        let ui_paths = c.ui_paths.clone().unwrap_or_default();
        let plan = match req.source {
            PlanSource::Brief(brief) => {
                log(&format!("• Planning from the Brief with {label} …"));
                author::plan_demo(&author::PlanRequest {
                    planner: planner.as_ref(),
                    repo: req.repo,
                    change: None,
                    brief: Some(brief),
                    page: req.page,
                    base_url: &c.url,
                    app: c.app.as_ref(),
                    hint: req.hint,
                    stages: c.stages.as_ref(),
                    log,
                    cancel,
                })?
            }
            source => {
                let change = match source {
                    PlanSource::Uncommitted => read_uncommitted(req.repo, &ui_paths)?,
                    PlanSource::Shas(shas) => read_change(req.repo, &ChangeSpec::Commits(shas.clone()), &ui_paths)?,
                    PlanSource::Brief(_) => return Err(Error::new("unreachable")),
                };
                let n = change.files.len();
                log(&format!("• Planning from {n} changed file{} with {label} …", if n == 1 { "" } else { "s" }));
                author::plan_demo(&author::PlanRequest {
                    planner: planner.as_ref(),
                    repo: req.repo,
                    change: Some(&change),
                    brief: None,
                    page: None,
                    base_url: &c.url,
                    app: c.app.as_ref(),
                    hint: req.hint,
                    stages: c.stages.as_ref(),
                    log,
                    cancel,
                })?
            }
        };
        Ok(Planned { plan, planner: label.to_string() })
    }

    fn draft_narration(&self, req: &NarrationRequest, cancel: &Cancel) -> Result<Vec<StepNarration>> {
        let planner = planner_for(req.config)?;
        let log: Log = Arc::new(|_| {});
        let lines = author::draft_narration(&author::NarrationRequest {
            planner: planner.as_ref(),
            repo: req.repo,
            plan: req.plan,
            steps: req.steps,
            snapshot: req.snapshot,
            log: &log,
            cancel,
        })?;
        Ok(lines.into_iter().map(|n| StepNarration { step: n.step as u32, text: n.text }).collect())
    }

    fn rewrite(&self, req: &RewriteRequest, log: &Log, cancel: &Cancel) -> Result<Rewritten> {
        let plan = crate::teach::rewrite_with(req.config, req.repo, req.plan, req.say, log, cancel)?;
        let changes = crate::teach::changes(req.plan, &plan);
        Ok(Rewritten { plan, changes })
    }

    fn import_plan(&self, name: &str, text: &str, base_url: &str) -> Result<ImportedPlan> {
        let got = d2d_ai::import::import(name, text, Some(base_url))?;
        let mut notes = got.notes;
        if let Some(origin) = got.origin.filter(|o| !base_url.starts_with(o.as_str())) {
            notes.push(format!("it was made on {origin}; the Plan will be filmed on {base_url}"));
        }
        Ok(ImportedPlan { plan: got.plan, source: got.source.to_string(), notes })
    }

    fn open_teach_window(&self, o: &TeachOptions) -> Result<Arc<dyn TeachWindow>> {
        let session = crate::teach::Session::open(o.config, o.start_path, o.talk)?;
        Ok(Arc::new(Taught { session, config: o.config.clone(), repo: o.repo.to_path_buf() }))
    }

    fn record(&self, req: &RecordRequest, plan: &mut Plan, obs: &dyn RecordObserver, log: &Log, cancel: &Cancel) -> Result<RecordReport> {
        let c = req.config;
        let ffmpeg = FfmpegPath::resolve()?;
        let session_error: std::cell::RefCell<Option<Error>> = std::cell::RefCell::new(None);
        let session = || match session_options(req.browser, req.session) {
            Ok(s) => s,
            Err(e) => {
                *session_error.borrow_mut() = Some(e);
                SessionOptions { viewport: req.session.viewport, ..SessionOptions::default() }
            }
        };
        // The planner is only needed to Repair; without one a failing Step is simply a failure.
        let planner = if req.repair { planner_for(c).ok() } else { None };
        let repairer = planner.as_ref().map(|p| planner_repairer(p.as_ref(), req.repo, &c.url, log, cancel));
        let narrate = |i: usize, s: &d2d_types::plan::Step| obs.narrate(i, s);
        let on_progress = |p: &RunProgress| {
            obs.progress(&RecordProgress {
                setup: match p.setup {
                    SetupState::Passed => SetupStatus::Passed,
                    SetupState::Failed => SetupStatus::Failed,
                    SetupState::Pending | SetupState::Running => SetupStatus::Pending,
                },
                steps: p.steps.iter().copied().map(step_status).collect(),
            });
        };
        let on_take = |p: &Plan, i: usize, _: &d2d_run::takes::Take| obs.taken(i, p);
        let decide = |d: &RunDecision| match (step_or_actions(&d.repair.before), step_or_actions(&d.repair.after)) {
            (Ok(before), Ok(after)) => obs.decide(&RepairDecision { step: d.step as i32, before, after, failure: d.failure.clone() }),
            _ => false,
        };
        let on_repair = |r: &d2d_media::RepairRecord| {
            if let (Ok(before), Ok(after)) = (step_or_actions(&r.before), step_or_actions(&r.after)) {
                obs.repaired(&RunRepair { step: r.step as i32, before, after, accepted: r.accepted });
            }
        };
        let report = record_takes(
            plan,
            &RecordOptions {
                browser: req.browser,
                session: &session,
                ffmpeg: &ffmpeg,
                base_url: &c.url,
                out_width: req.out_width,
                log,
                dir: req.takes_dir,
                steps: req.steps,
                narrate: &narrate,
                repairer: repairer.as_deref(),
                attempts: req.attempts,
                cancel,
                on_progress: Some(&on_progress),
                on_take: Some(&on_take),
                decide: Some(&decide),
                on_repair: Some(&on_repair),
                open_app: None,
            },
        );
        if let Some(e) = session_error.borrow_mut().take() {
            return Err(e);
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        report
    }

    fn narrate_clip(&self, voice: &VoiceConfig, text: &str, base: &Path, cache_dir: &Path) -> Result<Clip> {
        let ffmpeg = FfmpegPath::resolve()?;
        let provider = create_voice_with(voice, &load_keys(), Some(ffmpeg));
        d2d_media::narrate_clip(provider.as_ref(), voice, text, base, Some(cache_dir))
    }

    fn join_takes(&self, plan: &Plan, takes_dir: &Path, clips: &[Clip], out: &Path) -> Result<Recording> {
        d2d_run::takes::join_takes(&FfmpegPath::resolve()?, plan, takes_dir, clips, out)
    }

    fn write_outputs(
        &self,
        plan: &Plan,
        rec: &Recording,
        clips: &[Clip],
        shots: &[Option<PathBuf>],
        out: &Path,
        work_dir: &Path,
    ) -> Result<Vec<PathBuf>> {
        d2d_media::write_outputs(&FfmpegPath::resolve()?, plan, rec, clips, shots, out, work_dir)
    }

    fn start_target_app(&self, url: &str, start: Option<&str>, cwd: &Path, log: &Log, cancel: &Cancel) -> Result<Box<dyn TargetApp>> {
        cancel.check()?;
        let app = d2d_run::server::start_target_app(url, start, cwd, log, APP_TIMEOUT_S)?;
        Ok(Box::new(App(Mutex::new(app))))
    }

    fn open_login(&self, name: &str, url: &str) -> Result<Box<dyn LoginWindow>> {
        let window = d2d_cdp::auth::open_login(name, url)?;
        Ok(Box::new(Login { window: Mutex::new(Some(window)), saved: Mutex::new(None) }))
    }

    fn open_live_page(&self, o: &LiveOptions) -> Result<Arc<dyn LivePage>> {
        d2d_live::open_live_page(o)
    }
}
