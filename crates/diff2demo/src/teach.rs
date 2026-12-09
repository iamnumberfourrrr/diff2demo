//! Three ways to a Plan that need no Live Page: Teach in a browser window the author drives (`teach`, with
//! `--talk` for a Talk-through), Import a recording or a test (`import`), and Rewrite a Plan by saying what to
//! change (`rewrite`). The Studio does the same through `RealEngine`, with the functions here.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use d2d_ai::author::{NarrationRequest, RewriteRequest, draft_narration, rewrite_plan};
use d2d_ai::planner::{Planner, create_planner, default_planner_config};
use d2d_live::{Watch, WatchOptions};
use d2d_media::ffmpeg::FfmpegPath;
use d2d_media::listen::{Listening, transcribe, transcriber_ready};
use d2d_run::produce::save_plan;
use d2d_types::config::ProjectConfig;
use d2d_types::plan::{Plan, validate_plan};
use d2d_types::taught::{CutBy, Spoken, Taught, plan_from_taught};
use d2d_types::user::load_keys;
use d2d_types::util::display_path;
use d2d_types::{Cancel, Error, Log, Result};

use crate::args::Flags;

/// The planner the config names, or the first one the author has a key or CLI for.
pub(crate) fn planner_for(config: &ProjectConfig) -> Result<Box<dyn Planner>> {
    let keys = load_keys();
    let cfg = match &config.planner {
        Some(c) => c.clone(),
        None => default_planner_config(&keys)?,
    };
    create_planner(&cfg, &keys)
}

/// `demos/feature.mp4` → `demos/feature.plan.json`.
fn plan_path(out: &Path) -> PathBuf {
    let s = out.to_string_lossy();
    let base = if s.to_ascii_lowercase().ends_with(".mp4") { &s[..s.len() - 4] } else { &s[..] };
    PathBuf::from(format!("{base}.plan.json"))
}

fn out_of(f: &Flags) -> Result<PathBuf> {
    Ok(std::path::absolute(f.out.as_deref().unwrap_or("demo.mp4"))?)
}

/// Steps (0-based) that have no Narration yet.
pub(crate) fn silent_steps(plan: &Plan) -> Vec<usize> {
    plan.steps.iter().enumerate().filter(|(_, s)| s.narration.trim().is_empty()).map(|(i, _)| i).collect()
}

/// Writes a Narration line for every Step that has none, with the planner. Without a planner, or when it fails,
/// the Plan is left as it is and the reason comes back: a taught Plan is worth keeping without its lines.
pub(crate) fn fill_narration(plan: &mut Plan, config: &ProjectConfig, repo: &Path, log: &Log, cancel: &Cancel) -> Option<String> {
    let steps = silent_steps(plan);
    if steps.is_empty() {
        return None;
    }
    let planner = match planner_for(config) {
        Ok(p) => p,
        Err(e) => return Some(e.0.lines().next().unwrap_or("No planner available").to_string()),
    };
    log(&format!("• Drafting Narration for {} Step{} …", steps.len(), if steps.len() == 1 { "" } else { "s" }));
    let lines = draft_narration(&NarrationRequest { planner: planner.as_ref(), repo, plan, steps: &steps, snapshot: None, log, cancel });
    match lines {
        Ok(lines) => {
            for n in lines {
                if let Some(s) = plan.steps.get_mut(n.step) {
                    s.narration = n.text;
                }
            }
            None
        }
        Err(e) => Some(e.0.lines().next().unwrap_or_default().to_string()),
    }
}

