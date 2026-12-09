//! Port of `packages/studio/src/components/StepPane.tsx`.

use std::rc::Rc;

use d2d_api::{DemoDetail, Plan};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, HtmlElement, KeyboardEvent};

use crate::api::client;
use crate::api::plan_editor::PlanEditor;
use crate::components::action_list::{items, key_nav};
use crate::components::frame_grid::status_word;
use crate::components::outputs_tab::outputs_tab;
use crate::components::repair_card::repair_card;
use crate::components::start_point::{start_point, StartState};
use crate::components::step_detail::step_detail;
use crate::dom::{self, E};
use crate::rt::Signal;
use crate::support::plan::{add_step, set_narration, RetargetField};
use crate::support::popover::Popover;
use crate::support::run::frame_state;
use crate::ui::icons::{icon, Icon};

/// The More menu's panel, placed under its button and right-aligned (the TS `align="end"`).
const MENU_STYLE: &str = "position: absolute; top: calc(100% + 4px); right: 0; z-index: 30";

const PLAN_TAB: &str = "step-tab-plan";
const OUTPUTS_TAB: &str = "step-tab-outputs";

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Plan,
    Outputs,
}

impl Tab {
    fn id(self) -> &'static str {
        match self {
            Tab::Plan => PLAN_TAB,
            Tab::Outputs => OUTPUTS_TAB,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Plan => "Plan",
            Tab::Outputs => "Outputs",
        }
    }
}

/// What the Pane keeps across rebuilds (the TS component's `useState`s). The Pane is rebuilt whenever the Demo changes,
/// so the caller builds one per Demo view and passes it in.
#[derive(Clone)]
pub struct PaneState {
    tab: Signal<Tab>,
    /// Whether the current Step is open; `false` means every Step is collapsed.
    expanded: Signal<bool>,
    drafting: Signal<bool>,
    /// A Rewrite is with the planner.
    rewriting: Signal<bool>,
    /// What the author is asking the Rewrite to change.
    rewrite_say: Signal<String>,
    /// What the last Rewrite changed, one line each.
    rewrite_changes: Signal<Vec<String>>,
    outputs_busy: Signal<bool>,
    pub start: StartState,
}

impl PaneState {
    pub fn new() -> Self {
        PaneState {
            tab: Signal::new(Tab::Plan),
            expanded: Signal::new(true),
            drafting: Signal::new(false),
            rewriting: Signal::new(false),
            rewrite_say: Signal::new(String::new()),
            rewrite_changes: Signal::new(Vec::new()),
            outputs_busy: Signal::new(false),
            start: StartState::new(),
        }
    }
}

/// Everything the Pane reads and reports. `current` is -1 for Setup. The caller owns the selection and the Plan editor.
#[derive(Clone)]
pub struct PaneCtx {
    /// The Demo with the draft Plan.
    pub demo: Rc<DemoDetail>,
    pub editor: PlanEditor,
    pub current: Signal<i32>,
    pub action: Signal<Option<usize>>,
    pub failed: Signal<Option<usize>>,
    pub locked: Signal<bool>,
    pub unsaved: Signal<bool>,
    pub recording: Signal<bool>,
    pub deciding: Signal<bool>,
    pub project_profile: Option<String>,
    pub state: PaneState,
    pub on_select: Rc<dyn Fn(i32)>,
    pub on_pick: Rc<dyn Fn(i32, usize, RetargetField)>,
    pub on_decide: Rc<dyn Fn(bool)>,
    pub on_delete: Rc<dyn Fn()>,
    pub on_collapse: Rc<dyn Fn()>,
    pub on_error: Rc<dyn Fn(String)>,
}

/// The right-hand pane: Start Point, Setup and every Step as an accordion (Plan tab), or the outputs (Outputs tab).
pub fn step_pane(cx: PaneCtx) -> E {
    let side_head = E::new("div").class("side-head").child(tab_list(&cx)).child(tools(&cx));
    let tabs = E::new("div")
        .class("pane-tabs")
        .child(side_head)
        .child(panel(&cx, Tab::Plan))
        .child(panel(&cx, Tab::Outputs));
    E::new("aside").class("step-pane").attr("aria-label", "Steps").child(tabs)
}

