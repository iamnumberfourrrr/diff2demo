//! What the author did once by hand, and how it becomes a Plan (GLOSSARY: Teach, Talk-through).
//!
//! `diff2demo teach` and the Studio's *Show it in a browser* watch a browser window the author drives. Every
//! Action comes with the moment it happened, so the Steps can be cut where the author paused, where they pressed
//! *New Step*, or, in a Talk-through, where they started a new sentence. The rules here are pure: no browser, no
//! clock, no model.

use serde::{Deserialize, Serialize};

use crate::plan::{Action, Plan, Step, append_taught};

/// A pause this long between two Actions starts a new Step when the author marked none.
pub const PAUSE_MS: u64 = 4000;
/// A Step cut by pauses holds at most this many Actions; a longer run is cut at its longest pause.
pub const MAX_ACTIONS: usize = 8;
/// Spoken segments closer together than this are one sentence run, and one Step's Narration.
pub const BREATH_MS: u64 = 1200;
/// A Narration longer than this many words is cut at the next sentence end, so a Step stays one thought.
pub const MAX_WORDS: usize = 45;

/// One Action the author performed, and when.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaughtAction {
    pub action: Action,
    /// Milliseconds since the watching began.
    pub at_ms: u64,
    /// The page's address when the Action happened.
    #[serde(default)]
    pub url: String,
    /// The Action types into a password field: its value is in the Plan in plain text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

/// One stretch of speech in a Talk-through, as the transcriber timed it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Spoken {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Everything one watched session produced.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Taught {
    /// Where the window was opened: the Plan's start path.
    pub start_path: String,
    pub actions: Vec<TaughtAction>,
    /// When the author pressed *New Step*, in ms since the watching began.
    #[serde(default)]
    pub marks: Vec<u64>,
    /// Clicks on nothing clickable (the page background), which were left out.
    #[serde(default)]
    pub ignored_clicks: u32,
}

impl Taught {
    /// Whether any taught Action carries a password.
    pub fn has_secret(&self) -> bool {
        self.actions.iter().any(|a| a.secret)
    }
}

/// How the Steps of a taught Plan were cut, for the line the author reads afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutBy {
    /// At each sentence run of the Talk-through; its words are the Narration.
    Speech,
    /// Where the author pressed *New Step*.
    Marks,
    /// At pauses and page changes.
    Pauses,
}

/// The Plan of a taught session. With `speech`, each sentence run is a Step and its Narration; otherwise the Steps
/// are cut at the author's marks, or at pauses and page changes, and their Narration is left empty for the planner
/// (*Draft Narration*) or the author to write.
pub fn plan_from_taught(title: &str, t: &Taught, speech: Option<&[Spoken]>) -> (Plan, CutBy) {
    let mut plan = Plan::new(title, if t.start_path.is_empty() { "/" } else { t.start_path.as_str() });
    let said = speech.map(sentence_runs).unwrap_or_default();
    let (groups, by): (Vec<(String, Vec<&TaughtAction>)>, CutBy) = if !said.is_empty() {
        (by_speech(&t.actions, &said), CutBy::Speech)
    } else if !t.marks.is_empty() {
        (by_marks(&t.actions, &t.marks), CutBy::Marks)
    } else {
        (by_pauses(&t.actions), CutBy::Pauses)
    };
    plan.steps = groups
        .into_iter()
        .filter(|(narration, actions)| !narration.is_empty() || !actions.is_empty())
        .map(|(narration, actions)| {
            let list: Vec<Action> = actions.into_iter().map(|a| a.action.clone()).collect();
            // Merges what Teach merges: a double click's two presses, wheel turns in one direction.
            Step { narration, actions: append_taught(&[], &list) }
        })
        .collect();
    (plan, by)
}

