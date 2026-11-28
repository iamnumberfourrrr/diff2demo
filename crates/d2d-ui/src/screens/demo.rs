//! Port of `packages/studio/src/screens/DemoScreen.tsx`: loads one Demo and lays out its Studio view.
//!
//! The Plan is edited through `PlanEditor` and read reactively. The Demo snapshot (everything but
//! the Plan and `updated_at`) drives the rebuilt regions, so an autosave never rebuilds the Live
//! Page or the Step pane.

use std::future::Future;
use std::rc::Rc;

use d2d_api::{DemoDetail, DemoState, Job, JobKind, Plan, RunFailure};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::api::client::{self, Failure, Res};
use crate::api::plan_editor::{use_plan_editor, PlanEditor, SaveStatus};
use crate::api::store;
use crate::components::frame_grid::{duration_of, frame_grid};
use crate::components::live::{live_stage, Retarget};
use crate::components::step_pane::{step_pane, PaneCtx, PaneState};
use crate::components::marks::status_dot;
use crate::components::top_bar::{top_bar, Active};
use crate::dom::{self, E};
use crate::format::{demo_state_label, is_active, is_locked_state, seconds, state_tone, Tone};
use crate::router::project_href;
use crate::rt::{memo, Signal};
use crate::support::run::{active_failure, frame_state, unfilmed, FrameState};
use crate::support::plan::RetargetField;
use crate::support::stored::Flag;
use crate::ui::icon_data::Icon;
use crate::ui::icons::icon;

// ---------------------------------------------------------------------------------------------
// Entry point and phases
// ---------------------------------------------------------------------------------------------

#[derive(Clone, PartialEq)]
enum Phase {
    Loading,
    Failed(String),
    Loaded,
}

/// The Demo snapshot. Its `PartialEq` ignores the Plan and `updated_at`, so a Plan autosave does
/// not count as a change; the Plan is always read from the editor, never from this value.
#[derive(Clone)]
struct Snapshot(DemoDetail);

impl PartialEq for Snapshot {
    fn eq(&self, other: &Self) -> bool {
        let mut mine = self.0.clone();
        mine.plan = other.0.plan.clone();
        mine.summary.updated_at = other.0.summary.updated_at.clone();
        mine == other.0
    }
}

fn snapshot(did: &str) -> Option<Snapshot> {
    store::with_state(|s| s.demos.get(did).cloned()).map(Snapshot)
}

fn phase(did: &str) -> Phase {
    store::with_state(|s| {
        if s.demos.contains_key(did) {
            Phase::Loaded
        } else if let Some(f) = s.demo_errors.get(did) {
            Phase::Failed(f.message.clone())
        } else {
            Phase::Loading
        }
    })
}

/// The screen's nodes, placed in `div.workspace-main`. A `display: contents` wrapper hosts the
/// phase region, so the loaded layout keeps the TS fragment's children as direct children.
pub fn view(demo_id: &str) -> Vec<E> {
    let did: Rc<str> = Rc::from(demo_id);
    let load = did.to_string();
    spawn_local(async move {
        let _ = store::load_demo(&load).await;
    });
    let key_did = did.clone();
    let body = E::new("div").attr("style", "display: contents").region(
        move || phase(&key_did),
        move |p| match p {
            Phase::Loaded => match store::with_state(|s| s.demos.get(&*did).cloned()) {
                Some(demo) => demo_view(&did, demo),
                None => vec![loading_screen()],
            },
            Phase::Failed(message) => vec![failed_screen(message)],
            Phase::Loading => vec![loading_screen()],
        },
    );
    vec![body]
}

fn back_link() -> E {
    E::new("a")
        .class("back")
        .attr("href", "#/")
        .child(icon(Icon::ArrowLeft, 16))
        .text(" Projects")
}

fn loading_screen() -> E {
    E::new("div").class("screen demo").child(back_link()).child(
        E::new("div")
            .class("demo-loading skeleton")
            .attr("aria-label", "Loading the Demo"),
    )
}

fn failed_screen(message: &str) -> E {
    E::new("div").class("screen demo").child(back_link()).child(
        E::new("div")
            .class("empty error")
            .child(E::new("strong").text("This Demo could not be loaded."))
            .child(E::new("p").text(message)),
    )
}

// ---------------------------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------------------------