fn tab_list(cx: &PaneCtx) -> E {
    E::new("div")
        .class("tabs")
        .attr("role", "tablist")
        .attr("aria-label", "Demo sections")
        .child(tab_button(cx, Tab::Plan))
        .child(tab_button(cx, Tab::Outputs))
        .on("keydown", {
            let tab = cx.state.tab.clone();
            move |ev: Event| tab_key(&ev, &tab)
        })
}

fn tab_button(cx: &PaneCtx, t: Tab) -> E {
    let tab = cx.state.tab.clone();
    let (selected, index, click) = (tab.clone(), tab.clone(), tab.clone());
    E::new("button")
        .class("tab")
        .attr("type", "button")
        .attr("role", "tab")
        .attr("id", t.id())
        .bind_attr_with("aria-selected", move || Some((selected.get() == t).to_string()))
        .bind_attr_with("tabindex", move || Some(if index.get() == t { "0" } else { "-1" }.to_owned()))
        .bind_flag("data-selected", move || tab.get() == t)
        .text(t.label())
        .on_click(move || click.set(t))
}

/// Arrow keys switch between the two tabs, Home and End pick the first and last, and focus follows.
fn tab_key(ev: &Event, tab: &Signal<Tab>) {
    let Some(k) = ev.dyn_ref::<KeyboardEvent>() else { return };
    let next = match k.key().as_str() {
        "ArrowRight" | "ArrowLeft" => {
            if tab.get() == Tab::Plan {
                Tab::Outputs
            } else {
                Tab::Plan
            }
        }
        "Home" => Tab::Plan,
        "End" => Tab::Outputs,
        _ => return,
    };
    ev.prevent_default();
    tab.set(next);
    if let Some(el) = dom::by_id(next.id()).and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.focus();
    }
}

/// The More menu (Delete Demo) and the button that collapses the pane.
fn tools(cx: &PaneCtx) -> E {
    let pop = Popover::new();
    let menu = E::new("div")
        .class("menu")
        .attr("role", "menu")
        .attr("tabindex", "-1")
        .bind_attr_with("style", {
            let p = pop.clone();
            move || Some(if p.is_open() { MENU_STYLE.to_owned() } else { format!("{MENU_STYLE}; display: none") })
        })
        .child(delete_item(cx, &pop));
    let menu_el: Element = menu.el().clone();
    let trigger = E::new("button")
        .class("icon-btn")
        .attr("type", "button")
        .attr("aria-label", "More Demo actions")
        .attr("aria-haspopup", "menu")
        .bind_attr_with("aria-expanded", {
            let p = pop.clone();
            move || Some(p.is_open().to_string())
        })
        .child(icon(Icon::MoreHorizontal, 16));
    let trigger_el: Element = trigger.el().clone();
    let trigger = trigger.on_click({
        let (p, menu_el) = (pop.clone(), menu_el.clone());
        move || {
            p.set_open(!p.is_open());
            if p.is_open() {
                if let Some(first) = items(&menu_el).first() {
                    let _ = first.focus();
                }
            }
        }
    });
    let menu = menu.on("keydown", {
        let (p, menu_el) = (pop.clone(), menu_el.clone());
        move |ev: Event| key_nav(&ev, &menu_el, &trigger_el, &p)
    });
    let wrapper = E::new("span").attr("style", "position: relative").child(trigger).child(menu);
    pop.set_root(wrapper.el().as_ref());

    let collapse = cx.on_collapse.clone();
    E::new("span")
        .class("side-head-tools")
        .child(wrapper)
        .child(
            E::new("button")
                .class("icon-btn")
                .attr("type", "button")
                .attr("aria-label", "Collapse the Step pane")
                .on_click(move || collapse())
                .child(icon(Icon::PanelRightClose, 16)),
        )
}