/// What the author is told about a taught session, beyond the Plan itself.
pub(crate) fn taught_notes(t: &Taught, cut: CutBy, plan: &Plan) -> Vec<String> {
    let mut notes = Vec::new();
    let n = plan.steps.len();
    let steps = format!("{n} Step{}", if n == 1 { "" } else { "s" });
    notes.push(match cut {
        CutBy::Speech => format!("{steps}, cut where you paused speaking; your words are the Narration"),
        CutBy::Marks => format!("{steps}, cut where you pressed New Step"),
        CutBy::Pauses => format!("{steps}, cut at your pauses and page changes"),
    });
    if t.ignored_clicks > 0 {
        notes.push(format!(
            "{} click{} on things that do nothing (blank space, plain text) left out",
            t.ignored_clicks,
            if t.ignored_clicks == 1 { " was" } else { "s were" }
        ));
    }
    if t.has_secret() {
        notes.push(
            "You typed a password: it is in the Plan file as plain text. Better: save an Auth Profile (diff2demo auth login <name>), set \"authProfile\", and teach again from a signed-in page"
                .into(),
        );
    }
    notes
}

/// The Plan of a taught session, checked as a draft (Narration may still be missing).
pub(crate) fn taught_plan(title: &str, t: &Taught, speech: Option<&[Spoken]>) -> Result<(Plan, CutBy)> {
    if t.actions.is_empty() {
        return Err(Error::new("Nothing was taught: no click, typing or scroll was seen in the window"));
    }
    let (plan, cut) = plan_from_taught(title, t, speech);
    let plan = validate_plan(&serde_json::to_value(&plan).map_err(|e| Error(e.to_string()))?, true)?;
    Ok((plan, cut))
}

/// Stops the Target App we started, however the command ends.
struct App(d2d_run::server::TargetApp);

impl Drop for App {
    fn drop(&mut self) {
        self.0.stop();
    }
}

static TALKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A browser window being watched, with the microphone when it is a Talk-through. The CLI's `teach` and the
/// Studio's "Show it in a browser" are both this.
pub(crate) struct Session {
    watch: Watch,
    listening: Mutex<Option<Listening>>,
    config: ProjectConfig,
}

impl Session {
    /// Opens the window on `start_path`. Everything a Talk-through needs is checked before the window opens, so
    /// the author never shows a Demo that cannot be written down afterwards.
    pub(crate) fn open(config: &ProjectConfig, start_path: &str, talk: bool) -> Result<Session> {
        if config.app.as_ref().is_some_and(|a| a.platform.is_native()) {
            return Err(Error::new("Teaching in a browser window is for web apps; for a phone app, Teach on the Live Page in the Studio"));
        }
        let ffmpeg = if talk {
            transcriber_ready(config.transcriber.as_ref(), &load_keys())?;
            Some(FfmpegPath::resolve()?)
        } else {
            None
        };
        let browser = config.browser.clone().unwrap_or_default();
        let watch = Watch::open(&WatchOptions { browser: &browser, auth_profile: config.auth_profile.as_deref(), base_url: &config.url, start_path })?;
        let listening = match &ffmpeg {
            Some(bin) => {
                let n = TALKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let wav = std::env::temp_dir().join(format!("diff2demo-talk-{}-{n}.wav", std::process::id()));
                Some(Listening::start(bin, &wav)?)
            }
            None => None,
        };
        Ok(Session { watch, listening: Mutex::new(listening), config: config.clone() })
    }

    /// Actions taught so far, the Step the author is on (from 1), and whether they pressed Done or closed the tab.
    pub(crate) fn status(&self) -> (usize, usize, bool) {
        let (actions, step) = self.watch.counts();
        (actions, step, self.watch.is_done())
    }

    /// Stops watching (and listening), and returns the Plan and what the author should know about it. Steps have
    /// Narration only after a Talk-through.
    pub(crate) fn finish(&self, title: &str, log: &Log) -> Result<(Plan, Vec<String>)> {
        let listening = self.listening.lock().unwrap_or_else(|e| e.into_inner()).take();
        let offset_ms = listening.as_ref().map(|l| l.started().saturating_duration_since(self.watch.started()).as_millis() as u64);
        let taught = self.watch.finish();
        let speech = match listening {
            Some(l) => {
                let file = l.stop()?;
                log("• Writing down what you said …");
                let spoken = transcribe(self.config.transcriber.as_ref(), &load_keys(), &file, offset_ms.unwrap_or(0));
                let _ = std::fs::remove_file(&file);
                Some(spoken?)
            }
            None => None,
        };
        let (plan, cut) = taught_plan(title, &taught, speech.as_deref())?;
        let notes = taught_notes(&taught, cut, &plan);
        Ok((plan, notes))
    }