fn with_plan(demo: &DemoDetail, plan: Plan) -> DemoDetail {
    let mut next = demo.clone();
    next.plan = plan;
    next
}

fn first_index(plan: &Plan) -> i32 {
    if plan.setup.as_ref().is_some_and(|s| !s.is_empty()) {
        -1
    } else {
        0
    }
}

/// The failed Step (or the Setup, when negative): the active failure, else the repair proposal.
fn failed_step(demo: &DemoDetail) -> Option<i32> {
    active_failure(demo.run.as_ref())
        .map(|f| f.step)
        .or_else(|| demo.run.as_ref().and_then(|r| r.proposal.as_ref()).map(|p| p.step))
}

fn failure_where(failed: Option<i32>) -> String {
    match failed {
        None => String::new(),
        Some(n) if n < 0 => "Setup".to_owned(),
        Some(n) => format!("Step {}", n + 1),
    }
}

/// The Film gate: what Film would record, and why it is blocked.
#[derive(Clone, PartialEq)]
struct Gate {
    to_film: Vec<usize>,
    steps: usize,
    blocked: Option<String>,
}

fn gate(demo: &DemoDetail, plan: &Plan, unsaved: bool) -> Gate {
    let to_film = unfilmed(demo);
    let all: Vec<usize> = (0..plan.steps.len()).collect();
    let targets = if to_film.is_empty() { &all } else { &to_film };
    let silent: Vec<String> = targets
        .iter()
        .filter(|&&i| plan.steps.get(i).is_some_and(|s| s.narration.trim().is_empty()))
        .map(|i| (i + 1).to_string())
        .collect();
    let blocked = if unsaved {
        Some("Save the Plan first.".to_owned())
    } else if !silent.is_empty() {
        Some(format!("Step {} needs Narration first.", silent.join(", ")))
    } else {
        None
    };
    Gate { to_film, steps: plan.steps.len(), blocked }
}

fn film_label(g: &Gate) -> String {
    let k = g.to_film.len();
    if k == 0 {
        "Film every Step again".to_owned()
    } else if k == g.steps {
        "Film every Step".to_owned()
    } else {
        format!("Film {k} {}", if k == 1 { "Step" } else { "Steps" })
    }
}

fn can_render(state: Option<DemoState>) -> bool {
    matches!(state, Some(DemoState::Recorded | DemoState::Rendered))
}

fn meta_line(demo: &DemoDetail) -> String {
    let n = demo.plan.steps.len();
    let mut parts = vec![format!("{n} {}", if n == 1 { "Step" } else { "Steps" })];
    let durations: Vec<Option<f64>> = (0..n).map(|i| duration_of(demo, i)).collect();
    if durations.iter().all(Option::is_some) {
        let total: f64 = durations.iter().flatten().sum();
        parts.push(seconds(total));
    }
    if let Some(planner) = demo.settings.planner.as_ref() {
        if demo.summary.change.is_some() || demo.summary.brief.is_some() {
            parts.push(format!("planned by {}", planner_id(planner.provider)));
        }
    }
    parts.join(" · ")
}

/// The planner's config id, as the TS `planned by {provider}` shows it.
fn planner_id(provider: d2d_types::config::PlannerProviderId) -> &'static str {
    use d2d_types::config::PlannerProviderId as P;
    match provider {
        P::Anthropic => "anthropic",
        P::Openai => "openai",
        P::Openrouter => "openrouter",
        P::ClaudeCode => "claude-code",
    }
}

// ---------------------------------------------------------------------------------------------
// Shared state
// ---------------------------------------------------------------------------------------------

/// Everything the Demo view's regions and handlers share. Cheap to clone (signals and `Rc`s).
#[derive(Clone)]
struct Ctx {
    did: Rc<str>,
    snap: Signal<Option<Snapshot>>,
    editor: PlanEditor,
    step: Signal<i32>,
    current: Signal<i32>,
    action: Signal<Option<usize>>,
    failed_action: Signal<Option<usize>>,
    retarget: Signal<Option<Retarget>>,
    error: Signal<Option<String>>,
    deciding: Signal<bool>,
    storyboard: Signal<bool>,
    storyboard_key: Rc<str>,
    pane: Flag,
    locked: Signal<bool>,
    unsaved: Signal<bool>,
    recording: Signal<bool>,
    project: Signal<Option<(String, Option<String>)>>,
    pane_state: PaneState,
}