/// Segments joined into sentence runs: a new run starts after a breath, or once a run is long and a sentence ended.
fn sentence_runs(speech: &[Spoken]) -> Vec<Spoken> {
    let mut out: Vec<Spoken> = Vec::new();
    for s in speech {
        let text = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last)
                if s.start_ms.saturating_sub(last.end_ms) < BREATH_MS
                    && !(last.text.split_whitespace().count() >= MAX_WORDS && ends_sentence(&last.text)) =>
            {
                last.text.push(' ');
                last.text.push_str(&text);
                last.end_ms = s.end_ms.max(last.end_ms);
            }
            _ => out.push(Spoken { start_ms: s.start_ms, end_ms: s.end_ms, text }),
        }
    }
    out
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['.', '!', '?'])
}

/// Each Action belongs to the sentence run during which, or after which, it happened: people say what they are about
/// to do, or say it while doing it. Actions before the first word belong to the first run.
fn by_speech<'a>(actions: &'a [TaughtAction], said: &[Spoken]) -> Vec<(String, Vec<&'a TaughtAction>)> {
    let mut groups: Vec<(String, Vec<&TaughtAction>)> = said.iter().map(|s| (s.text.clone(), Vec::new())).collect();
    for a in actions {
        let i = said.iter().rposition(|s| s.start_ms <= a.at_ms).unwrap_or(0);
        groups[i].1.push(a);
    }
    groups
}

fn by_marks<'a>(actions: &'a [TaughtAction], marks: &[u64]) -> Vec<(String, Vec<&'a TaughtAction>)> {
    let mut marks = marks.to_vec();
    marks.sort_unstable();
    let mut groups: Vec<(String, Vec<&TaughtAction>)> = (0..=marks.len()).map(|_| (String::new(), Vec::new())).collect();
    for a in actions {
        let i = marks.iter().filter(|m| **m <= a.at_ms).count();
        groups[i].1.push(a);
    }
    groups
}

/// Whether Action `i` opens a new Step when nothing else says where Steps begin: after a pause, when the author went
/// to another address, or when the Action before it changed the page.
fn opens_step(actions: &[TaughtAction], i: usize) -> bool {
    let (prev, a) = (&actions[i - 1], &actions[i]);
    // A wait written by Teach belongs to the Action it waits for.
    if matches!(prev.action, Action::WaitUntil { .. }) && prev.at_ms == a.at_ms {
        return false;
    }
    a.at_ms.saturating_sub(prev.at_ms) >= PAUSE_MS
        || matches!(a.action, Action::Goto { .. })
        || (!a.url.is_empty() && !prev.url.is_empty() && page_of(&a.url) != page_of(&prev.url))
}

