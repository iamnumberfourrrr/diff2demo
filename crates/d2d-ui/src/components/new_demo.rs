//! Port of `packages/studio/src/components/NewDemo.tsx`: the one place a Demo starts, with the source as a tab:
//! commits, a Brief, or nothing (Blank). Pull request is shown, off, so M3 has its slot. Commits lead when the
//! project is a git repository.

use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, HtmlElement, KeyboardEvent};

use crate::api::client;
use crate::components::change_list::commits_panel;
use crate::dom::{self, E};
use crate::router::demo_href;
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Commits,
    Brief,
    Blank,
    /// Off until M3: rendered as a disabled tab and never selected.
    Pr,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Commits, Tab::Brief, Tab::Blank, Tab::Pr];

    fn key(self) -> &'static str {
        match self {
            Tab::Commits => "commits",
            Tab::Brief => "brief",
            Tab::Blank => "blank",
            Tab::Pr => "pr",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Commits => "From commits",
            Tab::Brief => "From a Brief",
            Tab::Blank => "Blank",
            Tab::Pr => "Pull request",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Commits => Icon::GitCommitHorizontal,
            Tab::Brief => Icon::NotebookPen,
            Tab::Blank => Icon::SquarePen,
            Tab::Pr => Icon::GitPullRequest,
        }
    }

    fn disabled(self, is_git: bool) -> bool {
        match self {
            Tab::Commits => !is_git,
            Tab::Brief | Tab::Blank => false,
            Tab::Pr => true,
        }
    }
}

fn tab_id(pid: &str, t: Tab) -> String {
    format!("new-{pid}-tab-{}", t.key())
}

/// The New Demo sheet. `is_git` picks the first tab; `can_plan` reads whether the config is set up.
pub fn new_demo(pid: String, is_git: bool, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let tab = Signal::new(if is_git { Tab::Commits } else { Tab::Brief });
    let tablist = E::new("div")
        .class("tabs")
        .attr("role", "tablist")
        .attr("aria-label", "Plan the Demo from")
        .children(Tab::ALL.into_iter().map(|t| tab_button(t, &pid, is_git, tab.clone())));
    let head = E::new("header")
        .class("new-demo-head")
        .child(
            E::new("h2")
                .attr("id", &format!("new-{pid}"))
                .text("New Demo"),
        )
        .child(tablist);

    let panel_pid = pid.clone();
    E::new("section")
        .class("new-demo")
        .attr("aria-labelledby", &format!("new-{pid}"))
        .child(head)
        .region(
            move || tab.get(),
            move |t: &Tab| vec![panel(*t, &panel_pid, can_plan.clone())],
        )
}

fn tab_button(t: Tab, pid: &str, is_git: bool, tab: Signal<Tab>) -> E {
    let disabled = t.disabled(is_git);
    let id = tab_id(pid, t);
    let selected = tab.clone();
    let key_tab = tab.clone();
    let key_pid = pid.to_owned();
    let mut b = E::new("button")
        .class("tab")
        .attr("type", "button")
        .attr("role", "tab")
        .attr("id", &id)
        .flag("disabled", disabled)
        .bind_attr_with("aria-selected", move || {
            Some(if selected.get() == t { "true" } else { "false" }.to_owned())
        })
        .bind_attr_with("tabindex", {
            let tab = tab.clone();
            move || Some(if tab.get() == t { "0" } else { "-1" }.to_owned())
        })
        .child(icon(t.icon(), 16))
        .text(&format!(" {}", t.label()));
    if t == Tab::Pr {
        b = b.attr("title", "Coming in M3");
    }
    if !disabled {
        b = b
            .on_click(move || key_tab.set(t))
            .on("keydown", move |ev| on_tab_key(ev, &key_pid, is_git, t, &tab));
    }
    b
}

/// Arrow keys, Home and End move between the enabled tabs, selecting and focusing the new one.
fn on_tab_key(ev: Event, pid: &str, is_git: bool, cur: Tab, tab: &Signal<Tab>) {
    let Some(k) = ev.dyn_ref::<KeyboardEvent>() else { return };
    let enabled: Vec<Tab> = Tab::ALL.into_iter().filter(|t| !t.disabled(is_git)).collect();
    let Some(at) = enabled.iter().position(|t| *t == cur) else { return };
    let n = enabled.len();
    let next = match k.key().as_str() {
        "ArrowRight" => enabled.get((at + 1) % n).copied(),
        "ArrowLeft" => enabled.get((at + n - 1) % n).copied(),
        "Home" => enabled.first().copied(),
        "End" => enabled.last().copied(),
        _ => None,
    };
    let Some(next) = next else { return };
    ev.prevent_default();
    tab.set(next);
    if let Some(el) = dom::by_id(&tab_id(pid, next)).and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.focus();
    }
}

fn panel(t: Tab, pid: &str, can_plan: Rc<dyn Fn() -> bool>) -> E {
    match t {
        Tab::Commits => commits_panel(pid.to_owned(), can_plan).attr("role", "tabpanel").attr(
            "aria-labelledby",
            &tab_id(pid, t),
        ),
        Tab::Brief => tab_panel(pid, t, brief_form(pid.to_owned(), can_plan)),
        Tab::Blank => tab_panel(pid, t, blank_form(pid.to_owned(), can_plan)),
        // Disabled until M3, so it is never the selected tab.
        Tab::Pr => E::new("div").class("new-demo-panel"),
    }
}