impl Ctx {
    fn plan(&self) -> Plan {
        self.editor.plan.get_untracked()
    }

    /// The snapshot with the current Plan, untracked (for handlers).
    fn demo_now(&self) -> Option<DemoDetail> {
        let plan = self.plan();
        self.snap.with_untracked(|s| s.as_ref().map(|s| with_plan(&s.0, plan)))
    }

    fn select(&self, s: i32) {
        self.step.set(s);
        self.action.set(None);
    }

    fn set_storyboard(&self, on: bool) {
        self.storyboard.set(on);
        dom::storage_set(&self.storyboard_key, if on { "true" } else { "false" });
    }

    fn pick(&self, step: i32, action: usize, field: RetargetField) {
        let field = match field {
            RetargetField::To => "to",
            RetargetField::Selector => "selector",
        };
        self.retarget.set(Some((step, action as u32, field.to_owned())));
        self.set_storyboard(false);
    }

    fn decide(&self, accept: bool) {
        self.deciding.set(true);
        self.error.set(None);
        let (did, deciding, error) = (self.did.to_string(), self.deciding.clone(), self.error.clone());
        spawn_local(async move {
            match client::decide_repair(&did, accept).await {
                Ok(demo) => store::put_demo(demo),
                Err(e) => error.set(Some(e.message)),
            }
            deciding.set(false);
        });
    }

    fn remove(&self) {
        let Some(demo) = self.snap.with_untracked(|s| s.as_ref().map(|s| s.0.summary.clone())) else {
            return;
        };
        let msg = format!(
            "Delete \"{}\" and its files? This cannot be undone.",
            demo.title
        );
        let confirmed = dom::window()
            .and_then(|w| w.confirm_with_message(&msg).ok())
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        let (did, project, error) = (self.did.to_string(), demo.project_id.clone(), self.error.clone());
        self.error.set(None);
        spawn_local(async move {
            match client::remove_demo(&did).await {
                Ok(_) => {
                    store::drop_demo(&did);
                    if let Some(w) = dom::window() {
                        let _ = w.location().set_hash(&project_href(&project));
                    }
                }
                Err(e) => error.set(Some(e.message)),
            }
        });
    }
}

/// Runs a store-mutating request: clears the error, stores the returned Job, or reports the error.
fn run<F>(error: Signal<Option<String>>, fut: F)
where
    F: Future<Output = Res<Job>> + 'static,
{
    error.set(None);
    spawn_local(async move {
        match fut.await {
            Ok(job) => store::put_job(job),
            Err(e) => error.set(Some(e.message)),
        }
    });
}

fn gate_now(ctx: &Ctx) -> Option<Gate> {
    let plan = ctx.editor.plan.get();
    let unsaved = ctx.unsaved.get();
    ctx.snap
        .with(|s| s.as_ref().map(|s| gate(&with_plan(&s.0, plan.clone()), &plan, unsaved)))
}

fn select_step(ctx: &Ctx, s: i32) {
    ctx.select(s);
}

/// Arrow keys and j/k move the selected Step while the page has focus, not inside a field or a
/// live surface.
fn on_key(ctx: &Ctx, ev: &web_sys::KeyboardEvent) {
    if ctx.retarget.with_untracked(|r| r.is_some()) || ev.meta_key() || ev.ctrl_key() || ev.alt_key() {
        return;
    }
    if let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) {
        let tag = el.tag_name();
        let blocked = el.is_content_editable()
            || matches!(tag.as_str(), "INPUT" | "TEXTAREA" | "SELECT")
            || el.closest(".live-surface").ok().flatten().is_some();
        if blocked {
            return;
        }
    }
    let delta = match ev.key().as_str() {
        "j" | "ArrowDown" => 1,
        "k" | "ArrowUp" => -1,
        _ => return,
    };
    let plan = ctx.plan();
    let n = plan.steps.len() as i32;
    if n == 0 {
        return;
    }
    let cur = ctx.current.get_untracked();
    let next = (cur + delta).clamp(first_index(&plan), n - 1);
    if next == cur {
        return;
    }
    ev.prevent_default();
    select_step(ctx, next);
}

// ---------------------------------------------------------------------------------------------
// The loaded Demo view
// ---------------------------------------------------------------------------------------------