fn delete_item(cx: &PaneCtx, pop: &Popover) -> E {
    let (p, on_delete) = (pop.clone(), cx.on_delete.clone());
    let (recording, locked) = (cx.recording.clone(), cx.locked.clone());
    E::new("button")
        .class("menu-item")
        .attr("type", "button")
        .attr("role", "menuitem")
        .bind_flag("disabled", move || recording.get() || locked.get())
        .on_click(move || {
            p.set_open(false);
            on_delete();
        })
        .child(icon(Icon::Trash2, 16))
        .text(" Delete Demo")
}

/// One tab's body. It is hidden unless selected, and its content is built only while selected (as TabsPanel mounts).
fn panel(cx: &PaneCtx, t: Tab) -> E {
    let tab = cx.state.tab.clone();
    let open_tab = tab.clone();
    let (locked, unsaved) = (cx.locked.clone(), cx.unsaved.clone());
    let cx = cx.clone();
    E::new("div")
        .class("side-body")
        .attr("role", "tabpanel")
        .bind_flag("hidden", move || tab.get() != t)
        .region(
            move || (open_tab.get() == t, t == Tab::Outputs && (locked.get() || unsaved.get())),
            move |key: &(bool, bool)| {
                if !key.0 {
                    return Vec::new();
                }
                match t {
                    Tab::Plan => plan_tab(&cx),
                    Tab::Outputs => vec![outputs_tab(&cx.demo, key.1, cx.state.outputs_busy.clone(), cx.on_error.clone())],
                }
            },
        )
}

fn plan_tab(cx: &PaneCtx) -> Vec<E> {
    let mut body = Vec::new();
    body.extend(repair_card(&cx.demo, cx.deciding.clone(), cx.on_decide.clone()));
    body.push(start_point(cx));
    body.push(steps(cx));
    body
}

/// The Steps list. It is rebuilt when the Step count or Setup changes; narration and status are live inside each item.
fn steps(cx: &PaneCtx) -> E {
    let class = if cx.demo.start_point_set { "steps" } else { "steps muted-until-start" };
    let (ed, cx2) = (cx.editor.clone(), cx.clone());
    E::new("div").class(class).region(
        move || ed.plan.with(|p| (p.steps.len(), p.setup.as_ref().is_some_and(|s| !s.is_empty()))),
        move |key: &(usize, bool)| steps_body(&cx2, key.0, key.1),
    )
}

fn steps_body(cx: &PaneCtx, count: usize, has_setup: bool) -> Vec<E> {
    let mut body = Vec::new();
    if count == 0 && !has_setup {
        body.push(
            E::new("p")
                .class("empty-steps")
                .text("No Steps yet. Turn on ")
                .child(E::new("strong").text("Teach"))
                .text(" and do it once on the Live Page, or ")
                .child(E::new("strong").text("Pick"))
                .text(" an element."),
        );
    }
    body.push(accordion(cx, count, has_setup));
    body.push(footer(cx));
    body
}

fn accordion(cx: &PaneCtx, count: usize, has_setup: bool) -> E {
    let mut items = Vec::new();
    if has_setup {
        items.push(step_item(cx, -1));
    }
    items.extend((0..count).map(|i| step_item(cx, i as i32)));
    E::new("div").class("step-accordion").children(items)
}

/// Whether the item for `step` is open: the pane is expanded and `step` is the current Step.
fn open_of(cx: &PaneCtx, step: i32) -> impl Fn() -> bool + 'static {
    let (current, expanded) = (cx.current.clone(), cx.state.expanded.clone());
    move || expanded.get() && current.get() == step
}

