//! The local run ledger: one JSON line per planning, filming or rendering run, appended to
//! `<user dir>/ledger.jsonl`, read back by `diff2demo stats`. It is how the product's north star (share of Demos
//! publishable with at most one manual edit) is measured without telemetry: the file never leaves the machine and
//! deleting it clears the history. Nothing in it identifies a person or holds a Plan's text.
//!
//! A ledger problem must never fail a run: [`record`] swallows errors after writing one line to stderr.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plan::Plan;
use crate::user::user_dir;
use crate::util::now_millis;

/// What one ledger line describes.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A Plan was written by the planner.
    #[default]
    Plan,
    /// Steps were filmed into Takes (Studio; the CLI films and renders in one run).
    Film,
    /// A Demo was written from its Takes (the CLI's `render` also films).
    Render,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    #[default]
    Planned,
    /// Every Step of this run was filmed, or the Demo was written.
    Rendered,
    /// A Step could not be filmed, or the run stopped on an error.
    Failed,
    /// The author cancelled the run.
    Abandoned,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Epoch milliseconds when the run ended.
    pub at: u64,
    pub kind: Kind,
    pub outcome: Outcome,
    /// `cli` or `studio`.
    pub surface: String,
    /// What a Demo is across runs: the Studio's Demo id, or the CLI's output path. Later runs of the same Demo
    /// replace earlier ones in `stats`.
    pub demo: String,
    /// The binary's version.
    pub version: String,
    /// The planner provider id (`claude-code`, `anthropic`, …) when one took part.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub provider: Option<String>,
    /// Steps in the Plan.
    pub steps: u32,
    /// Steps that failed and had a Repair proposed, and how many of those were filmed afterwards.
    pub repair_needed: u32,
    pub repair_recovered: u32,
    /// Steps that differ from the planner's own Plan (author edits and accepted Repairs). Rendered runs only; absent
    /// when there is no planner's Plan to compare with (a Blank Demo, a hand-written Plan).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub edited_steps: Option<u32>,
    /// The first Step (0-based, -1 for Setup) that could not be filmed.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub failed_step: Option<i64>,
    /// Wall time spent filming, milliseconds.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub filming_ms: Option<u64>,
    /// Wall time of the whole run, milliseconds.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub wall_ms: Option<u64>,
    /// Length of the Demo, milliseconds. Rendered runs only.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub demo_ms: Option<u64>,
}

impl Entry {
    pub fn new(kind: Kind, outcome: Outcome, surface: &str, demo: &str) -> Entry {
        Entry {
            at: now_millis(),
            kind,
            outcome,
            surface: surface.to_string(),
            demo: demo.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            ..Entry::default()
        }
    }
}

pub fn ledger_path() -> PathBuf {
    user_dir().join("ledger.jsonl")
}

/// Appends one line to the ledger. Never fails the caller: a problem is reported on stderr and dropped.
pub fn record(entry: &Entry) {
    if let Err(e) = append_to(&ledger_path(), entry) {
        eprintln!("(could not write the run ledger: {e})");
    }
}

pub fn append_to(file: &Path, entry: &Entry) -> std::io::Result<()> {
    let mut line = serde_json::to_string(entry).map_err(std::io::Error::other)?;
    line.push('\n');
    // One write of one whole line: concurrent runs (Studio jobs, a CLI beside the Studio) cannot interleave inside
    // a line on an append-mode file.
    OpenOptions::new().create(true).append(true).open(file)?.write_all(line.as_bytes())
}

/// Every well-formed line of the ledger, oldest first. Lines that do not parse (a newer version's, a torn write)
/// are skipped, not errors. A missing file is an empty ledger.
pub fn read_from(file: &Path) -> std::io::Result<Vec<Entry>> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
}

// ---- the planner's own Plan, kept to measure edits against ----

/// The Plan as the planner wrote it, saved beside the Plan that the author then edits.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Baseline {
    pub provider: String,
    pub plan: Plan,
}

pub fn save_baseline(file: &Path, b: &Baseline) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(b).map_err(std::io::Error::other)?;
    text.push('\n');
    std::fs::write(file, text)
}