fn demo_view(did: &str, demo: DemoDetail) -> Vec<E> {
    let did: Rc<str> = Rc::from(did);

    let fallback = demo.clone();
    let editor = {
        let d = did.clone();
        use_plan_editor(move || {
            store::with_state(|s| s.demos.get(&*d).cloned()).unwrap_or_else(|| fallback.clone())
        })
    };
    let snap = {
        let d = did.clone();
        memo(move || snapshot(&d))
    };

    let step = Signal::new(failed_step(&demo).unwrap_or(0));
    let action = Signal::new(None::<usize>);
    let pane_state = PaneState::new();
    let retarget = Signal::new(None::<Retarget>);
    let error = Signal::new(None::<String>);
    let deciding = Signal::new(false);
    let storyboard_key: Rc<str> = Rc::from(format!("diff2demo.demo.{did}.storyboard"));
    let storyboard = Signal::new(dom::storage_get(&storyboard_key).is_some_and(|v| v == "true"));
    let pane = Flag::new("diff2demo.stepPane.open", || true);

    let job = {
        let d = did.clone();
        memo(move || {
            store::with_state(|s| {
                s.jobs.as_ref().and_then(|js| {
                    js.iter().find(|j| j.demo_id == *d && is_active(j.state)).cloned()
                })
            })
        })
    };
    let busy = {
        let job = job.clone();
        memo(move || job.with(|j| j.is_some()))
    };
    let recording = {
        let job = job.clone();
        memo(move || job.with(|j| j.as_ref().is_some_and(|j| j.kind == JobKind::Record)))
    };
    let state = {
        let d = did.clone();
        memo(move || store::with_state(|s| s.demos.get(&*d).map(|x| x.summary.state)))
    };
    let locked = {
        let (busy, state) = (busy.clone(), state.clone());
        memo(move || busy.get() || state.get().is_some_and(is_locked_state))
    };
    let unsaved = {
        let ed = editor.clone();
        memo(move || ed.status.get() != SaveStatus::Clean)
    };
    let current = {
        let (ed, step) = (editor.clone(), step.clone());
        memo(move || {
            let plan = ed.plan.get();
            let n = plan.steps.len() as i32;
            let s = step.get();
            if n == 0 {
                if s < 0 && first_index(&plan) < 0 {
                    -1
                } else {
                    0
                }
            } else {
                s.min(n - 1)
            }
        })
    };
    let failed_action = {
        let (snap, current) = (snap.clone(), current.clone());
        memo(move || {
            let cur = current.get();
            let failure = snap.with(|s| {
                s.as_ref()
                    .and_then(|s| active_failure(s.0.run.as_ref()).map(|f| (f.step, f.action)))
            });
            failure.filter(|(st, _)| *st == cur).map(|(_, a)| a as usize)
        })
    };
    let project = {
        let d = did.clone();
        memo(move || {
            store::with_state(|s| {
                s.demo_project(&d).map(|p| {
                    (p.name.clone(), p.config.as_ref().and_then(|c| c.auth_profile.clone()))
                })
            })
        })
    };

    let ctx = Ctx {
        did: did.clone(),
        snap,
        editor,
        step,
        current,
        action,
        failed_action,
        retarget,
        error,
        deciding,
        storyboard,
        storyboard_key,
        pane,
        locked,
        unsaved,
        recording,
        project,
        pane_state,
    };

    if let Some(w) = dom::window() {
        let key_ctx = ctx.clone();
        dom::listen(&w, "keydown", move |ev| {
            if let Ok(ev) = ev.dyn_into::<web_sys::KeyboardEvent>() {
                on_key(&key_ctx, &ev);
            }
        });
    }

    let mut out = top_bar(
        Active::Demo,
        Some(did.to_string()),
        Some(E::new("div").class("crumb").region(
            {
                let ctx = ctx.clone();
                move || (ctx.snap.get(), ctx.project.get())
            },
            |key| crumb_nodes(key),
        )),
        actions(&ctx),
    );
    out.push(main_view(&ctx));
    out
}

// ---------------------------------------------------------------------------------------------
// Top bar: crumb and actions
// ---------------------------------------------------------------------------------------------

