//! Port of `packages/studio/src/components/GitControls.tsx`: a project's repository as one button that shows the
//! branch, uncommitted count and upstream drift, with a menu for Fetch, Pull and the branch switch.
//!
//! The menu renders only while open, as the UI SDK's MenuContent does. Its keyboard behaviour (arrows, Home/End,
//! Escape returns focus to the trigger) is the small set ADR 0010 asks the port to carry itself.

use std::rc::Rc;

use d2d_api::{GitBranch, GitState};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, HtmlElement, KeyboardEvent, Node};

use crate::api::client::{self, Failure};
use crate::api::store;
use crate::dom::{document, E};
use crate::format::is_active;
use crate::rt::Signal;
use crate::support::popover::Popover;
use crate::ui::icons::{icon, Icon};

/// What a menu pick asks the server to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Fetch,
    Pull,
    Switch(String),
}

/// The trigger's accessible name: the branch, or the detached head.
pub fn aria_label(git: &GitState) -> String {
    format!("Git: {}", git.branch.clone().unwrap_or_else(|| format!("detached at {}", git.head)))
}

/// The branch name on the trigger, or the head when detached.
fn shown_name(git: &GitState) -> &str {
    git.branch.as_deref().unwrap_or(&git.head)
}

fn can_pull(git: &GitState) -> bool {
    git.upstream.is_some() && git.behind > 0
}

pub fn pull_label(git: &GitState) -> String {
    match &git.upstream {
        Some(up) if git.behind > 0 => format!("Pull {} from {up}", git.behind),
        Some(_) => "Pull (up to date)".to_owned(),
        None => "Pull (no upstream)".to_owned(),
    }
}

/// The tooltip on the ahead/behind chip; `None` when there is nothing to show.
pub fn sync_title(git: &GitState) -> Option<String> {
    let upstream = git.upstream.as_deref()?;
    (git.ahead > 0 || git.behind > 0)
        .then(|| format!("{} ahead, {} behind {upstream}", git.ahead, git.behind))
}

/// The branch a menu pick switches to, or `None` for the current branch (TS does nothing then).
pub fn switch_target(git: &GitState, name: &str) -> Option<String> {
    (git.branch.as_deref() != Some(name)).then(|| name.to_owned())
}

/// Shared by the trigger, the menu and the async action; created once per GitControls.
struct Ctx {
    pid: String,
    busy: Signal<bool>,
    failure: Signal<Option<Failure>>,
    popover: Popover,
    /// The wrapper `.git` element: the popover root and the scope the menu queries run in.
    root: Element,
}

/// The project's repository controls. Reads its git state from the store, so a fetch, pull or switch that
/// replaces the project detail updates the button in place.
pub fn git_controls(pid: &str) -> E {
    let wrap = E::new("div").class("git").attr("style", "position: relative");
    let ctx = Rc::new(Ctx {
        pid: pid.to_owned(),
        busy: Signal::new(false),
        failure: Signal::new(None),
        popover: Popover::new(),
        root: wrap.el().clone(),
    });
    let node: &Node = wrap.el().as_ref();
    ctx.popover.set_root(node);

    let git_now = {
        let pid = pid.to_owned();
        move || store::with_state(|s| s.project_details.get(&pid).and_then(|d| d.git.clone()))
    };

    let (c1, c2, c3) = (ctx.clone(), ctx.clone(), ctx.clone());
    let wrap = wrap.region(git_now.clone(), move |git| match git {
        Some(git) => vec![trigger(c1.clone(), git)],
        None => Vec::new(),
    });
    let popover = ctx.popover.clone();
    let wrap = wrap.region(
        move || (popover.is_open(), git_now.clone()()),
        move |(open, git)| match git {
            Some(git) if *open => vec![menu(c2.clone(), git)],
            _ => Vec::new(),
        },
    );
    wrap.region(
        move || c3.failure.get(),
        move |failure| failure.iter().map(failure_banner).collect(),
    )
}

fn project_busy(pid: &str) -> bool {
    store::with_state(|s| {
        s.jobs
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|j| j.project_id == pid && is_active(j.state))
    })
}

fn locked(ctx: &Ctx) -> bool {
    ctx.busy.get() || project_busy(&ctx.pid)
}

