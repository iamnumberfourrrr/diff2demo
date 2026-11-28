//! The account of a recording run, written next to the Demo as `<name>.report.md`.

use d2d_types::plan::Plan;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A Step (or Setup) could not be performed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Failure {
    /// Step index, or -1 for Setup.
    pub step: i64,
    /// Index of the failing Action.
    pub action: usize,
    pub error: String,
    pub url: String,
    /// Accessibility tree of the page (or the frame the target is in) at the failure.
    pub observation: String,
}

/// A replacement proposed for a failing Step (or Setup).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RepairRecord {
    /// Step index, or -1 for Setup.
    pub step: i64,
    /// What was there: a Step object, or an array of Actions for Setup. JSON, as it is shown in the report.
    pub before: Value,
    /// What replaces it, same shape.
    pub after: Value,
    pub accepted: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecordReport {
    pub passed: bool,
    /// Steps filmed into new Takes, in order.
    pub filmed: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub failure: Option<Failure>,
    pub fingerprint_fixes: Vec<String>,
    pub repairs: Vec<RepairRecord>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub repair_error: Option<String>,
}

impl RecordReport {
    /// What the run adds to the run ledger: the Steps that failed and needed a Repair, how many of those were
    /// filmed after an accepted one, and the Step that stopped the run. A Step counts once however many
    /// attempts it took.
    pub fn note_in(&self, e: &mut d2d_types::ledger::Entry) {
        use std::collections::BTreeSet;
        let failed_at = self.failure.as_ref().map(|f| f.step);
        let mut needed: BTreeSet<i64> = self.repairs.iter().map(|r| r.step).collect();
        needed.extend(failed_at);
        let recovered = self.repairs.iter().filter(|r| r.accepted && Some(r.step) != failed_at).map(|r| r.step).collect::<BTreeSet<_>>();
        e.repair_needed = needed.len() as u32;
        e.repair_recovered = recovered.len() as u32;
        e.failed_step = failed_at;
    }
}

fn where_(step: i64) -> String {
    if step < 0 { "Setup".into() } else { format!("Step {}", step + 1) }
}

/// Fingerprints are noise in a report: what matters is the selector and the words.
fn strip_fingerprints(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| *k != "fingerprint" && *k != "toFingerprint")
                .map(|(k, x)| (k.clone(), strip_fingerprints(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(strip_fingerprints).collect()),
        other => other.clone(),
    }
}

fn json_block(v: &Value) -> String {
    serde_json::to_string_pretty(&strip_fingerprints(v)).unwrap_or_default()
}

