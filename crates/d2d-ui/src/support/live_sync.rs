//! Port of `packages/studio/src/lib/liveSync.ts`: whether the Live Page is where the Plan would have it.
//! The author browses freely, so before a Pick or Teach writes an Action at some point of the Plan, the Studio
//! checks that the page last matched the Plan at that same point.
//! Known limit (as in the TS): state that changes without changing the URL is not detected.

use d2d_api::Plan;
use d2d_types::plan::actions_before;
use serde_json::Value;

/// Where the Live Page last matched the Plan: what the Plan had done by then, and the page's URL at that moment.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveSync {
    pub key: String,
    pub url: String,
}

/// A place in the Plan: just before Action `action` of Step `step` (-1 = Setup).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanPoint {
    pub step: i32,
    pub action: usize,
}

/// Why writing at a point would not match the Plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffPlan {
    /// Nothing is known about the Live Page.
    Unknown,
    /// It last matched another point (or the Plan changed before that point since).
    Elsewhere,
    /// The author browsed to another address since.
    Url,
}

/// Drops the Fingerprints (filming refreshes those) so equal keys mean the same page state.
fn strip(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("fingerprint");
            m.remove("toFingerprint");
            m.values_mut().for_each(strip);
        }
        Value::Array(a) => a.iter_mut().for_each(strip),
        _ => {}
    }
}

/// Identifies the page state the Plan reaches at a point: its start path and every Action before it, without
/// Fingerprints. Equal keys mean the same page state, e.g. the end of a Step and the start of the next.
pub fn prefix_key(plan: &Plan, at: PlanPoint) -> String {
    let actions = actions_before(plan, i64::from(at.step), at.action);
    let mut v = serde_json::json!([plan.start_path, actions]);
    strip(&mut v);
    v.to_string()
}

/// Where a Pick or Teach appends in the selected Step: after its last Action (Setup when `step` is -1).
pub fn end_of(plan: &Plan, step: i32) -> PlanPoint {
    if step < 0 {
        return PlanPoint { step: -1, action: plan.setup.as_ref().map_or(0, Vec::len) };
    }
    if plan.steps.is_empty() {
        return PlanPoint { step: 0, action: 0 };
    }
    let at = (step as usize).min(plan.steps.len() - 1);
    PlanPoint { step: at as i32, action: plan.steps[at].actions.len() }
}

/// The Live Page at the very start of the Plan: just opened on the start path, nothing done yet.
pub fn start_of(plan: &Plan) -> PlanPoint {
    PlanPoint { step: if plan.setup.as_ref().is_some_and(|s| !s.is_empty()) { -1 } else { 0 }, action: 0 }
}

/// An absolute URL cut into the parts `new URL` exposes. `None` for anything without `scheme://host`.
struct Url<'a> {
    origin: String,
    path: &'a str,
    query: &'a str,
    hash: &'a str,
}

fn parse(url: &str) -> Option<Url<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty() || !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)) {
        return None;
    }
    let (rest, hash) = rest.split_once('#').map_or((rest, ""), |(a, _)| (a, &rest[a.len()..]));
    let (rest, query) = rest.split_once('?').map_or((rest, ""), |(a, _)| (a, &rest[a.len()..]));
    let end = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    if host.is_empty() {
        return None;
    }
    Some(Url {
        origin: format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase()),
        path: if path.is_empty() { "/" } else { path },
        query: if query == "?" { "" } else { query },
        hash: if hash == "#" { "" } else { hash },
    })
}

/// A URL compared without its fragment (the TS `origin + pathname + search`); unparsable text compares as itself.
fn url_key(url: &str) -> String {
    match parse(url) {
        Some(u) => format!("{}{}{}", u.origin, u.path, u.query),
        None => url.to_owned(),
    }
}

/// Why writing at `at` would not match the Plan; `None` when the Live Page is in step with the Plan.
pub fn off_plan(sync: Option<&LiveSync>, plan: &Plan, at: PlanPoint, url: &str) -> Option<OffPlan> {
    let Some(sync) = sync else { return Some(OffPlan::Unknown) };
    if prefix_key(plan, at) != sync.key {
        return Some(OffPlan::Elsewhere);
    }
    (url_key(url) != url_key(&sync.url)).then_some(OffPlan::Url)
}