/// One accordion item. `step` is -1 for Setup. Clicking the open item collapses it; clicking any other selects it.
fn step_item(cx: &PaneCtx, step: i32) -> E {
    let open = open_of(cx, step);
    let trigger = E::new("button")
        .class("step-trigger")
        .attr("type", "button")
        .bind_attr_with("aria-expanded", move || Some(open().to_string()))
        .on_click({
            let (current, expanded, on_select) = (cx.current.clone(), cx.state.expanded.clone(), cx.on_select.clone());
            move || {
                if expanded.get_untracked() && current.get_untracked() == step {
                    expanded.set(false);
                } else {
                    on_select(step);
                    expanded.set(true);
                }
            }
        });

    let trigger = if step < 0 {
        trigger
            .child(E::new("span").class("step-num").text("Setup"))
            .child(E::new("span").class("sr-only").text(": "))
            .child(E::new("span").class("step-line muted").text("Runs before filming, never shown"))
    } else {
        let (line_ed, text_ed) = (cx.editor.clone(), cx.editor.clone());
        let line = E::new("span")
            .bind_class(move || {
                if narration_of(&line_ed, step).is_empty() { "step-line needs".to_owned() } else { "step-line".to_owned() }
            })
            .text_with(move || {
                let narration = narration_of(&text_ed, step);
                if narration.is_empty() { "Needs Narration".to_owned() } else { narration }
            });
        let (recording, demo) = (cx.recording.clone(), cx.demo.clone());
        trigger
            .child(
                E::new("span")
                    .class("step-num")
                    .child(E::new("span").class("sr-only").text("Step "))
                    .text(&format!("{:02}", step + 1)),
            )
            .child(E::new("span").class("sr-only").text(": "))
            .child(line)
            .child(E::new("span").class("sr-only").text(", "))
            .region(
                move || recording.get(),
                move |rec: &bool| vec![status_word(frame_state(&demo, step, *rec))],
            )
    };

    let panel = E::new("div")
        .class("step-panel")
        .bind_flag("hidden", {
            let open = open_of(cx, step);
            move || !open()
        })
        .region(
            {
                let current = cx.current.clone();
                move || current.get() == step
            },
            {
                let cx = cx.clone();
                move |on: &bool| if *on { vec![step_detail(&cx, step)] } else { Vec::new() }
            },
        );

    E::new("div")
        .class("step-item")
        .attr("data-step", &step.to_string())
        .bind_flag("data-open", open_of(cx, step))
        .child(E::new("h3").class("step-header").child(trigger))
        .child(panel)
}

/// The Plan's narration for `step`, trimmed; empty when it has none.
fn narration_of(editor: &PlanEditor, step: i32) -> String {
    editor.plan.with(|p| p.steps.get(step as usize).map(|s| s.narration.trim().to_owned()).unwrap_or_default())
}

fn empty_count(editor: &PlanEditor) -> usize {
    editor.plan.with(|p| p.steps.iter().filter(|s| s.narration.trim().is_empty()).count())
}

fn footer(cx: &PaneCtx) -> E {
    let add = E::new("button")
        .class("btn small")
        .attr("type", "button")
        .bind_flag("disabled", {
            let locked = cx.locked.clone();
            move || locked.get()
        })
        .on_click({
            let (editor, on_select, expanded) = (cx.editor.clone(), cx.on_select.clone(), cx.state.expanded.clone());
            move || {
                let added_at = editor.plan.with_untracked(|p| p.steps.len()) as i32;
                editor.edit(add_step);
                on_select(added_at);
                expanded.set(true);
            }
        })
        .child(icon(Icon::Plus, 16))
        .text(" Add Step");

    let (ed, drafting) = (cx.editor.clone(), cx.state.drafting.clone());
    let draft_cx = cx.clone();
    let buttons = E::new("div").class("pane-foot").child(add).region(
        move || (empty_count(&ed), drafting.get()),
        move |key: &(usize, bool)| {
            if key.0 == 0 {
                Vec::new()
            } else {
                vec![draft_button(&draft_cx, key.0, key.1)]
            }
        },
    );
    E::new("div").class("pane-foot-stack").child(buttons).child(rewrite_box(cx))
}