fn tab_panel(pid: &str, t: Tab, form: E) -> E {
    E::new("div")
        .class("new-demo-panel")
        .attr("role", "tabpanel")
        .attr("aria-labelledby", &tab_id(pid, t))
        .child(form)
}

fn error_banner(message: &str) -> E {
    E::new("div")
        .class("empty error")
        .attr("role", "alert")
        .text(message)
}

fn navigate(hash: &str) {
    if let Some(w) = dom::window() {
        let _ = w.location().set_hash(hash);
    }
}

/// A Demo planned from a Brief: what to show, in the author's words, and the Target App as it is now.
fn brief_form(pid: String, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let brief = Signal::new(String::new());
    let busy = Signal::new(false);
    let error: Signal<Option<String>> = Signal::new(None);

    let submit_pid = pid.clone();
    let (s_brief, s_busy, s_error) = (brief.clone(), busy.clone(), error.clone());
    let disabled_brief = brief.clone();
    let disabled_busy = busy.clone();
    let text_busy = busy.clone();
    let can = can_plan.clone();

    let textarea = E::new("textarea")
        .class("textarea")
        .attr("rows", "4")
        .attr(
            "placeholder",
            "e.g. Sign in, add a task called “Ship the launch post”, then mark it done",
        )
        .bind_value(brief.clone());

    let foot = E::new("div")
        .class("compose-foot")
        .child(
            E::new("p")
                .class("muted meta")
                .text("The planner opens the Target App as it is now and writes the Steps. No commits needed."),
        )
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "submit")
                .bind_flag("disabled", move || {
                    disabled_busy.get()
                        || !can()
                        || disabled_brief.with(|b| b.trim().is_empty())
                })
                .child(icon(Icon::Plus, 16))
                .text_with(move || if text_busy.get() { " Planning…" } else { " Plan Demo" }.to_owned()),
        );

    E::new("form")
        .class("compose")
        .on_submit(move || {
            let text = s_brief.with_untracked(|b| b.trim().to_owned());
            s_busy.set(true);
            s_error.set(None);
            let (pid, busy, error) = (submit_pid.clone(), s_busy.clone(), s_error.clone());
            spawn_local(async move {
                match client::plan_brief(&pid, &text).await {
                    Ok(demo) => navigate(&demo_href(&demo.id)),
                    Err(f) => {
                        error.set(Some(f.message));
                        busy.set(false);
                    }
                }
            });
        })
        .child(
            E::new("label")
                .class("field")
                .child(
                    E::new("span")
                        .class("field-label")
                        .text("What should the Demo show?"),
                )
                .child(textarea),
        )
        .child(foot)
        .region(move || error.get(), |e: &Option<String>| {
            e.iter().map(|m| error_banner(m)).collect()
        })
}

/// A Demo written by hand on the Live Page: a title, no Change, no planner.
fn blank_form(pid: String, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let title = Signal::new(String::new());
    let busy = Signal::new(false);
    let error: Signal<Option<String>> = Signal::new(None);

    let submit_pid = pid.clone();
    let (s_title, s_busy, s_error) = (title.clone(), busy.clone(), error.clone());
    let disabled_title = title.clone();
    let disabled_busy = busy.clone();
    let text_busy = busy.clone();
    let can = can_plan.clone();

    let input = E::new("input")
        .class("input")
        .attr("placeholder", "e.g. Exporting a report")
        .bind_value(title.clone());

    let foot = E::new("div")
        .class("compose-foot")
        .child(
            E::new("p")
                .class("muted meta")
                .text("Show it once on the Live Page and the Studio writes the Steps. No commits or planner needed."),
        )
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "submit")
                .bind_flag("disabled", move || {
                    disabled_busy.get()
                        || !can()
                        || disabled_title.with(|t| t.trim().is_empty())
                })
                .child(icon(Icon::Plus, 16))
                .text_with(move || if text_busy.get() { " Creating…" } else { " Create Demo" }.to_owned()),
        );

    E::new("form")
        .class("compose")
        .on_submit(move || {
            let text = s_title.with_untracked(|t| t.trim().to_owned());
            s_busy.set(true);
            s_error.set(None);
            let (pid, busy, error) = (submit_pid.clone(), s_busy.clone(), s_error.clone());
            spawn_local(async move {
                match client::create_blank_demo(&pid, &text).await {
                    Ok(demo) => navigate(&demo_href(&demo.id)),
                    Err(f) => {
                        error.set(Some(f.message));
                        busy.set(false);
                    }
                }
            });
        })
        .child(
            E::new("label")
                .class("field")
                .child(E::new("span").class("field-label").text("Title"))
                .child(input),
        )
        .child(foot)
        .region(move || error.get(), |e: &Option<String>| {
            e.iter().map(|m| error_banner(m)).collect()
        })
}