/// An address without its query and fragment: a filter in the query is the same page.
fn page_of(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

fn by_pauses(actions: &[TaughtAction]) -> Vec<(String, Vec<&TaughtAction>)> {
    let mut groups: Vec<Vec<&TaughtAction>> = Vec::new();
    for (i, a) in actions.iter().enumerate() {
        if i == 0 || opens_step(actions, i) {
            groups.push(Vec::new());
        }
        if let Some(g) = groups.last_mut() {
            g.push(a);
        }
    }
    // A long run with no pause is cut at its longest gap until every Step is short enough to narrate in a line.
    let mut out: Vec<Vec<&TaughtAction>> = Vec::new();
    let mut todo: Vec<Vec<&TaughtAction>> = groups.into_iter().rev().collect();
    while let Some(g) = todo.pop() {
        if g.len() <= MAX_ACTIONS {
            out.push(g);
            continue;
        }
        let cut = (1..g.len())
            .filter(|&i| !(matches!(g[i - 1].action, Action::WaitUntil { .. }) && g[i - 1].at_ms == g[i].at_ms))
            .max_by_key(|&i| (g[i].at_ms.saturating_sub(g[i - 1].at_ms), std::cmp::Reverse(i.abs_diff(g.len() / 2))))
            .unwrap_or(g.len() / 2);
        let (a, b) = g.split_at(cut);
        todo.push(b.to_vec());
        todo.push(a.to_vec());
    }
    out.into_iter().map(|g| (String::new(), g)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(sel: &str, at_ms: u64, url: &str) -> TaughtAction {
        TaughtAction {
            action: Action::Click { selector: sel.into(), fingerprint: None, at: None, wait_for: None, modifiers: None, double: None },
            at_ms,
            url: url.into(),
            secret: false,
        }
    }

    fn selectors(plan: &Plan) -> Vec<Vec<String>> {
        plan.steps.iter().map(|s| s.actions.iter().map(|a| a.selector().unwrap_or("").to_string()).collect()).collect()
    }

    #[test]
    fn pauses_and_page_changes_cut_steps() {
        let t = Taught {
            start_path: "/".into(),
            actions: vec![
                click("#a", 1000, "http://x/"),
                click("#b", 2000, "http://x/"),
                click("#c", 7000, "http://x/"),
                click("#d", 8000, "http://x/tasks"),
                click("#e", 8500, "http://x/tasks?q=1"),
            ],
            ..Taught::default()
        };
        let (plan, by) = plan_from_taught("T", &t, None);
        assert_eq!(by, CutBy::Pauses);
        assert_eq!(selectors(&plan), [vec!["#a", "#b"], vec!["#c"], vec!["#d", "#e"]]);
        assert!(plan.steps.iter().all(|s| s.narration.is_empty()));
        assert_eq!(plan.start_path, "/");
    }

    #[test]
    fn marks_win_over_pauses() {
        let t = Taught {
            start_path: "/tasks".into(),
            actions: vec![click("#a", 1000, ""), click("#b", 9000, ""), click("#c", 9500, "")],
            marks: vec![9200],
            ..Taught::default()
        };
        let (plan, by) = plan_from_taught("T", &t, None);
        assert_eq!(by, CutBy::Marks);
        assert_eq!(selectors(&plan), [vec!["#a", "#b"], vec!["#c"]]);
    }

    #[test]
    fn speech_becomes_narration_and_owns_the_actions_after_it() {
        let t = Taught {
            start_path: "/".into(),
            actions: vec![click("#early", 200, ""), click("#a", 2500, ""), click("#b", 9000, ""), click("#c", 9500, "")],
            ..Taught::default()
        };
        let speech = [
            Spoken { start_ms: 1000, end_ms: 2000, text: " Open the task list. ".into() },
            Spoken { start_ms: 2300, end_ms: 3000, text: "It shows everything.".into() },
            Spoken { start_ms: 8000, end_ms: 9000, text: "Now run the report.".into() },
            Spoken { start_ms: 15000, end_ms: 16000, text: "That is all.".into() },
        ];
        let (plan, by) = plan_from_taught("T", &t, Some(&speech));
        assert_eq!(by, CutBy::Speech);
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(plan.steps[0].narration, "Open the task list. It shows everything.");
        assert_eq!(selectors(&plan), [vec!["#early", "#a"], vec!["#b", "#c"], vec![]]);
        assert_eq!(plan.steps[2].narration, "That is all.");
    }

    #[test]
    fn a_long_run_is_cut_at_its_longest_gap() {
        let actions: Vec<TaughtAction> = (0..12).map(|i| click(&format!("#s{i}"), 1000 + i * 300 + if i >= 7 { 2000 } else { 0 }, "")).collect();
        let t = Taught { start_path: "/".into(), actions, ..Taught::default() };
        let (plan, _) = plan_from_taught("T", &t, None);
        assert_eq!(plan.steps.iter().map(|s| s.actions.len()).collect::<Vec<_>>(), [7, 5]);
    }

    #[test]
    fn a_taught_wait_stays_with_its_action_and_double_clicks_merge() {
        let wait = TaughtAction {
            action: Action::WaitUntil { until: crate::plan::WaitCondition::Visible, value: Some("#late".into()), timeout: None, cut: None },
            at_ms: 9000,
            url: String::new(),
            secret: false,
        };
        let mut twice = click("#late", 9100, "");
        if let Action::Click { double, .. } = &mut twice.action {
            *double = Some(true);
        }
        let t = Taught { start_path: "/".into(), actions: vec![click("#a", 1000, ""), wait, click("#late", 9000, ""), twice], ..Taught::default() };
        let (plan, _) = plan_from_taught("T", &t, None);
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[1].actions.len(), 2, "{:?}", plan.steps[1].actions);
        assert!(matches!(&plan.steps[1].actions[1], Action::Click { double: Some(true), .. }));
    }
}