/// A Rewrite: the author says what to change ("skip Step 3") and the planner changes the Plan. The answer goes
/// through the editor like any other edit, so it is saved the same way and Steps it left alone keep their Takes.
fn rewrite_box(cx: &PaneCtx) -> E {
    let planner = cx.demo.settings.planner.is_some();
    let (say, busy, changes) = (cx.state.rewrite_say.clone(), cx.state.rewriting.clone(), cx.state.rewrite_changes.clone());
    let input = E::new("input")
        .class("input")
        .attr("aria-label", "Change the Plan by saying what to change")
        .attr("placeholder", if planner { "Say what to change, e.g. skip Step 3" } else { "No planner is set up: add a key or install claude" })
        .bind_flag("disabled", {
            let (locked, busy) = (cx.locked.clone(), busy.clone());
            move || locked.get() || busy.get() || !planner
        })
        .bind_value(say.clone());
    let button = E::new("button")
        .class("btn small")
        .attr("type", "submit")
        .bind_flag("disabled", {
            let (locked, busy, say, editor) = (cx.locked.clone(), busy.clone(), say.clone(), cx.editor.clone());
            move || locked.get() || busy.get() || !planner || say.with(|s| s.trim().is_empty()) || editor.plan.with(|p| p.steps.is_empty())
        })
        .child(icon(Icon::Sparkles, 16))
        .text_with({
            let busy = busy.clone();
            move || if busy.get() { " Rewriting…" } else { " Rewrite" }.to_owned()
        });
    let (editor, did, on_error) = (cx.editor.clone(), cx.demo.summary.id.clone(), cx.on_error.clone());
    let (s_say, s_busy, s_changes) = (say, busy, changes.clone());
    E::new("form")
        .class("rewrite")
        .on_submit(move || {
            let text = s_say.with_untracked(|s| s.trim().to_owned());
            if text.is_empty() || s_busy.get_untracked() {
                return;
            }
            s_busy.set(true);
            s_changes.set(Vec::new());
            let plan = editor.plan.get_untracked();
            let (editor, did, on_error, say, busy, changes) =
                (editor.clone(), did.clone(), on_error.clone(), s_say.clone(), s_busy.clone(), s_changes.clone());
            spawn_local(async move {
                match client::rewrite_plan(&did, &plan, &text).await {
                    Ok(r) if r.changes.is_empty() => changes.set(vec!["Nothing changed: the planner returned the same Plan.".to_owned()]),
                    Ok(r) => {
                        let next = r.plan;
                        editor.edit(move |_: &Plan| next);
                        changes.set(r.changes);
                        say.set(String::new());
                    }
                    Err(e) => on_error(e.message),
                }
                busy.set(false);
            });
        })
        .child(E::new("div").class("rewrite-row").child(input).child(button))
        .region(
            move || changes.get(),
            |lines: &Vec<String>| {
                if lines.is_empty() {
                    Vec::new()
                } else {
                    vec![E::new("ul").class("muted meta rewrite-changes").attr("role", "status").children(lines.iter().map(|l| E::new("li").text(l)))]
                }
            },
        )
}

/// Drafts a Narration for every Step that has none. Disabled without a planner, while drafting, or when locked.
fn draft_button(cx: &PaneCtx, count: usize, drafting: bool) -> E {
    let planner = cx.demo.settings.planner.is_some();
    let label = if drafting {
        "Drafting…".to_owned()
    } else if count == 1 {
        "Draft the empty Narration".to_owned()
    } else {
        format!("Draft {count} empty Narrations")
    };
    let (locked, busy) = (cx.locked.clone(), cx.state.drafting.clone());
    let button = E::new("button")
        .class("btn small")
        .attr("type", "button")
        .bind_flag("disabled", move || locked.get() || busy.get() || !planner)
        .child(icon(Icon::Sparkles, 16))
        .text(&label)
        .on_click({
            let (editor, did, on_error, drafting) =
                (cx.editor.clone(), cx.demo.summary.id.clone(), cx.on_error.clone(), cx.state.drafting.clone());
            move || draft_all(&editor, did.clone(), drafting.clone(), on_error.clone())
        });
    if planner {
        button
    } else {
        button.attr("title", "No planner is set up: add a key or install claude")
    }
}

fn draft_all(editor: &PlanEditor, did: String, drafting: Signal<bool>, on_error: Rc<dyn Fn(String)>) {
    drafting.set(true);
    let plan = editor.plan.get_untracked();
    let editor = editor.clone();
    spawn_local(async move {
        match client::draft_narration(&did, &plan, None).await {
            Ok(drafted) => {
                for n in drafted.narrations {
                    let step = n.step as i32;
                    editor.edit(move |p: &Plan| set_narration(p, step, &n.text));
                }
            }
            Err(e) => on_error(e.message),
        }
        drafting.set(false);
    });
}
