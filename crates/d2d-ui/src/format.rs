//! Port of `packages/studio/src/lib/format.ts`: relative times, byte/second sizes, and the state labels.
//!
//! Times are epoch milliseconds (`f64`, as `Date` gives them). The browser parses ISO strings and formats locale
//! dates; those two are injected so these functions stay testable on the host.

use d2d_api::{DemoState, Job, JobState};

/// JS `toFixed(1)` for the non-negative values the UI shows. Rust rounds exact ties to even (0.25 → "0.2") while
/// JS rounds them up (→ "0.3"); the Studio's sizes hit exact ties (1280 B = 1.25 KB), so round half up explicitly.
pub fn fixed1(x: f64) -> String {
    let tenths = (x * 10.0).round() as u64;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// Relative time ("just now", "5 min ago", "3 d ago"); `date` renders anything older than 30 days.
///
/// The thresholds are the TS ones: under 45 s is "just now", minutes round to the nearest, and from 30 days on
/// the absolute date is shown instead (the browser supplies it, with the locale).
pub fn ago(then_ms: f64, now_ms: f64, date: impl FnOnce() -> String) -> String {
    let s = ((now_ms - then_ms) / 1000.0).round().max(0.0);
    if s < 45.0 {
        return "just now".into();
    }
    let m = (s / 60.0).round();
    if m < 60.0 {
        return format!("{m} min ago");
    }
    let h = (m / 60.0).round();
    if h < 24.0 {
        return format!("{h} h ago");
    }
    let d = (h / 24.0).round();
    if d < 30.0 { format!("{d} d ago") } else { date() }
}

/// Byte count as B, KB or MB (binary units, one decimal from KB up).
pub fn bytes(n: f64) -> String {
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{} KB", fixed1(n / 1024.0))
    } else {
        format!("{} MB", fixed1(n / 1024.0 / 1024.0))
    }
}

/// Seconds with one decimal, e.g. "2.5 s".
pub fn seconds(s: f64) -> String {
    format!("{} s", fixed1(s))
}

pub fn demo_state_label(state: DemoState) -> &'static str {
    match state {
        DemoState::Planning => "Planning",
        DemoState::Draft => "Draft",
        DemoState::Recording => "Recording",
        DemoState::NeedsRepairDecision => "Repair proposed",
        DemoState::Recorded => "Recorded",
        DemoState::Rendering => "Rendering",
        DemoState::Rendered => "Rendered",
        DemoState::Error => "Error",
    }
}

pub fn job_state_label(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "Queued",
        JobState::Running => "Running",
        JobState::Waiting => "Waiting",
        JobState::Done => "Done",
        JobState::Failed => "Failed",
        JobState::Cancelled => "Cancelled",
    }
}

/// A job still owns work (queued, running or waiting for input).
pub fn is_active(state: JobState) -> bool {
    matches!(state, JobState::Queued | JobState::Running | JobState::Waiting)
}

/// States where a job or a Repair decision owns the Demo; its Plan is read-only in the Studio.
pub fn is_locked_state(state: DemoState) -> bool {
    matches!(
        state,
        DemoState::Planning | DemoState::Recording | DemoState::NeedsRepairDecision | DemoState::Rendering
    )
}

/// Badge tone: red for failure or correction, green when every Step is filmed, neutral while running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Passed,
    Failed,
    Live,
}

pub fn state_tone(state: DemoState) -> Option<Tone> {
    match state {
        DemoState::Recorded | DemoState::Rendered => Some(Tone::Passed),
        DemoState::NeedsRepairDecision | DemoState::Error => Some(Tone::Failed),
        DemoState::Planning | DemoState::Recording | DemoState::Rendering => Some(Tone::Live),
        DemoState::Draft => None,
    }
}

impl Tone {
    /// The class name the stylesheet keys on (`.badge[data-tone=...]`).
    pub fn as_str(self) -> &'static str {
        match self {
            Tone::Passed => "passed",
            Tone::Failed => "failed",
            Tone::Live => "live",
        }
    }
}

