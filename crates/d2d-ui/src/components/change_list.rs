//! Port of `packages/studio/src/components/ChangeList.tsx`: the commit list of the New Demo "From commits"
//! panel, with Shift-click ranges, the uncommitted row and the plan action.

use std::rc::Rc;

use d2d_api::{ChangeInfo, ChangedFile, DemoState, DemoSummary};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, MouseEvent};

use crate::api::client::{self, Failure};
use crate::api::store;
use crate::components::auth_profiles::{failure_banner, locale_date};
use crate::dom::{now_ms, E};
use crate::format::{ago, demo_state_label, state_tone};
use crate::router::demo_href;
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

/// Selection and planning state of one panel, shared by its rows and the plan action.
#[derive(Clone)]
struct Picks {
    picked: Signal<Vec<String>>,
    uncommitted: Signal<bool>,
    anchor: Signal<Option<usize>>,
    hint: Signal<String>,
    busy: Signal<bool>,
    failure: Signal<Option<Failure>>,
}

#[derive(PartialEq)]
struct Link {
    href: String,
    title: String,
    state: DemoState,
}

#[derive(PartialEq)]
struct Rows {
    changes: Vec<ChangeInfo>,
    uncommitted: Vec<ChangedFile>,
    /// The newest Demo planned from each change, index-aligned with `changes`.
    links: Vec<Option<Link>>,
}

#[derive(PartialEq)]
enum Shown {
    Loading,
    Failed(Failure),
    Ready(Rows),
}

/// The "From commits" panel of `NewDemo.tsx`: its loading and error states, then the `ChangesPanel`.
/// `can_plan` mirrors the TS `canPlan` prop (the project's config is set up).
pub fn commits_panel(pid: String, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let st = Picks {
        picked: Signal::new(Vec::new()),
        uncommitted: Signal::new(false),
        anchor: Signal::new(None),
        hint: Signal::new(String::new()),
        busy: Signal::new(false),
        failure: Signal::new(None),
    };
    let key_pid = pid.clone();
    let failure = st.failure.clone();
    E::new("div")
        .class("new-demo-panel")
        .region(move || shown(&key_pid), move |s| match s {
            Shown::Loading => vec![E::new("div").class("skeleton tall").attr("aria-label", "Loading changes")],
            Shown::Failed(f) => vec![failure_banner(f)],
            Shown::Ready(rows) => ready(rows, st.clone(), &pid, &can_plan),
        })
        .region(move || failure.get(), |f: &Option<Failure>| f.iter().map(failure_banner).collect::<Vec<E>>())
}

/// Reads the project's change list and the Demos planned from it. A project error wins over a stale detail.
fn shown(pid: &str) -> Shown {
    store::with_state(|s| {
        if let Some(f) = s.project_errors.get(pid) {
            return Shown::Failed(f.clone());
        }
        let Some(detail) = s.project_details.get(pid) else {
            return Shown::Loading;
        };
        let demos: &[DemoSummary] = s
            .projects
            .as_deref()
            .and_then(|ps| ps.iter().find(|p| p.id == pid))
            .map(|p| p.demos.as_slice())
            .unwrap_or(&[]);
        let links = detail
            .changes
            .iter()
            .map(|c| {
                latest_demo(&c.sha, demos).map(|d| Link {
                    href: demo_href(&d.id),
                    title: d.title.clone(),
                    state: d.state,
                })
            })
            .collect();
        Shown::Ready(Rows {
            changes: detail.changes.clone(),
            uncommitted: detail.uncommitted.clone(),
            links,
        })
    })
}

/// The newest Demo planned from the commit `sha`: its Change lists a prefix of the commit's hash.
fn latest_demo<'a>(sha: &str, demos: &'a [DemoSummary]) -> Option<&'a DemoSummary> {
    demos
        .iter()
        .filter(|d| {
            d.change
                .as_ref()
                .is_some_and(|c| c.shas.iter().any(|s| sha.starts_with(s.as_str())))
        })
        .max_by(|a, b| a.updated_at.cmp(&b.updated_at))
}