/// `None` when there is no baseline or it cannot be read: such a Demo is simply not comparable.
pub fn load_baseline(file: &Path) -> Option<Baseline> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// The baseline file that goes with a Plan file: `x.plan.json` → `x.planned.json`.
pub fn baseline_beside(plan_file: &Path) -> PathBuf {
    let name = plan_file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.strip_suffix(".plan.json").or_else(|| name.strip_suffix(".json")).unwrap_or(&name);
    plan_file.with_file_name(format!("{stem}.planned.json"))
}

/// A Step with Fingerprints removed: what the planner wrote and the author sees, without the observations the
/// recorder adds on its own.
fn signature(step: &crate::plan::Step) -> String {
    fn strip(v: Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(
                m.into_iter().filter(|(k, _)| k != "fingerprint" && k != "toFingerprint").map(|(k, x)| (k, strip(x))).collect(),
            ),
            Value::Array(a) => Value::Array(a.into_iter().map(strip).collect()),
            other => other,
        }
    }
    let v = serde_json::to_value(step).unwrap_or(Value::Null);
    strip(v).to_string()
}

/// How many Steps differ between the planner's Plan and the final one: the larger Plan's length minus the longest
/// run of Steps (not necessarily adjacent) that both share, in order. A reworded Step, an inserted Step and a
/// deleted Step each count 1; Fingerprints and Setup are ignored.
pub fn edited_steps(planned: &Plan, finalp: &Plan) -> u32 {
    let a: Vec<String> = planned.steps.iter().map(signature).collect();
    let b: Vec<String> = finalp.steps.iter().map(signature).collect();
    let mut prev = vec![0u32; b.len() + 1];
    for x in &a {
        let mut cur = vec![0u32; b.len() + 1];
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if x == y { prev[j] + 1 } else { prev[j + 1].max(cur[j]) };
        }
        prev = cur;
    }
    a.len().max(b.len()) as u32 - prev[b.len()]
}