fn trigger(ctx: Rc<Ctx>, git: &GitState) -> E {
    let popover = ctx.popover.clone();
    let (c_click, c_key, c_disabled) = (ctx.clone(), ctx.clone(), ctx.clone());
    E::new("button")
        .attr("type", "button")
        .class("btn small git-btn")
        .attr("aria-label", &aria_label(git))
        .attr("aria-haspopup", "menu")
        .bind_attr_with("aria-expanded", move || Some(popover.is_open().to_string()))
        .bind_flag("disabled", move || locked(&c_disabled))
        .on_click(move || toggle(&c_click))
        .on("keydown", move |ev| {
            if key_of(&ev) == "ArrowDown" {
                ev.prevent_default();
                open_and_focus(&c_key);
            }
        })
        .region(
            {
                let busy = ctx.busy.clone();
                move || busy.get()
            },
            |busy| {
                let which = if *busy { Icon::RefreshCw } else { Icon::GitBranch };
                let svg = icon(which, 14);
                vec![if *busy { svg.class("spin") } else { svg }]
            },
        )
        .child(E::new("span").class("mono git-name").text(shown_name(git)))
        .children(sync_chip(git))
        .children(dirty_chip(git))
        .child(icon(Icon::ChevronDown, 14))
}

fn sync_chip(git: &GitState) -> Vec<E> {
    let Some(title) = sync_title(git) else { return Vec::new() };
    let mut chip = E::new("span").class("git-sync").attr("title", &title);
    if git.ahead > 0 {
        chip = chip.child(icon(Icon::ArrowUp, 12)).text(&git.ahead.to_string());
    }
    if git.behind > 0 {
        chip = chip.child(icon(Icon::ArrowDown, 12)).text(&git.behind.to_string());
    }
    vec![chip]
}

fn dirty_chip(git: &GitState) -> Vec<E> {
    if git.dirty == 0 {
        return Vec::new();
    }
    vec![E::new("span")
        .class("git-dirty")
        .attr("title", "Uncommitted changes in the working tree")
        .text(&format!("{} changed", git.dirty))]
}

fn menu(ctx: Rc<Ctx>, git: &GitState) -> E {
    let on_key = ctx.clone();
    let locals: Vec<&GitBranch> = git.branches.iter().filter(|b| !b.remote).collect();
    let remotes: Vec<&GitBranch> = git.branches.iter().filter(|b| b.remote).collect();

    let mut items = vec![
        menu_item(&ctx, Some(Action::Fetch), false, vec![icon(Icon::RefreshCw, 14), E::new("span").text("Fetch")]),
        menu_item(
            &ctx,
            Some(Action::Pull),
            !can_pull(git),
            vec![icon(Icon::Download, 14), E::new("span").text(&pull_label(git))],
        ),
        group("Switch branch", locals.iter().map(|b| branch_item(&ctx, git, b)).collect()),
    ];
    if !remotes.is_empty() {
        items.push(group("Remote", remotes.iter().map(|b| branch_item(&ctx, git, b)).collect()));
    }

    E::new("div")
        .class("menu git-menu")
        .attr("role", "menu")
        .attr("style", "position: absolute; top: calc(100% + 4px); right: 0; z-index: 30")
        .on("keydown", move |ev| menu_key(&on_key, &ev))
        .children(items)
}

fn group(label: &str, items: Vec<E>) -> E {
    E::new("div")
        .attr("role", "group")
        .child(E::new("div").class("menu-label").attr("role", "presentation").text(label))
        .children(items)
}

fn branch_item(ctx: &Rc<Ctx>, git: &GitState, branch: &GitBranch) -> E {
    let current = git.branch.as_deref() == Some(branch.name.as_str());
    let mark = if current { "git-current" } else { "git-current off" };
    menu_item(
        ctx,
        switch_target(git, &branch.name).map(Action::Switch),
        false,
        vec![
            icon(Icon::Check, 14).class(mark),
            E::new("span").class("mono").text(&branch.name),
        ],
    )
}

fn menu_item(ctx: &Rc<Ctx>, action: Option<Action>, disabled: bool, content: Vec<E>) -> E {
    let c = ctx.clone();
    E::new("button")
        .attr("type", "button")
        .attr("role", "menuitem")
        .class("menu-item")
        .flag("disabled", disabled)
        .children(content)
        .on_click(move || {
            c.popover.set_open(false);
            if let Some(action) = action.clone() {
                run(&c, action);
            }
        })
}

/// Runs one server action; the answer replaces the project detail, a failure shows under the button.
fn run(ctx: &Rc<Ctx>, action: Action) {
    ctx.busy.set(true);
    ctx.failure.set(None);
    let (pid, busy, failure) = (ctx.pid.clone(), ctx.busy.clone(), ctx.failure.clone());
    spawn_local(async move {
        let result = match action {
            Action::Fetch => client::git_fetch(&pid).await,
            Action::Pull => client::git_pull(&pid).await,
            Action::Switch(name) => client::git_switch(&pid, &name).await,
        };
        match result {
            Ok(detail) => store::put_project_detail(&pid, detail),
            Err(f) => failure.set(Some(f)),
        }
        busy.set(false);
    });
}

fn toggle(ctx: &Rc<Ctx>) {
    if ctx.popover.is_open() {
        ctx.popover.set_open(false);
    } else {
        open_and_focus(ctx);
    }
}