fn crumb_nodes(key: &(Option<Snapshot>, Option<(String, Option<String>)>)) -> Vec<E> {
    let mut out = vec![E::new("span").text(
        key.1.as_ref().map_or("Project", |p| p.0.as_str()),
    )];
    let Some(snap) = &key.0 else { return out };
    let demo = &snap.0;
    if let Some(change) = &demo.summary.change {
        let sha = if change.uncommitted == Some(true) {
            "uncommitted".to_owned()
        } else if change.shas.len() == 1 {
            change.shas[0].get(..7).unwrap_or(&change.shas[0]).to_owned()
        } else {
            format!("{} commits", change.shas.len())
        };
        out.push(E::new("span").class("crumb-sep").attr("aria-hidden", "true").text("/"));
        out.push(E::new("code").class("sha-chip").text(&sha));
        out.push(E::new("span").class("crumb-subject").text(&change.subject));
    }
    if let Some(brief) = &demo.summary.brief {
        out.push(E::new("span").class("crumb-sep").attr("aria-hidden", "true").text("/"));
        out.push(E::new("code").class("sha-chip").text("Brief"));
        out.push(E::new("span").class("crumb-subject").attr("title", brief).text(brief));
    }
    out
}

fn actions(ctx: &Ctx) -> Vec<E> {
    vec![render_note(ctx), film_button(ctx), render_button(ctx)]
}

fn render_note(ctx: &Ctx) -> E {
    let show = {
        let ctx = ctx.clone();
        move || {
            gate_now(&ctx).is_some_and(|g| g.steps > 0)
                && !ctx.snap.with(|s| s.as_ref().is_some_and(|s| can_render(Some(s.0.summary.state))))
        }
    };
    let text = {
        let ctx = ctx.clone();
        move || {
            let k = gate_now(&ctx).map_or(0, |g| g.to_film.len());
            format!("{} still to film before Render.", if k == 1 { "1 Step".to_owned() } else { format!("{k} Steps") })
        }
    };
    E::new("span")
        .class("render-note")
        .bind_flag("hidden", move || !show())
        .text_with(text)
}

fn film_button(ctx: &Ctx) -> E {
    let c = ctx.clone();
    let disabled = move || {
        c.locked.get()
            || gate_now(&c).is_none_or(|g| g.steps == 0 || g.blocked.is_some())
    };
    let c = ctx.clone();
    let title = move || {
        gate_now(&c).map(|g| {
            g.blocked.unwrap_or_else(|| {
                if g.to_film.is_empty() {
                    "Films every Step again".to_owned()
                } else {
                    "Films every Step without a current Take; the others are replayed unfilmed".to_owned()
                }
            })
        })
    };
    let c = ctx.clone();
    let label = move || gate_now(&c).map_or_else(String::new, |g| film_label(&g));
    let c = ctx.clone();
    E::new("button")
        .class("btn")
        .attr("type", "button")
        .bind_flag("disabled", disabled)
        .bind_attr_with("title", title)
        .on_click(move || {
            let Some(demo) = c.demo_now() else { return };
            let plan = c.plan();
            let g = gate(&demo, &plan, c.unsaved.get_untracked());
            let targets: Option<Vec<u32>> = if g.to_film.is_empty() {
                Some((0..plan.steps.len() as u32).collect())
            } else {
                None
            };
            let did = c.did.to_string();
            run(c.error.clone(), async move { client::record(&did, targets.as_deref()).await });
        })
        .child(icon(Icon::Clapperboard, 16))
        .child(E::new("span").class("btn-text").text_with(label))
}

fn render_button(ctx: &Ctx) -> E {
    let c = ctx.clone();
    let rendered = move || c.snap.with(|s| s.as_ref().is_some_and(|s| s.0.summary.state == DemoState::Rendered));
    let c = ctx.clone();
    let disabled = move || {
        let ready = c.snap.with(|s| can_render(s.as_ref().map(|s| s.0.summary.state)));
        !ready || c.locked.get() || c.unsaved.get()
    };
    let c = ctx.clone();
    E::new("button")
        .class("btn primary")
        .attr("type", "button")
        .bind_flag("disabled", disabled)
        .on_click(move || {
            let did = c.did.to_string();
            run(c.error.clone(), async move { client::render(&did).await });
        })
        .child(icon(Icon::Film, 16))
        .text(" ")
        .child(
            E::new("span")
                .class("btn-text")
                .text_with(move || if rendered() { "Render again".to_owned() } else { "Render".to_owned() }),
        )
}