/// The `ChangesPanel` body: an empty note, or the change list with the planning form.
fn ready(rows: &Rows, st: Picks, pid: &str, can_plan: &Rc<dyn Fn() -> bool>) -> Vec<E> {
    if rows.changes.is_empty() && rows.uncommitted.is_empty() {
        return vec![E::new("p")
            .class("muted")
            .text("No commits or uncommitted changes in this folder yet. Plan from a Brief instead.")];
    }
    let shas: Rc<Vec<String>> = Rc::new(rows.changes.iter().map(|c| c.sha.clone()).collect());
    let mut items = Vec::new();
    if !rows.uncommitted.is_empty() {
        items.push(uncommitted_row(&rows.uncommitted, st.clone()));
    }
    for (index, (change, link)) in rows.changes.iter().zip(&rows.links).enumerate() {
        items.push(commit_row(index, change, link.as_ref(), Rc::clone(&shas), st.clone()));
    }
    let list = E::new("ul")
        .class("changes")
        .attr("aria-label", "Changes")
        .children(items);
    vec![E::new("div")
        .class("compose")
        .child(list)
        .child(compose_foot(st, pid, can_plan))]
}

fn uncommitted_row(files: &[ChangedFile], st: Picks) -> E {
    let on = st.clone();
    let toggle = st.clone();
    let class = st.clone();
    let selected = move || on.uncommitted.get();
    let pick = pick_button("Select the uncommitted changes", selected, move |_shift| {
        toggle.uncommitted.set(!toggle.uncommitted.get_untracked());
        toggle.picked.set(Vec::new());
        toggle.anchor.set(None);
    });
    E::new("li")
        .class("change")
        .bind_class(move || change_class(class.uncommitted.get()))
        .child(
            E::new("div")
                .class("change-head")
                .child(pick)
                .child(E::new("code").class("sha-chip").text("uncommitted"))
                .child(E::new("span").class("subject").text("Uncommitted changes")),
        )
        .child(
            E::new("div")
                .class("muted meta")
                .text("Not committed yet · ")
                .child(diffstat(files)),
        )
}

fn commit_row(index: usize, change: &ChangeInfo, link: Option<&Link>, shas: Rc<Vec<String>>, st: Picks) -> E {
    let sha = change.sha.clone();
    let sha_pick = sha.clone();
    let picked = st.clone();
    let pick_st = st.clone();
    let selected = move || picked.picked.with(|p| p.contains(&sha));
    let pick = pick_button(
        &format!("Select commit {}", change.subject),
        selected.clone(),
        move |shift| pick_commit(&pick_st, &shas, index, &sha_pick, shift),
    );
    let short: String = change.sha.chars().take(7).collect();
    let ago_text = ago(js_sys::Date::parse(&change.when), now_ms(), || locale_date(&change.when));
    let mut head = E::new("div")
        .class("change-head")
        .child(pick)
        .child(E::new("code").class("sha-chip").text(&short))
        .child(E::new("span").class("subject").text(&change.subject));
    if let Some(link) = link {
        head = head.child(badge(link));
    }
    E::new("li")
        .class("change")
        .bind_class(move || change_class(selected()))
        .child(head)
        .child(
            E::new("div")
                .class("muted meta")
                .text(&format!("{} · {} · ", change.author, ago_text))
                .child(diffstat(&change.files)),
        )
}

/// A row's selection toggle, `button.change-pick`, with a Check mark while selected. `on_pick` gets Shift.
fn pick_button(
    label: &str,
    selected: impl Fn() -> bool + Clone + 'static,
    on_pick: impl Fn(bool) + 'static,
) -> E {
    let pressed = selected.clone();
    E::new("button")
        .class("change-pick")
        .attr("type", "button")
        .attr("aria-label", label)
        .bind_attr_with("aria-pressed", move || Some(pressed().to_string()))
        .on("mousedown", |e: Event| {
            if shift_key(&e) {
                e.prevent_default();
            }
        })
        .on("click", move |e: Event| on_pick(shift_key(&e)))
        .region(selected, |on: &bool| {
            if *on {
                vec![icon(Icon::Check, 14).attr("stroke-width", "2.25")]
            } else {
                Vec::new()
            }
        })
}