/// What a "Go to" Action needs for the Live Page's URL: a path when it is on the Plan's origin, else the whole URL.
pub fn goto_path_for(url: &str, plan_url: &str) -> String {
    let (Some(u), Some(p)) = (parse(url), parse(plan_url)) else { return url.to_owned() };
    if u.origin == p.origin {
        format!("{}{}{}", u.path, u.query, u.hash)
    } else {
        format!("{}{}{}{}", u.origin, u.path, u.query, u.hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_types::plan::{Action, Step};

    fn goto(p: &str) -> Action {
        Action::Goto { path: p.into() }
    }

    fn plan() -> Plan {
        let mut p = Plan::new("t", "/");
        p.steps = vec![
            Step { narration: String::new(), actions: vec![goto("/a"), goto("/b")] },
            Step { narration: String::new(), actions: vec![] },
        ];
        p
    }

    #[test]
    fn end_of_points_after_the_last_action() {
        let mut p = plan();
        assert_eq!(end_of(&p, 0), PlanPoint { step: 0, action: 2 });
        assert_eq!(end_of(&p, 9), PlanPoint { step: 1, action: 0 });
        assert_eq!(end_of(&p, -1), PlanPoint { step: -1, action: 0 });
        p.setup = Some(vec![goto("/s")]);
        assert_eq!(end_of(&p, -1), PlanPoint { step: -1, action: 1 });
        assert_eq!(start_of(&p), PlanPoint { step: -1, action: 0 });
        assert_eq!(end_of(&Plan::new("t", "/"), 3), PlanPoint { step: 0, action: 0 });
    }

    #[test]
    fn end_of_a_step_and_start_of_the_next_share_a_key() {
        let p = plan();
        assert_eq!(prefix_key(&p, PlanPoint { step: 0, action: 2 }), prefix_key(&p, PlanPoint { step: 1, action: 0 }));
        assert_ne!(prefix_key(&p, PlanPoint { step: 0, action: 1 }), prefix_key(&p, PlanPoint { step: 0, action: 2 }));
    }

    #[test]
    fn fingerprints_do_not_change_the_key() {
        let a = serde_json::json!({"action": "click", "selector": "x", "fingerprint": {"tag": "a"}});
        let mut with = vec![a.clone()];
        with.iter_mut().for_each(strip);
        assert_eq!(with[0], serde_json::json!({"action": "click", "selector": "x"}));
    }

    #[test]
    fn off_plan_reasons() {
        let p = plan();
        let at = PlanPoint { step: 0, action: 2 };
        assert_eq!(off_plan(None, &p, at, "http://h/"), Some(OffPlan::Unknown));
        let sync = LiveSync { key: prefix_key(&p, PlanPoint { step: 0, action: 1 }), url: "http://h/a".into() };
        assert_eq!(off_plan(Some(&sync), &p, at, "http://h/a"), Some(OffPlan::Elsewhere));
        let sync = LiveSync { key: prefix_key(&p, at), url: "http://h/a#x".into() };
        assert_eq!(off_plan(Some(&sync), &p, at, "http://h/a#y"), None);
        assert_eq!(off_plan(Some(&sync), &p, at, "http://h/b"), Some(OffPlan::Url));
        assert_eq!(off_plan(Some(&sync), &p, at, "http://h/a?q=1"), Some(OffPlan::Url));
    }

    #[test]
    fn goto_path_is_relative_on_the_same_origin() {
        assert_eq!(goto_path_for("http://h:3000/a/b?x=1#top", "http://h:3000/"), "/a/b?x=1#top");
        assert_eq!(goto_path_for("http://h:3000", "http://h:3000/x"), "/");
        assert_eq!(goto_path_for("http://other/a", "http://h/"), "http://other/a");
        assert_eq!(goto_path_for("about:blank", "http://h/"), "about:blank");
    }
}