// ---------------------------------------------------------------------------------------------
// The `main.demo-work` layout
// ---------------------------------------------------------------------------------------------

fn main_view(ctx: &Ctx) -> E {
    let c = ctx.clone();
    let center = E::new("div")
        .class("demo-center")
        .region(
            {
                let c = ctx.clone();
                move || (c.snap.get(), c.editor.plan.get())
            },
            {
                let c = ctx.clone();
                move |key| head(&c, key)
            },
        )
        .region(
            {
                let c = ctx.clone();
                move || (c.snap.get(), c.error.get(), c.editor.failure.get())
            },
            {
                let c = ctx.clone();
                move |key| banners(&c, key)
            },
        )
        .child(center_view(ctx))
        .region(
            {
                let c = ctx.clone();
                move || {
                    (
                        c.storyboard.get(),
                        c.snap.get(),
                        c.editor.plan.get(),
                        c.current.get(),
                        c.recording.get(),
                    )
                }
            },
            {
                let c = ctx.clone();
                move |key| storyboard(&c, key)
            },
        );

    let pane_flag = ctx.pane.clone();
    E::new("main")
        .attr("tabindex", "-1")
        .bind_class(move || {
            if pane_flag.get() {
                "demo-work".to_owned()
            } else {
                "demo-work pane-closed".to_owned()
            }
        })
        .child(center)
        .region(
            {
                let c = c.clone();
                move || {
                    let plan = c.editor.plan.get();
                    (
                        c.pane.get(),
                        c.snap.get(),
                        first_index(&plan) < 0,
                        plan.steps.iter().map(|s| s.narration.trim().is_empty()).collect::<Vec<bool>>(),
                        c.project.with(|p| p.as_ref().and_then(|(_, pr)| pr.clone())),
                    )
                }
            },
            {
                let c = c.clone();
                move |key| side(&c, key)
            },
        )
}

fn head(ctx: &Ctx, key: &(Option<Snapshot>, Plan)) -> Vec<E> {
    let Some(snap) = &key.0 else { return Vec::new() };
    let plan = key.1.clone();
    let demo = with_plan(&snap.0, plan.clone());
    let state = demo.summary.state;
    let tone = state_tone(state).map_or("", Tone::as_str);
    let heading = E::new("div").class("demo-heading").child(
        E::new("h1")
            .text(&format!("{} ", demo.summary.title))
            .child(
                E::new("span")
                    .class(&format!("badge {tone}"))
                    .text(demo_state_label(state)),
            ),
    );
    let meta = E::new("p").class("demo-meta").text(&meta_line(&demo));
    let n = plan.steps.len();
    let mut children = vec![heading, meta];
    if n > 0 {
        let takes: Vec<FrameState> = (0..n).map(|i| frame_state(&demo, i as i32, false)).collect();
        let filmed = takes.iter().filter(|s| matches!(s, FrameState::Fresh | FrameState::Drifted)).count();
        let changed = takes.iter().filter(|s| matches!(s, FrameState::Stale)).count();
        let not_filmed = n - filmed - changed;
        let mut tally = vec![E::new("span")
            .class("tally-passed")
            .child(status_dot(true))
            .text(&format!("{filmed} filmed"))];
        if changed > 0 {
            tally.push(
                E::new("span")
                    .class("tally-changed")
                    .child(status_dot(true))
                    .text(&format!("{changed} changed")),
            );
        }
        tally.push(
            E::new("span")
                .class("tally-idle")
                .child(status_dot(false))
                .text(&format!("{not_filmed} not filmed")),
        );
        children.push(E::new("p").class("tally").attr("aria-label", "Takes").children(tally));
    }
    children.push(view_switch(ctx));
    vec![E::new("header").class("demo-head").children(children)]
}