    /// Closes the window and stops listening; what was taught is thrown away.
    pub(crate) fn cancel(&self) {
        if let Some(l) = self.listening.lock().unwrap_or_else(|e| e.into_inner()).take()
            && let Ok(file) = l.stop()
        {
            let _ = std::fs::remove_file(file);
        }
        let _ = self.watch.finish();
    }
}

pub fn teach(repo: &Path, f: &Flags) -> Result<u8> {
    let config = crate::args::settings(f, crate::load(repo)?, repo)?;
    let out = out_of(f)?;
    let plan_file = plan_path(&out);
    let log = crate::println_log();
    let cancel = Cancel::new();
    let _app = App(d2d_run::server::start_target_app(&config.url, config.start.as_deref(), repo, &log, 90)?);
    let session = Session::open(&config, f.start_path.as_deref().unwrap_or("/"), f.talk)?;
    println!("Show the Demo in the browser window, the way a viewer should see it.");
    if f.talk {
        println!("  Say what you are showing as you go: each thing you say becomes a Step and its Narration.");
    } else {
        println!("  Press New Step in the page when you move on to the next thing to show.");
    }
    println!("  Press Done in the page when you have finished (or Enter here, or close the tab).");

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        let _ = tx.send(());
    });
    while rx.try_recv().is_err() && !session.status().2 {
        std::thread::sleep(Duration::from_millis(200));
    }
    let title = f.title.clone().unwrap_or_else(|| title_from(&plan_file));
    let (mut plan, notes) = session.finish(&title, &log)?;
    drop(session);
    for n in notes {
        println!("  {n}");
    }
    let why_silent = fill_narration(&mut plan, &config, repo, &log, &cancel);
    save_plan(&plan_file, &plan)?;
    println!("✓ Plan     {}", display_path(&plan_file));
    if let Some(why) = why_silent {
        println!("  {} without Narration ({why}).", plural_steps(silent_steps(&plan).len()));
        println!("  Write the lines in the Plan file or in the Studio, then film it: diff2demo --plan {}", display_path(&plan_file));
        return Ok(0);
    }
    if f.no_film {
        println!("  Film it: diff2demo --plan {}", display_path(&plan_file));
        return Ok(0);
    }
    let mut film = f.clone();
    film.plan = Some(plan_file.to_string_lossy().into_owned());
    film.out = Some(out.to_string_lossy().into_owned());
    crate::render(false, repo, &film)
}

fn plural_steps(n: usize) -> String {
    format!("{n} Step{}", if n == 1 { " is" } else { "s are" })
}

/// `demos/export-report.plan.json` → `Export report`.
fn title_from(plan_file: &Path) -> String {
    let name = plan_file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.strip_suffix(".plan.json").unwrap_or(&name).replace(['-', '_'], " ");
    let mut chars = stem.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Demo".into(),
    }
}