fn shift_key(e: &Event) -> bool {
    e.dyn_ref::<MouseEvent>().is_some_and(|m| m.shift_key())
}

fn change_class(selected: bool) -> String {
    if selected { "change selected" } else { "change" }.to_string()
}

/// Commit click: Shift extends from the anchor, a plain click toggles and moves the anchor.
fn pick_commit(st: &Picks, shas: &[String], index: usize, sha: &str, shift: bool) {
    let picked = st.picked.get_untracked();
    if shift {
        if let Some(anchor) = st.anchor.get_untracked() {
            st.picked.set(with_range(shas, &picked, anchor, index));
            return;
        }
    }
    st.picked.set(toggled(&picked, sha));
    st.uncommitted.set(false);
    st.anchor.set(Some(index));
}

/// `picked` plus the commits between `a` and `b` (inclusive, either order), in list order.
fn with_range(shas: &[String], picked: &[String], a: usize, b: usize) -> Vec<String> {
    let (lo, hi) = (a.min(b), a.max(b));
    let mut out = picked.to_vec();
    for sha in shas
        .iter()
        .enumerate()
        .filter(|(i, _)| (lo..=hi).contains(i))
        .map(|(_, s)| s)
    {
        if !out.contains(sha) {
            out.push(sha.clone());
        }
    }
    out
}

/// `picked` with `sha` added, or removed when it is already picked.
fn toggled(picked: &[String], sha: &str) -> Vec<String> {
    if picked.iter().any(|p| p == sha) {
        picked.iter().filter(|p| p.as_str() != sha).cloned().collect()
    } else {
        let mut out = picked.to_vec();
        out.push(sha.to_string());
        out
    }
}

fn badge(link: &Link) -> E {
    let tone = state_tone(link.state).map_or("", |t| t.as_str());
    E::new("a")
        .class(&format!("badge {tone}"))
        .attr("href", &link.href)
        .attr("title", &format!("Open “{}”", link.title))
        .text(demo_state_label(link.state))
}

/// Files of a change with lines added and removed, folded: a native `details.diffstat`.
fn diffstat(files: &[ChangedFile]) -> E {
    let added: u32 = files.iter().map(|f| f.added).sum();
    let removed: u32 = files.iter().map(|f| f.removed).sum();
    let n = files.len();
    let word = if n == 1 { "file" } else { "files" };
    let summary = E::new("summary")
        .child(icon(Icon::ChevronRight, 14).class("chev"))
        .text(&format!("{n} {word} · "))
        .child(E::new("span").class("add").text(&format!("+{added}")))
        .text(" ")
        .child(E::new("span").class("del").text(&format!("−{removed}")));
    let list = E::new("ul").children(files.iter().map(|f| {
        E::new("li")
            .child(E::new("span").class("mono").text(&f.path))
            .text(" ")
            .child(E::new("span").class("add").text(&format!("+{}", f.added)))
            .text(" ")
            .child(E::new("span").class("del").text(&format!("−{}", f.removed)))
    }));
    E::new("details").class("diffstat").child(summary).child(list)
}

fn compose_foot(st: Picks, pid: &str, can_plan: &Rc<dyn Fn() -> bool>) -> E {
    let count = {
        let s = st.clone();
        move || s.picked.with(|p| p.len())
    };
    let label = {
        let (s, count) = (st.clone(), count.clone());
        move || plan_label(s.busy.get(), s.uncommitted.get(), count())
    };
    let disabled = {
        let (s, count, can) = (st.clone(), count.clone(), Rc::clone(can_plan));
        move || s.busy.get() || !can() || (count() == 0 && !s.uncommitted.get())
    };
    let hint = E::new("input")
        .class("input")
        .attr("placeholder", "Hint for the planner (optional)")
        .bind_value(st.hint.clone());
    let hint_field = E::new("label")
        .class("field grow")
        .child(E::new("span").class("sr-only").text("Hint for the planner"))
        .child(hint);
    let plan_st = st.clone();
    let pid = pid.to_string();
    let plan_button = E::new("button")
        .class("btn primary")
        .attr("type", "button")
        .bind_flag("disabled", disabled)
        .on_click(move || plan(plan_st.clone(), pid.clone()))
        .child(icon(Icon::Plus, 16))
        .text_with(label);
    E::new("div")
        .class("compose-foot")
        .child(hint_field)
        .child(plan_button)
}