/// SegmentedControl: the Live Page / Storyboard switch (ADR 0010: a plain radio group).
fn view_switch(ctx: &Ctx) -> E {
    let storyboard = ctx.storyboard.clone();
    let item = |label: &'static str, value: &'static str| {
        let s = storyboard.clone();
        let on = move || (value == "storyboard") == s.get();
        let c = ctx.clone();
        let picked = value == "storyboard";
        let on_flag = on.clone();
        E::new("button")
            .class("view-switch-item")
            .attr("type", "button")
            .attr("role", "radio")
            .bind_attr_with("aria-checked", move || Some(if on_flag() { "true" } else { "false" }.to_owned()))
            .bind_attr_with("data-checked", move || if on() { Some(String::new()) } else { None })
            .on_click(move || c.set_storyboard(picked))
            .text(label)
    };
    E::new("div")
        .class("view-switch")
        .attr("role", "radiogroup")
        .attr("aria-label", "Show")
        .child(E::new("span").class("view-switch-indicator").attr("aria-hidden", "true"))
        .child(item("Live Page", "live"))
        .child(item("Storyboard", "storyboard"))
}

fn banners(ctx: &Ctx, key: &(Option<Snapshot>, Option<String>, Option<Failure>)) -> Vec<E> {
    let mut out = Vec::new();
    if let Some(snap) = &key.0 {
        let demo = &snap.0;
        if let Some(fs) = failed_step(demo) {
            let where_ = failure_where(Some(fs));
            let failure: Option<RunFailure> = active_failure(demo.run.as_ref()).cloned();
            let proposal = demo.run.as_ref().and_then(|r| r.proposal.as_ref()).is_some();
            let c = ctx.clone();
            let error_el = match failure {
                Some(f) => E::new("code").class("failure-error").text(&f.error),
                None => E::new("span"),
            };
            out.push(
                E::new("div")
                    .class("banner failure")
                    .attr("role", "alert")
                    .child(E::new("strong").text(&format!("{where_} could not be filmed.")))
                    .child(error_el)
                    .child(
                        E::new("button")
                            .class("btn")
                            .attr("type", "button")
                            .text(&if proposal {
                                "Review Repair".to_owned()
                            } else {
                                format!("Show {where_}")
                            })
                            .on_click(move || {
                                c.select(fs);
                                c.pane.set(true);
                            }),
                    ),
            );
        }
        if demo.summary.state == DemoState::Error {
            if let Some(err) = &demo.error {
                out.push(
                    E::new("div")
                        .class("banner")
                        .attr("role", "alert")
                        .child(
                            E::new("div")
                                .child(E::new("strong").text("The last job failed."))
                                .child(E::new("p").text(err)),
                        ),
                );
            }
        }
    }
    if let Some(message) = &key.2 {
        let mut body = E::new("div")
            .child(E::new("strong").text("The Plan was not saved."))
            .child(E::new("p").text(&message.message));
        if !message.details.is_empty() {
            body = body.child(
                E::new("ul").children(message.details.iter().map(|d| E::new("li").text(d))),
            );
        }
        out.push(E::new("div").class("banner").attr("role", "alert").child(body));
    }
    if let Some(message) = &key.1 {
        let c = ctx.clone();
        out.push(
            E::new("div")
                .class("banner")
                .attr("role", "alert")
                .child(
                    E::new("div")
                        .child(E::new("strong").text("That did not work."))
                        .child(E::new("p").text(message)),
                )
                .child(
                    E::new("button")
                        .class("icon-btn")
                        .attr("type", "button")
                        .attr("aria-label", "Dismiss")
                        .child(icon(Icon::X, 16))
                        .on_click(move || c.error.set(None)),
                ),
        );
    }
    out
}

/// The Live Page. Built per Demo snapshot; the Plan and Step are read reactively inside it.
fn center_view(ctx: &Ctx) -> E {
    let storyboard = ctx.storyboard.clone();
    let c = ctx.clone();
    let visible = {
        let s = storyboard.clone();
        memo(move || !s.get())
    };
    E::new("div")
        .bind_class(move || {
            if storyboard.get() {
                "center-view hidden".to_owned()
            } else {
                "center-view".to_owned()
            }
        })
        .region(
            move || c.snap.with(|s| s.is_some()).then(|| c.did.clone()),
            {
                let c = ctx.clone();
                move |did: &Option<Rc<str>>| match did {
                    Some(did) => vec![live_stage(
                        did,
                        &c.editor,
                        c.step.clone(),
                        c.retarget.clone(),
                        c.locked.clone(),
                        visible.clone(),
                    )],
                    None => Vec::new(),
                }
            },
        )
}