pub fn import(rest: &[String], repo: &Path, f: &Flags) -> Result<()> {
    let [file] = rest else {
        return Err(Error::new("import needs one file: a Chrome Recorder export (.json), a Playwright test or a Cypress test"));
    };
    let text = std::fs::read_to_string(file).map_err(|e| Error(format!("Could not read {file}: {e}")))?;
    let config = crate::args::settings(f, crate::load(repo)?, repo).ok();
    let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file.clone());
    let mut got = d2d_ai::import::import(&name, &text, config.as_ref().map(|c| c.url.as_str()))?;
    if let Some(t) = &f.title {
        got.plan.title = t.clone();
    }
    let plan_file = match &f.out {
        Some(_) => plan_path(&out_of(f)?),
        None => {
            let stem = name.split('.').next().unwrap_or("demo");
            std::path::absolute(format!("{stem}.plan.json"))?
        }
    };
    println!("• Read {name} as a {}: {} Step{}", got.source, got.plan.steps.len(), if got.plan.steps.len() == 1 { "" } else { "s" });
    for n in &got.notes {
        println!("  note: {n}");
    }
    if let (Some(origin), Some(c)) = (&got.origin, &config)
        && !c.url.starts_with(origin.as_str())
    {
        println!("  note: it was made on {origin}; the Plan will be filmed on {}", c.url);
    }
    let why_silent = match &config {
        Some(c) => fill_narration(&mut got.plan, c, repo, &crate::println_log(), &Cancel::new()),
        None => (!silent_steps(&got.plan).is_empty()).then(|| "no diff2demo.config.json here".to_string()),
    };
    save_plan(&plan_file, &got.plan)?;
    println!("✓ Plan     {}", display_path(&plan_file));
    if let Some(why) = why_silent {
        println!("  {} without Narration ({why}). Write the lines in the Plan file or in the Studio first.", plural_steps(silent_steps(&got.plan).len()));
    }
    println!("  Film it: diff2demo --plan {}", display_path(&plan_file));
    Ok(())
}

/// The Target App's pages as the planner should see them for a Rewrite: best effort, since a Rewrite that only
/// removes or rewords needs no page at all.
pub(crate) fn rewrite_snapshot(config: &ProjectConfig, plan: &Plan, repo: &Path, log: &Log) -> Option<String> {
    if config.app.as_ref().is_some_and(|a| a.platform.is_native()) {
        return None;
    }
    let _app = App(d2d_run::server::start_target_app(&config.url, config.start.as_deref(), repo, log, 90).ok()?);
    let browser = config.browser.clone().unwrap_or_default();
    let auth = match config.auth_profile.as_deref() {
        Some(name) if browser.source != d2d_types::config::BrowserSource::Attach => d2d_cdp::auth::load_profile(name).ok(),
        _ => None,
    };
    let opts = d2d_cdp::browser::SessionOptions {
        viewport: config.effective_viewport(),
        auth,
        device: config.device_preset().ok().flatten(),
        ..Default::default()
    };
    let start = format!("{}{}", config.url.trim_end_matches('/'), plan.start_path);
    d2d_cdp::snapshot::explore_pages(&browser, opts, &start, &|_| {}).ok()
}

/// One Rewrite of `plan`, with the planner the config names.
pub(crate) fn rewrite_with(config: &ProjectConfig, repo: &Path, plan: &Plan, say: &str, log: &Log, cancel: &Cancel) -> Result<Plan> {
    let planner = planner_for(config)?;
    let snapshot = rewrite_snapshot(config, plan, repo, log);
    log("• Rewriting the Plan …");
    rewrite_plan(&RewriteRequest {
        planner: planner.as_ref(),
        repo,
        plan,
        say,
        base_url: &config.url,
        app: config.app.as_ref(),
        snapshot: snapshot.as_deref(),
        log,
        cancel,
    })
}

/// A Step's Narration, or how many Actions it has when it says nothing yet.
fn said(s: &d2d_types::plan::Step) -> String {
    if s.narration.trim().is_empty() {
        format!("(no Narration, {} Action{})", s.actions.len(), if s.actions.len() == 1 { "" } else { "s" })
    } else {
        s.narration.clone()
    }
}