// ---- what `stats` prints ----

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStats {
    pub rendered: u32,
    pub comparable: u32,
    pub publishable: u32,
    pub repair_needed: u32,
    pub repair_recovered: u32,
    pub failed_runs: u32,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub entries: u32,
    pub since: Option<u64>,
    /// Distinct Demos whose latest render run succeeded.
    pub rendered: u32,
    /// Of those, the ones with a planner's Plan to compare with (the denominator of the north star).
    pub comparable: u32,
    /// Comparable Demos with at most one Step differing from the planner's Plan: **the north star's numerator**.
    pub publishable: u32,
    /// Comparable Demos with no Step differing.
    pub zero_edit: u32,
    pub repair_needed: u32,
    pub repair_recovered: u32,
    /// Runs that ended without a Demo or Take: a Step failed or an error stopped them.
    pub failed_runs: u32,
    pub abandoned_runs: u32,
    pub median_filming_s: Option<f64>,
    /// Median of (wall time of a rendering run ÷ length of its Demo in minutes), seconds per Demo minute.
    pub median_wall_s_per_demo_min: Option<f64>,
    pub by_provider: BTreeMap<String, ProviderStats>,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

pub fn summarize(entries: &[Entry]) -> Stats {
    let mut s = Stats { entries: entries.len() as u32, since: entries.iter().map(|e| e.at).min(), ..Stats::default() };
    // The latest rendering run of each Demo is the Demo as it stands.
    let mut latest: BTreeMap<&str, &Entry> = BTreeMap::new();
    for e in entries.iter().filter(|e| e.kind == Kind::Render && e.outcome == Outcome::Rendered) {
        let slot = latest.entry(e.demo.as_str()).or_insert(e);
        if e.at >= slot.at {
            *slot = e;
        }
    }
    let mut filming = Vec::new();
    let mut pace = Vec::new();
    for e in entries {
        let provider = e.provider.clone().unwrap_or_else(|| "unknown".into());
        let p = s.by_provider.entry(provider).or_default();
        if e.kind != Kind::Plan {
            s.repair_needed += e.repair_needed;
            s.repair_recovered += e.repair_recovered;
            p.repair_needed += e.repair_needed;
            p.repair_recovered += e.repair_recovered;
        }
        match e.outcome {
            Outcome::Failed => {
                s.failed_runs += 1;
                p.failed_runs += 1;
            }
            Outcome::Abandoned => s.abandoned_runs += 1,
            _ => {}
        }
        if e.kind != Kind::Plan && let Some(ms) = e.filming_ms {
            filming.push(ms as f64 / 1000.0);
        }
        // Only a run that filmed is a whole render; one that only joined Takes says nothing about pace.
        if e.kind == Kind::Render && e.outcome == Outcome::Rendered && e.filming_ms.is_some() && let (Some(wall), Some(demo)) = (e.wall_ms, e.demo_ms)
            && demo > 0
        {
            pace.push(wall as f64 / 1000.0 / (demo as f64 / 60_000.0));
        }
    }
    for e in latest.values() {
        let p = s.by_provider.entry(e.provider.clone().unwrap_or_else(|| "unknown".into())).or_default();
        s.rendered += 1;
        p.rendered += 1;
        if let Some(n) = e.edited_steps {
            s.comparable += 1;
            p.comparable += 1;
            if n <= 1 {
                s.publishable += 1;
                p.publishable += 1;
            }
            if n == 0 {
                s.zero_edit += 1;
            }
        }
    }
    s.median_filming_s = median(filming);
    s.median_wall_s_per_demo_min = median(pace);
    s.by_provider.retain(|_, p| *p != ProviderStats::default());
    s
}

fn pct(n: u32, d: u32) -> String {
    if d == 0 { "n/a".into() } else { format!("{:.0} %", n as f64 * 100.0 / d as f64) }
}

pub fn render_text(s: &Stats, file: &Path) -> String {
    if s.entries == 0 {
        return format!("No runs recorded yet ({}). Plan or render a Demo, then run `diff2demo stats` again.\n", file.display());
    }
    let mut o = format!("Run ledger {}  ({} runs)\n\n", file.display(), s.entries);
    o += &format!("Demos rendered                       {}\n", s.rendered);
    o += &format!(
        "  with the planner's Plan to compare  {}\n  publishable (at most 1 Step edited)  {} of {}  = {}   <- north star\n  zero edits                           {} of {}  = {}\n",
        s.comparable,
        s.publishable,
        s.comparable,
        pct(s.publishable, s.comparable),
        s.zero_edit,
        s.comparable,
        pct(s.zero_edit, s.comparable),
    );
    o += &format!("Repair: Steps that needed one         {}  recovered {}  = {}\n", s.repair_needed, s.repair_recovered, pct(s.repair_recovered, s.repair_needed));
    o += &format!("Runs that failed / were cancelled      {} / {}\n", s.failed_runs, s.abandoned_runs);
    if let Some(m) = s.median_filming_s {
        o += &format!("Median filming time                    {m:.1} s\n");
    }
    if let Some(m) = s.median_wall_s_per_demo_min {
        o += &format!("Median render wall time per Demo minute {m:.0} s\n");
    }
    if !s.by_provider.is_empty() {
        o += "\nBy planner\n";
        for (name, p) in &s.by_provider {
            o += &format!(
                "  {name:<22} rendered {:>3}  publishable {:>3} of {:<3} ({})  repair {} of {}  failed runs {}\n",
                p.rendered,
                p.publishable,
                p.comparable,
                pct(p.publishable, p.comparable),
                p.repair_recovered,
                p.repair_needed,
                p.failed_runs
            );
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Action, Step};

    fn step(narration: &str, selector: &str) -> Step {
        Step { narration: narration.into(), actions: vec![Action::Goto { path: selector.into() }] }
    }

    fn plan(steps: Vec<Step>) -> Plan {
        let mut p = Plan::new("t", "/");
        p.steps = steps;
        p
    }

    fn render(demo: &str, at: u64, provider: &str, edited: Option<u32>) -> Entry {
        Entry {
            at,
            kind: Kind::Render,
            outcome: Outcome::Rendered,
            demo: demo.into(),
            provider: Some(provider.into()),
            edited_steps: edited,
            ..Entry::default()
        }
    }

    #[test]
    fn a_plan_with_no_changes_has_no_edited_steps() {
        let a = plan(vec![step("one", "/a"), step("two", "/b")]);
        assert_eq!(edited_steps(&a, &a.clone()), 0);
    }

    #[test]
    fn a_reworded_inserted_or_deleted_step_each_count_one() {
        let a = plan(vec![step("one", "/a"), step("two", "/b"), step("three", "/c")]);
        assert_eq!(edited_steps(&a, &plan(vec![step("one", "/a"), step("TWO", "/b"), step("three", "/c")])), 1);
        assert_eq!(edited_steps(&a, &plan(vec![step("new", "/n"), step("one", "/a"), step("two", "/b"), step("three", "/c")])), 1);
        assert_eq!(edited_steps(&a, &plan(vec![step("one", "/a"), step("three", "/c")])), 1);
        assert_eq!(edited_steps(&a, &plan(vec![step("one", "/a"), step("x", "/x"), step("y", "/y")])), 2);
    }

    #[test]
    fn fingerprints_the_recorder_adds_are_not_edits() {
        let planned = plan(vec![Step {
            narration: "Save".into(),
            actions: vec![Action::Click { selector: "#save".into(), fingerprint: None, at: None, wait_for: None, modifiers: None, double: None }],
        }]);
        let mut filmed = planned.clone();
        if let Action::Click { fingerprint, .. } = &mut filmed.steps[0].actions[0] {
            *fingerprint = Some(crate::plan::Fingerprint {
                role: Some("button".into()),
                name: Some("Save".into()),
                text: None,
                test_id: None,
                tag: "button".into(),
                rect: Default::default(),
            });
        }
        assert_ne!(planned, filmed);
        assert_eq!(edited_steps(&planned, &filmed), 0);
    }

    #[test]
    fn the_north_star_counts_the_latest_render_of_each_demo_and_skips_incomparable_ones() {
        let entries = vec![
            render("a", 1, "claude-code", Some(4)), // superseded by the later render of "a"
            render("a", 2, "claude-code", Some(1)),
            render("b", 3, "claude-code", Some(0)),
            render("c", 4, "anthropic", Some(3)),
            render("d", 5, "anthropic", None), // a Blank Demo: no planner's Plan
        ];
        let s = summarize(&entries);
        assert_eq!((s.rendered, s.comparable, s.publishable, s.zero_edit), (4, 3, 2, 1));
        assert_eq!(s.by_provider["claude-code"].publishable, 2);
        assert_eq!((s.by_provider["anthropic"].comparable, s.by_provider["anthropic"].publishable), (1, 0));
    }

    #[test]
    fn repair_recovery_and_failures_are_counted_per_provider() {
        let film = Entry {
            kind: Kind::Film,
            outcome: Outcome::Failed,
            provider: Some("openrouter".into()),
            repair_needed: 2,
            repair_recovered: 1,
            failed_step: Some(3),
            ..Entry::default()
        };
        let s = summarize(&[film]);
        assert_eq!((s.repair_needed, s.repair_recovered, s.failed_runs), (2, 1, 1));
        assert_eq!(s.by_provider["openrouter"].failed_runs, 1);
    }

    #[test]
    fn render_pace_is_wall_seconds_per_demo_minute() {
        let mut e = render("a", 1, "x", Some(0));
        e.wall_ms = Some(90_000);
        e.filming_ms = Some(70_000);
        e.demo_ms = Some(60_000);
        assert_eq!(summarize(&[e]).median_wall_s_per_demo_min, Some(90.0));
    }

    #[test]
    fn the_ledger_round_trips_and_skips_lines_it_cannot_read() {
        let dir = std::env::temp_dir().join(format!("d2d-ledger-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ledger.jsonl");
        let _ = std::fs::remove_file(&file);
        assert!(read_from(&file).unwrap().is_empty());
        let e = render("a", 7, "claude-code", Some(1));
        append_to(&file, &e).unwrap();
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"not json\n{\"future\":true}\n").unwrap();
        append_to(&file, &e).unwrap();
        let got = read_from(&file).unwrap();
        assert_eq!(got, vec![e.clone(), e]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_baseline_sits_beside_its_plan() {
        assert_eq!(baseline_beside(Path::new("/o/feature.plan.json")), PathBuf::from("/o/feature.planned.json"));
        assert_eq!(baseline_beside(Path::new("/o/custom.json")), PathBuf::from("/o/custom.planned.json"));
    }
}