fn plan_label(busy: bool, uncommitted: bool, count: usize) -> String {
    if busy {
        "Planning…".into()
    } else if uncommitted {
        "Plan Demo from uncommitted changes".into()
    } else if count == 0 {
        "Pick commits to plan".into()
    } else {
        let noun = if count == 1 { "commit" } else { "commits" };
        format!("Plan Demo from {count} {noun}")
    }
}

/// Plans a Demo from the picked commits (or the uncommitted work) and opens it.
fn plan(st: Picks, pid: String) {
    st.busy.set(true);
    st.failure.set(None);
    let hint = st.hint.get_untracked().trim().to_string();
    let hint = (!hint.is_empty()).then_some(hint);
    let uncommitted = st.uncommitted.get_untracked();
    let picked = st.picked.get_untracked();
    spawn_local(async move {
        let res = if uncommitted {
            client::plan_uncommitted(&pid, hint.as_deref()).await
        } else {
            client::plan_demo(&pid, &picked, hint.as_deref()).await
        };
        match res {
            Ok(demo) => {
                if let Some(w) = web_sys::window() {
                    let _ = w.location().set_hash(&demo_href(&demo.id));
                }
            }
            Err(f) => {
                st.failure.set(Some(f));
                st.busy.set(false);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_api::ChangeRef;

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn demo(id: &str, shas: &[&str], updated: &str) -> DemoSummary {
        DemoSummary {
            id: id.into(),
            project_id: "p".into(),
            title: id.into(),
            change: Some(ChangeRef {
                shas: strs(shas),
                subject: "s".into(),
                uncommitted: None,
            }),
            brief: None,
            made_from: None,
            state: DemoState::Draft,
            updated_at: updated.into(),
            steps: 0,
            thumb_url: None,
        }
    }

    #[test]
    fn shift_range_keeps_list_order_and_skips_duplicates() {
        let shas = strs(&["a", "b", "c", "d"]);
        assert_eq!(with_range(&shas, &strs(&["c"]), 3, 1), strs(&["c", "b", "d"]));
        assert_eq!(with_range(&shas, &[], 0, 0), strs(&["a"]));
    }

    #[test]
    fn toggle_adds_then_removes() {
        assert_eq!(toggled(&strs(&["a", "b"]), "a"), strs(&["b"]));
        assert_eq!(toggled(&strs(&["a"]), "c"), strs(&["a", "c"]));
    }

    #[test]
    fn plan_label_counts_commits() {
        assert_eq!(plan_label(true, false, 2), "Planning…");
        assert_eq!(plan_label(false, true, 0), "Plan Demo from uncommitted changes");
        assert_eq!(plan_label(false, false, 0), "Pick commits to plan");
        assert_eq!(plan_label(false, false, 1), "Plan Demo from 1 commit");
        assert_eq!(plan_label(false, false, 2), "Plan Demo from 2 commits");
    }

    #[test]
    fn latest_demo_is_the_newest_prefix_match() {
        let demos = vec![
            demo("old", &["abc1234"], "2026-01-01T00:00:00Z"),
            demo("new", &["abc"], "2026-02-01T00:00:00Z"),
            demo("other", &["zzz"], "2026-03-01T00:00:00Z"),
        ];
        assert_eq!(latest_demo("abc1234ffff", &demos).map(|d| d.id.as_str()), Some("new"));
        assert!(latest_demo("1111111", &demos).is_none());
    }
}