fn storyboard(ctx: &Ctx, key: &(bool, Option<Snapshot>, Plan, i32, bool)) -> Vec<E> {
    let (on, snap, plan, current, recording) = key;
    let Some(snap) = snap else { return Vec::new() };
    if !on {
        return Vec::new();
    }
    let demo = with_plan(&snap.0, plan.clone());
    let c = ctx.clone();
    let on_select: Rc<dyn Fn(i32)> = Rc::new(move |s| select_step(&c, s));
    vec![E::new("div")
        .class("center-view storyboard")
        .child(frame_grid(&demo, *current, *recording, on_select))]
}

fn side(ctx: &Ctx, key: &(bool, Option<Snapshot>, bool, Vec<bool>, Option<String>)) -> Vec<E> {
    let (open, snap, has_setup, needs, profile) = key;
    let Some(snap) = snap else { return Vec::new() };
    if *open {
        return vec![step_pane(pane_ctx(ctx, snap, profile.clone()))];
    }
    vec![rail(ctx, *has_setup, needs)]
}

/// The Step pane's inputs. Each handler routes to the same method the rest of the screen uses.
fn pane_ctx(ctx: &Ctx, snap: &Snapshot, project_profile: Option<String>) -> PaneCtx {
    let c = ctx.clone();
    let on_select: Rc<dyn Fn(i32)> = Rc::new(move |s| select_step(&c, s));
    let c = ctx.clone();
    let on_pick: Rc<dyn Fn(i32, usize, RetargetField)> = Rc::new(move |s, a, f| c.pick(s, a, f));
    let c = ctx.clone();
    let on_decide: Rc<dyn Fn(bool)> = Rc::new(move |ok| c.decide(ok));
    let c = ctx.clone();
    let on_delete: Rc<dyn Fn()> = Rc::new(move || c.remove());
    let c = ctx.clone();
    let on_collapse: Rc<dyn Fn()> = Rc::new(move || c.pane.set(false));
    let c = ctx.clone();
    let on_error: Rc<dyn Fn(String)> = Rc::new(move |m| c.error.set(Some(m)));
    PaneCtx {
        demo: Rc::new(with_plan(&snap.0, ctx.plan())),
        editor: ctx.editor.clone(),
        current: ctx.current.clone(),
        action: ctx.action.clone(),
        failed: ctx.failed_action.clone(),
        locked: ctx.locked.clone(),
        unsaved: ctx.unsaved.clone(),
        recording: ctx.recording.clone(),
        deciding: ctx.deciding.clone(),
        project_profile,
        state: ctx.pane_state.clone(),
        on_select,
        on_pick,
        on_decide,
        on_delete,
        on_collapse,
        on_error,
    }
}

fn rail(ctx: &Ctx, has_setup: bool, needs: &[bool]) -> E {
    let open = {
        let pane = ctx.pane.clone();
        E::new("button")
            .class("icon-btn")
            .attr("type", "button")
            .attr("aria-label", "Open the Step pane")
            .child(icon(Icon::PanelRightOpen, 16))
            .on_click(move || pane.set(true))
    };
    let mut buttons = vec![open];
    if has_setup {
        let c = ctx.clone();
        let cur = ctx.current.clone();
        buttons.push(
            E::new("button")
                .attr("type", "button")
                .attr("aria-label", "Setup")
                .bind_class(move || {
                    if cur.get() == -1 {
                        "rail-step current".to_owned()
                    } else {
                        "rail-step".to_owned()
                    }
                })
                .text("S")
                .on_click(move || {
                    c.select(-1);
                    c.pane.set(true);
                }),
        );
    }
    for (i, needs_narration) in needs.iter().enumerate() {
        let c = ctx.clone();
        let cur = ctx.current.clone();
        let needs = *needs_narration;
        let idx = i as i32;
        buttons.push(
            E::new("button")
                .attr("type", "button")
                .attr("aria-label", &format!("Step {}", i + 1))
                .bind_class(move || {
                    let mut cls = "rail-step".to_owned();
                    if cur.get() == idx {
                        cls.push_str(" current");
                    }
                    if needs {
                        cls.push_str(" needs");
                    }
                    cls
                })
                .text(&format!("{}", i + 1))
                .on_click(move || {
                    c.select(idx);
                    c.pane.set(true);
                }),
        );
    }
    E::new("nav").class("step-rail").attr("aria-label", "Steps").children(buttons)
}