/// Markdown account of a recording run: which Steps were filmed, what failed, what Fingerprints and Repairs changed.
pub fn render_report(plan: &Plan, r: &RecordReport) -> String {
    let mut lines: Vec<String> = vec![
        format!("# Recording: {}", plan.title),
        String::new(),
        format!("**Result:** {}", if r.passed { "every Step filmed" } else { "stopped: a Step could not be filmed" }),
        String::new(),
    ];
    let failed_step = r.failure.as_ref().map(|f| f.step);
    for i in 0..plan.steps.len() {
        let status = if r.filmed.contains(&i) {
            "✓ filmed"
        } else if failed_step == Some(i as i64) {
            "✗ failed (not filmed)"
        } else {
            "· not filmed in this run"
        };
        lines.push(format!("- Step {}: {status}", i + 1));
    }
    if failed_step == Some(-1) {
        lines.push("- Setup: ✗ failed".into());
    }
    lines.push(String::new());
    for fix in &r.fingerprint_fixes {
        lines.push(format!("- Fingerprint: {fix}"));
    }
    if !r.fingerprint_fixes.is_empty() {
        lines.push(String::new());
    }
    for rep in &r.repairs {
        lines.push(format!("**Repair** of {} ({}):", where_(rep.step), if rep.accepted { "accepted" } else { "rejected" }));
        lines.push(String::new());
        for (label, v) in [("Before:", &rep.before), ("After:", &rep.after)] {
            lines.push(label.into());
            lines.push("```json".into());
            lines.push(json_block(v));
            lines.push("```".into());
        }
        lines.push(String::new());
    }
    if let Some(f) = &r.failure {
        lines.push(format!("**Failure** in {}, action {}: {}", where_(f.step), f.action + 1, f.error));
        lines.push(String::new());
        lines.push(format!("Page: {}", f.url));
        lines.push(String::new());
    }
    if let Some(e) = &r.repair_error {
        lines.push(format!("**Repair failed:** {e}"));
        lines.push(String::new());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_types::plan::Step;
    use serde_json::json;

    fn plan() -> Plan {
        let mut p = Plan::new("Demo", "/");
        p.steps = (0..3).map(|i| Step { narration: format!("n{i}"), actions: vec![] }).collect();
        p
    }

    #[test]
    fn passing_run() {
        let r = RecordReport { passed: true, filmed: vec![0, 2], ..Default::default() };
        assert_eq!(
            render_report(&plan(), &r),
            "# Recording: Demo\n\n**Result:** every Step filmed\n\n- Step 1: ✓ filmed\n- Step 2: · not filmed in this run\n- Step 3: ✓ filmed\n"
        );
    }

    #[test]
    fn failing_run_with_repair_and_fixes() {
        let r = RecordReport {
            passed: false,
            filmed: vec![0],
            failure: Some(Failure { step: 1, action: 0, error: "no #go".into(), url: "http://x/".into(), observation: "tree".into() }),
            fingerprint_fixes: vec!["Step 2: #a → #b".into()],
            repairs: vec![RepairRecord {
                step: 1,
                before: json!({"narration": "n1", "actions": [{"action": "click", "selector": "#go", "fingerprint": {"tag": "a"}}]}),
                after: json!([{"action": "drag", "selector": "#a", "toFingerprint": {"tag": "b"}}]),
                accepted: false,
            }],
            repair_error: Some("model said no".into()),
        };
        let md = render_report(&plan(), &r);
        assert!(md.contains("**Result:** stopped: a Step could not be filmed"));
        assert!(md.contains("- Step 2: ✗ failed (not filmed)"));
        assert!(md.contains("- Fingerprint: Step 2: #a → #b\n"));
        assert!(md.contains("**Repair** of Step 2 (rejected):\n\nBefore:\n```json\n{\n  \"actions\": ["));
        assert!(!md.contains("ingerprint\""), "fingerprints are stripped: {md}");
        assert!(md.contains("**Failure** in Step 2, action 1: no #go\n\nPage: http://x/\n"));
        assert!(md.ends_with("**Repair failed:** model said no\n"));
    }

    #[test]
    fn setup_failure_is_named() {
        let r = RecordReport {
            failure: Some(Failure { step: -1, action: 2, error: "e".into(), url: "u".into(), observation: String::new() }),
            ..Default::default()
        };
        let md = render_report(&plan(), &r);
        assert!(md.contains("- Setup: ✗ failed"));
        assert!(md.contains("**Failure** in Setup, action 3: e"));
    }

    #[test]
    fn serializes_like_the_typescript_report() {
        let r = RecordReport { passed: true, ..Default::default() };
        assert_eq!(serde_json::to_value(&r).unwrap(), json!({"passed": true, "filmed": [], "fingerprintFixes": [], "repairs": []}));
    }

    #[test]
    fn the_ledger_counts_each_failing_step_once_and_recovered_only_where_filming_went_on() {
        let repair = |step: i64, accepted: bool| RepairRecord { step, before: json!({}), after: json!({}), accepted };
        let r = RecordReport {
            // Step 1 was repaired twice (a second attempt after the first failed); step 2 once; step 3 is the one that stopped the run.
            repairs: vec![repair(1, true), repair(1, true), repair(2, true), repair(3, true), repair(3, false)],
            failure: Some(Failure { step: 3, action: 0, error: "e".into(), url: "u".into(), observation: String::new() }),
            ..Default::default()
        };
        let mut e = d2d_types::ledger::Entry::default();
        r.note_in(&mut e);
        assert_eq!((e.repair_needed, e.repair_recovered, e.failed_step), (3, 2, Some(3)));

        let mut none = d2d_types::ledger::Entry::default();
        RecordReport { passed: true, ..Default::default() }.note_in(&mut none);
        assert_eq!((none.repair_needed, none.repair_recovered, none.failed_step), (0, 0, None));
    }
}