/// A job-log line without its leading `•` bullet (TS `cleanLine`). Other lines, indent included, pass unchanged.
pub fn clean_line(line: &str) -> &str {
    match line.trim_start().strip_prefix('•') {
        Some(rest) => rest.trim_start(),
        None => line,
    }
}

/// The one line a job shows beside its state: the newest progress message (bullet stripped), else the state label.
pub fn live_line(job: &Job) -> String {
    match job.progress.as_ref().and_then(|p| p.message.as_deref()) {
        Some(message) => clean_line(message).to_owned(),
        None => job_state_label(job.state).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_700_000_000_000.0;

    fn ago_at(secs: f64) -> String {
        ago(NOW - secs * 1000.0, NOW, || "DATE".into())
    }

    #[test]
    fn ago_thresholds() {
        assert_eq!(ago_at(0.0), "just now");
        assert_eq!(ago_at(44.0), "just now");
        assert_eq!(ago_at(45.0), "1 min ago");
        assert_eq!(ago_at(90.0), "2 min ago");
        assert_eq!(ago_at(59.0 * 60.0), "59 min ago");
        assert_eq!(ago_at(60.0 * 60.0), "1 h ago");
        assert_eq!(ago_at(23.0 * 3600.0), "23 h ago");
        assert_eq!(ago_at(24.0 * 3600.0), "1 d ago");
        assert_eq!(ago_at(29.0 * 86400.0), "29 d ago");
        assert_eq!(ago_at(30.0 * 86400.0), "DATE");
    }

    #[test]
    fn ago_future_timestamps_clamp_to_now() {
        assert_eq!(ago(NOW + 60_000.0, NOW, || "DATE".into()), "just now");
    }

    #[test]
    fn bytes_units() {
        assert_eq!(bytes(0.0), "0 B");
        assert_eq!(bytes(1023.0), "1023 B");
        assert_eq!(bytes(1024.0), "1.0 KB");
        assert_eq!(bytes(1280.0), "1.3 KB", "exact tie rounds up like JS toFixed");
        assert_eq!(bytes(1024.0 * 1024.0 - 1.0), "1024.0 KB");
        assert_eq!(bytes(1024.0 * 1024.0), "1.0 MB");
        assert_eq!(bytes(90_104.0), "88.0 KB");
    }

    #[test]
    fn seconds_one_decimal() {
        assert_eq!(seconds(2.0), "2.0 s");
        assert_eq!(seconds(2.25), "2.3 s");
        assert_eq!(seconds(0.04), "0.0 s");
    }

    #[test]
    fn locked_and_tone() {
        assert!(is_locked_state(DemoState::NeedsRepairDecision));
        assert!(!is_locked_state(DemoState::Draft));
        assert_eq!(state_tone(DemoState::Rendered), Some(Tone::Passed));
        assert_eq!(state_tone(DemoState::Error), Some(Tone::Failed));
        assert_eq!(state_tone(DemoState::Draft), None);
        assert!(is_active(JobState::Waiting));
        assert!(!is_active(JobState::Cancelled));
    }

    #[test]
    fn clean_line_strips_only_a_leading_bullet() {
        assert_eq!(clean_line("  • cached"), "cached");
        assert_eq!(clean_line("•x"), "x");
        assert_eq!(clean_line("  plain"), "  plain");
    }

    fn sample_job(progress: serde_json::Value) -> Job {
        serde_json::from_value(serde_json::json!({
            "id": "j", "kind": "render", "projectId": "p", "demoId": "d", "label": "Render",
            "state": "running", "createdAt": "2026-01-01T00:00:00.000Z", "log": [],
            "progress": progress,
        }))
        .expect("sample job parses")
    }

    #[test]
    fn live_line_prefers_the_progress_message() {
        let with_message = sample_job(serde_json::json!({"done": 1, "total": 3, "message": "• Encoding"}));
        assert_eq!(live_line(&with_message), "Encoding");
        let without = sample_job(serde_json::Value::Null);
        assert_eq!(live_line(&without), job_state_label(JobState::Running));
    }
}