/// One line per difference between two Plans, in the author's Step numbers.
pub(crate) fn changes(before: &Plan, after: &Plan) -> Vec<String> {
    let mut out = Vec::new();
    if before.title != after.title {
        out.push(format!("Title: {}", after.title));
    }
    let kept: Vec<Option<usize>> = after.steps.iter().map(|s| before.steps.iter().position(|b| b == s)).collect();
    for (i, s) in before.steps.iter().enumerate() {
        if !after.steps.contains(s) && !after.steps.iter().any(|a| a.narration == s.narration || (!s.actions.is_empty() && a.actions == s.actions)) {
            out.push(format!("Removed Step {}: {}", i + 1, said(s)));
        }
    }
    for (i, s) in after.steps.iter().enumerate() {
        match kept[i] {
            Some(was) if was == i => {}
            Some(was) => out.push(format!("Step {} was Step {}", i + 1, was + 1)),
            None => {
                let twin = before.steps.iter().position(|b| b.narration == s.narration || (!s.actions.is_empty() && b.actions == s.actions));
                match twin {
                    Some(was) if before.steps[was].narration != s.narration => out.push(format!("Step {}: new Narration: {}", i + 1, s.narration)),
                    Some(_) => out.push(format!("Step {}: Actions changed", i + 1)),
                    None => out.push(format!("New Step {}: {}", i + 1, said(s))),
                }
            }
        }
    }
    if before.setup != after.setup {
        out.push("Setup changed".into());
    }
    out
}

pub fn rewrite(rest: &[String], repo: &Path, f: &Flags) -> Result<()> {
    let Some(file) = &f.plan else {
        return Err(Error::new("rewrite needs --plan file.plan.json and what to change, e.g. diff2demo rewrite --plan demo.plan.json \"skip Step 3\""));
    };
    let say = rest.join(" ");
    if say.trim().is_empty() {
        return Err(Error::new("Say what to change, e.g. diff2demo rewrite --plan demo.plan.json \"skip Step 3\""));
    }
    let file = std::path::absolute(file)?;
    let text = std::fs::read_to_string(&file).map_err(|e| Error(format!("Could not read {}: {e}", display_path(&file))))?;
    let plan = validate_plan(&serde_json::from_str(&text).map_err(|e| Error(e.to_string()))?, true)?;
    let config = crate::args::settings(f, crate::load(repo)?, repo)?;
    let log = crate::println_log();
    let after = rewrite_with(&config, repo, &plan, &say, &log, &Cancel::new())?;
    let diff = changes(&plan, &after);
    if diff.is_empty() {
        println!("Nothing changed: the planner returned the same Plan.");
        return Ok(());
    }
    save_plan(&file, &after)?;
    for d in &diff {
        println!("  {d}");
    }
    println!("✓ Plan     {}", display_path(&file));
    println!("  Film it: diff2demo --plan {}  (Steps that did not change keep their Takes)", display_path(&file));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plan(steps: serde_json::Value) -> Plan {
        validate_plan(&json!({"version": 2, "title": "T", "startPath": "/", "steps": steps}), true).unwrap()
    }

    #[test]
    fn a_rewrite_is_told_in_step_numbers() {
        let a = plan(json!([
            {"narration": "One.", "actions": [{"action": "goto", "path": "/a"}]},
            {"narration": "Two.", "actions": [{"action": "click", "selector": "#b"}]},
            {"narration": "Three.", "actions": [{"action": "click", "selector": "#c"}]}
        ]));
        let b = plan(json!([
            {"narration": "One.", "actions": [{"action": "goto", "path": "/a"}]},
            {"narration": "Third, reworded.", "actions": [{"action": "click", "selector": "#c"}]},
            {"narration": "Four.", "actions": [{"action": "click", "selector": "#d"}]}
        ]));
        assert_eq!(changes(&a, &b), ["Removed Step 2: Two.", "Step 2: new Narration: Third, reworded.", "New Step 3: Four."]);
        assert!(changes(&a, &a).is_empty());
    }

    #[test]
    fn names() {
        assert_eq!(plan_path(Path::new("demos/export-report.mp4")), Path::new("demos/export-report.plan.json"));
        assert_eq!(title_from(Path::new("demos/export-report.plan.json")), "Export report");
    }
}