fn open_and_focus(ctx: &Rc<Ctx>) {
    ctx.popover.set_open(true);
    focus_item(&ctx.root, FocusAt::First);
}

fn menu_key(ctx: &Rc<Ctx>, ev: &Event) {
    let Some(key) = ev.dyn_ref::<KeyboardEvent>() else { return };
    match key.key().as_str() {
        "ArrowDown" => {
            key.prevent_default();
            move_focus(&ctx.root, 1);
        }
        "ArrowUp" => {
            key.prevent_default();
            move_focus(&ctx.root, -1);
        }
        "Home" => focus_item(&ctx.root, FocusAt::First),
        "End" => focus_item(&ctx.root, FocusAt::Last),
        "Escape" => {
            key.prevent_default();
            ctx.popover.set_open(false);
            focus_trigger(&ctx.root);
        }
        "Tab" => ctx.popover.set_open(false),
        _ => {}
    }
}

fn key_of(ev: &Event) -> String {
    ev.dyn_ref::<KeyboardEvent>().map(|k| k.key()).unwrap_or_default()
}

#[derive(Clone, Copy)]
enum FocusAt {
    First,
    Last,
}

/// The menu's enabled items, in DOM order.
fn enabled_items(root: &Element) -> Vec<HtmlElement> {
    let Ok(Some(_)) = root.query_selector(".git-menu") else { return Vec::new() };
    let Ok(list) = root.query_selector_all(".git-menu .menu-item:not([disabled])") else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|i| list.item(i))
        .filter_map(|n| n.dyn_into::<HtmlElement>().ok())
        .collect()
}

fn focus_item(root: &Element, at: FocusAt) {
    let items = enabled_items(root);
    let target = match at {
        FocusAt::First => items.first(),
        FocusAt::Last => items.last(),
    };
    if let Some(item) = target {
        let _ = item.focus();
    }
}

fn move_focus(root: &Element, step: i32) {
    let items = enabled_items(root);
    let Some(len) = i32::try_from(items.len()).ok().filter(|n| *n > 0) else { return };
    let active = document().and_then(|d| d.active_element());
    let current = active.and_then(|a| {
        let node: &Node = a.as_ref();
        items.iter().position(|i| i.is_same_node(Some(node)))
    });
    let next = match current {
        Some(i) => (i as i32 + step).rem_euclid(len),
        None if step > 0 => 0,
        None => len - 1,
    };
    let _ = items[next as usize].focus();
}

fn focus_trigger(root: &Element) {
    if let Ok(Some(trigger)) = root.query_selector(".git-btn") {
        if let Ok(button) = trigger.dyn_into::<HtmlElement>() {
            let _ = button.focus();
        }
    }
}

fn failure_banner(f: &Failure) -> E {
    E::new("div")
        .class("empty error git-error")
        .attr("role", "alert")
        .text(&f.message)
        .children(f.details.iter().map(|d| E::new("div").text(d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(branch: Option<&str>, upstream: Option<&str>, ahead: u32, behind: u32) -> GitState {
        GitState {
            branch: branch.map(str::to_owned),
            head: "abc1234".into(),
            dirty: 0,
            upstream: upstream.map(str::to_owned),
            ahead,
            behind,
            branches: Vec::new(),
        }
    }

    #[test]
    fn aria_label_names_the_branch_or_the_detached_head() {
        assert_eq!(aria_label(&git(Some("main"), None, 0, 0)), "Git: main");
        assert_eq!(aria_label(&git(None, None, 0, 0)), "Git: detached at abc1234");
    }

    #[test]
    fn pull_label_covers_behind_up_to_date_and_no_upstream() {
        assert_eq!(pull_label(&git(Some("main"), Some("origin/main"), 0, 3)), "Pull 3 from origin/main");
        assert_eq!(pull_label(&git(Some("main"), Some("origin/main"), 0, 0)), "Pull (up to date)");
        assert_eq!(pull_label(&git(Some("main"), None, 0, 0)), "Pull (no upstream)");
        assert!(!can_pull(&git(Some("main"), None, 0, 3)));
        assert!(can_pull(&git(Some("main"), Some("origin/main"), 0, 3)));
    }

    #[test]
    fn sync_title_needs_an_upstream_and_drift() {
        assert_eq!(
            sync_title(&git(Some("main"), Some("origin/main"), 2, 1)).as_deref(),
            Some("2 ahead, 1 behind origin/main")
        );
        assert_eq!(sync_title(&git(Some("main"), Some("origin/main"), 0, 0)), None);
        assert_eq!(sync_title(&git(Some("main"), None, 2, 1)), None);
    }

    #[test]
    fn switching_to_the_current_branch_is_a_no_op() {
        let g = git(Some("main"), None, 0, 0);
        assert_eq!(switch_target(&g, "main"), None);
        assert_eq!(switch_target(&g, "feature").as_deref(), Some("feature"));
    }
}
