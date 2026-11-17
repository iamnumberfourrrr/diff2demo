
use std::pin::Pin;
use std::rc::Rc;

use d2d_api::body::Point;
use d2d_api::live::{LiveChoose, LiveInput, LiveResult, LiveState, LiveTarget, PickVerb};
use d2d_api::{Action, LivePageView, Plan};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::{spawn_local, JsFuture};

use crate::api::client::{self, Failure};
use crate::api::plan_editor::PlanEditor;
use crate::api::store;
use crate::components::live::input::{live_inputs, LiveInputs};
use crate::components::live::off_plan_banner::OffPlanBanner;
use crate::components::live::pick_menus::{
    anchored, choose_menu, pick_menu, retarget_panel, type_into_form,
};
use crate::components::live::surface::{box_style, live_surface, Handlers};
use crate::components::live::toolbar::Toolbar;
use crate::dom::{self, E};
use crate::rt::{effect, memo, on_cleanup, Signal};
use crate::support::live_sync::{
    end_of, goto_path_for, off_plan, prefix_key, start_of, LiveSync, OffPlan, PlanPoint,
};
use crate::support::plan::{add_step, append_actions, describe_action, retarget_action, RetargetField};
use crate::ui::icons::{icon, Icon};

/// Retarget request from the Plan editor: step, action and the field to replace (`"to"` or the selector).
pub type Retarget = (i32, u32, String);

const NOTE_MS: i32 = 4000;
const LOCKED: &str = "A job holds this Demo, or a Repair waits for your decision";

type Job = Pin<Box<dyn Future<Output = Result<(), Failure>>>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Menu,
    Type,
    Drop,
    Retarget,
}

#[derive(Clone, PartialEq)]
struct Picked {
    target: LiveTarget,
    phase: Phase,
}

#[derive(Clone)]
struct Pending {
    reason: OffPlan,
    point: PlanPoint,
    doing: &'static str,
    run: Rc<dyn Fn(bool) -> Job>,
    repick: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Settle {
    Goto,
    Replay,
    Anyway,
}

#[derive(Clone)]
struct Stage {
    did: Rc<str>,
    edit: PlanEditor,
    step: Signal<i32>,
    retarget: Signal<Option<Retarget>>,
    live: Signal<Option<LivePageView>>,
    streaming: Signal<bool>,
    picking_live: Signal<bool>,
    epoch: Signal<u32>,
    sync: Signal<Option<LiveSync>>,
    error: Signal<Option<String>>,
    note: Signal<Option<String>>,
    picking: Signal<bool>,
    hover: Signal<Option<LiveTarget>>,
    picked: Signal<Option<Picked>>,
    choose: Signal<Option<LiveChoose>>,
    pending: Signal<Option<Pending>>,
    busy: Signal<bool>,
}

impl Stage {
    fn plan(&self) -> Plan {
        self.edit.plan.get_untracked()
    }

    fn live_now(&self) -> Option<LivePageView> {
        self.live.get_untracked()
    }

    fn viewport(&self) -> (f64, f64) {
        self.live.with(|l| {
            l.as_ref().map_or((1.0, 1.0), |v| {
                (f64::from(v.viewport.width), f64::from(v.viewport.height))
            })
        })
    }

    fn fail(&self, f: Failure) {
        if f.status == Some(409) && f.message.contains("busy") {
            return;
        }
        self.error.set(Some(f.message));
    }

    fn goto_path(&self) -> Option<String> {
        let live = self.live_now()?;
        let sync = self.sync.get_untracked();
        let plan_url = sync.as_ref().map_or(live.url.as_str(), |s| s.url.as_str());
        Some(goto_path_for(&live.url, plan_url))
    }

    fn goto_action(&self) -> Action {
        Action::Goto {
            path: self.goto_path().unwrap_or_default(),
        }
    }

    fn open(&self) {
        let s = self.clone();
        spawn_local(async move {
            match client::open_live(&s.did).await {
                Ok(view) => store::put_live(view),
                Err(f) => s.error.set(Some(f.message)),
            }
        });
    }

    fn append(&self, actions: Vec<Action>, url: &str) {
        if actions.is_empty() {
            return;
        }
        let at = self.step.get_untracked();
        let was_empty = self.edit.plan.with_untracked(|p| p.steps.is_empty());
        self.edit.edit(|p| append_actions(p, at, &actions));
        let next = self.plan();
        if at >= 0 && was_empty {
            self.step.set(0);
        }
        self.sync.set(Some(LiveSync {
            key: prefix_key(&next, end_of(&next, at)),
            url: url.to_owned(),
        }));
        let target = if at < 0 {
            "the Setup".to_owned()
        } else {
            format!("Step {}", at.min(next.steps.len() as i32 - 1) + 1)
        };
        let names: Vec<String> = actions.iter().map(describe_action).collect();
        self.note
            .set(Some(format!("Added to {target}: {}", names.join(", then "))));
    }

    fn apply_result(&self, r: LiveResult) {
        if let Some(c) = r.choose {
            self.choose.set(Some(c));
        }
        self.append(r.taught, &r.url);
    }

    fn attempt(&self, job: Job) {
        self.busy.set(true);
        self.error.set(None);
        let s = self.clone();
        spawn_local(async move {
            if let Err(f) = job.await {
                s.fail(f);
            }
            s.busy.set(false);
        });
    }

    fn guarded(&self, doing: &'static str, run: Rc<dyn Fn(bool) -> Job>, repick: bool) {
        let Some(live) = self.live_now() else {
            return;
        };
        let plan = self.plan();
        let point = end_of(&plan, self.step.get_untracked());
        let sync = self.sync.get_untracked();
        match off_plan(sync.as_ref(), &plan, point, &live.url) {
            Some(reason) => self.pending.set(Some(Pending {
                reason,
                point,
                doing,
                run,
                repick,
            })),
            None => self.attempt(run(false)),
        }
    }

    fn replay_job(&self, point: PlanPoint) -> Job {
        let s = self.clone();
        Box::pin(async move {
            let draft = s.plan();
            let view = client::live_replay(&s.did, &draft, point.step, point.action as u32).await?;
            let url = view.url.clone();
            store::put_live(view);
            s.sync.set(Some(LiveSync {
                key: prefix_key(&draft, point),
                url,
            }));
            Ok(())
        })
    }

    fn commit(&self, verb: PickVerb, value: Option<String>, to: Option<Point>) {
        self.picked.set(None);
        self.hover.set(None);
        let s = self.clone();
        let run: Rc<dyn Fn(bool) -> Job> = Rc::new(move |goto_first: bool| {
            let s = s.clone();
            let value = value.clone();
            Box::pin(async move {
                let goto = goto_first.then(|| s.goto_action());
                let r = client::live_act(&s.did, verb, value.as_deref(), to).await?;
                let actions = match goto {
                    Some(g) => vec![g, r.action],
                    None => vec![r.action],
                };
                s.append(actions, &r.url);
                Ok(())
            })
        });
        self.guarded("Add this Action", run, true);
    }

    fn on_verb(&self, verb: PickVerb, value: Option<String>) {
        let Some(p) = self.picked.get_untracked() else {
            return;
        };
        match verb {
            PickVerb::Fill => self.picked.set(Some(Picked {
                phase: Phase::Type,
                ..p
            })),
            PickVerb::Drag => self.picked.set(Some(Picked {
                phase: Phase::Drop,
                ..p
            })),
            _ => self.commit(verb, value, None),
        }
    }

    fn close_menu(&self) {
        if self
            .picked
            .get_untracked()
            .is_some_and(|p| p.phase == Phase::Menu)
        {
            self.picked.set(None);
        }
    }

    fn hover_at(&self, x: f64, y: f64) {
        let s = self.clone();
        spawn_local(async move {
            match client::live_hover(&s.did, x, y).await {
                Ok(target) => s.hover.set(target),
                Err(_) => s.hover.set(None),
            }
        });
    }

    fn pick_at(&self, x: f64, y: f64) {
        if self
            .picked
            .get_untracked()
            .is_some_and(|p| p.phase == Phase::Drop)
        {
            return self.commit(PickVerb::Drag, None, Some(Point { x, y }));
        }
        let s = self.clone();
        spawn_local(async move {
            match client::live_pick(&s.did, x, y).await {
                Ok(target) => {
                    s.hover.set(None);
                    let phase = if s.retarget.get_untracked().is_some() {
                        Phase::Retarget
                    } else {
                        Phase::Menu
                    };
                    s.picked.set(Some(Picked { target, phase }));
                }
                Err(f) => s.fail(f),
            }
        });
    }

    fn stop_picking(&self) {
        self.picking.set(false);
        self.picked.set(None);
        self.hover.set(None);
        if self.retarget.get_untracked().is_some() {
            self.retarget.set(None);
        }
    }

    fn apply_retarget(&self, selector: &str, target: &LiveTarget) {
        if let Some((step, action, field)) = self.retarget.get_untracked() {
            let field = if field == "to" {
                RetargetField::To
            } else {
                RetargetField::Selector
            };
            let fingerprint = target.fingerprint.clone();
            let selector = selector.to_owned();
            self.edit.edit(|p| {
                retarget_action(
                    p,
                    step,
                    action as usize,
                    field,
                    &selector,
                    fingerprint.clone(),
                )
            });
            self.note.set(Some(format!(
                "Step {} now uses {}",
                step + 1,
                target.label
            )));
        }
        self.stop_picking();
    }

    fn choose_value(&self, value: String) {
        self.choose.set(None);
        let s = self.clone();
        self.attempt(Box::pin(async move {
            let r = client::live_choose(&s.did, &value).await?;
            s.apply_result(r);
            Ok(())
        }));
    }

    fn navigate(&self, to: &str) {
        let s = self.clone();
        let to = to.to_owned();
        self.attempt(Box::pin(async move {
            let r = client::live_navigate(&s.did, &to).await?;
            s.apply_result(r);
            Ok(())
        }));
    }

    fn set_teach(&self, on: bool) {
        let s = self.clone();
        if !on {
            self.attempt(Box::pin(async move {
                let r = client::live_teach(&s.did, false).await?;
                s.apply_result(r);
                Ok(())
            }));
            return;
        }
        let run: Rc<dyn Fn(bool) -> Job> = Rc::new(move |goto_first: bool| {
            let s = s.clone();
            Box::pin(async move {
                if goto_first {
                    if let Some(live) = s.live_now() {
                        s.append(vec![s.goto_action()], &live.url);
                    }
                }
                let r = client::live_teach(&s.did, true).await?;
                s.apply_result(r);
                Ok(())
            })
        });
        self.guarded("Teach", run, false);
    }

    fn settle(&self, how: Settle) {
        let Some(p) = self.pending.get_untracked() else {
            return;
        };
        self.pending.set(None);
        let s = self.clone();
        self.attempt(Box::pin(async move {
            if how == Settle::Replay {
                s.replay_job(p.point).await?;
                if !p.repick {
                    (p.run)(false).await?;
                }
                return Ok(());
            }
            (p.run)(how == Settle::Goto).await
        }));
    }

    fn replay_here(&self) {
        let len = self.edit.plan.with_untracked(|p| p.steps.len()) as i32;
        let step = self.step.get_untracked();
        let point = PlanPoint {
            step: if step < 0 {
                -1
            } else {
                step.min((len - 1).max(0))
            },
            action: 0,
        };
        self.attempt(self.replay_job(point));
    }

    fn next_step(&self) {
        let index = self.plan().steps.len() as i32;
        self.edit.edit(add_step);
        self.step.set(index);
    }

    fn copy(&self) {
        let s = self.clone();
        spawn_local(async move {
            let text = match client::live_copy(&s.did).await {
                Ok(c) => c.text,
                Err(f) => {
                    s.error.set(Some(f.message));
                    return;
                }
            };
            if text.is_empty() {
                return;
            }
            if let Err(e) = copy_text(&text).await {
                s.error.set(Some(js_message(e)));
            }
        });
    }

    fn surface(&self, inputs: &LiveInputs) -> E {
        let input = {
            let inputs = inputs.clone();
            Rc::new(move |e: LiveInput| inputs.push(e))
        };
        let hover_at = {
            let s = self.clone();
            Rc::new(move |x: f64, y: f64| s.hover_at(x, y))
        };
        let pick_at = {
            let s = self.clone();
            Rc::new(move |x: f64, y: f64| s.pick_at(x, y))
        };
        let escape = {
            let s = self.clone();
            Rc::new(move || s.stop_picking())
        };
        let copy = {
            let s = self.clone();
            Rc::new(move || s.copy())
        };
        let handlers = Handlers {
            input,
            hover_at,
            pick_at,
            escape,
            copy,
        };
        let s = self.clone();
        let overlay = E::new("div")
            .attr("style", "display:contents")
            .region(move || overlay_key(&s), {
                let s = self.clone();
                move |o: &Overlay| build_overlay(&s, o)
            });
        live_surface(
            self.live.clone(),
            self.streaming.clone(),
            self.epoch.clone(),
            self.picking_live.clone(),
            handlers,
            vec![overlay],
        )
    }
}

async fn copy_text(text: &str) -> Result<(), JsValue> {
    let Some(win) = dom::window() else {
        return Ok(());
    };
    JsFuture::from(win.navigator().clipboard().write_text(text))
        .await
        .map(|_| ())
}

fn js_message(e: JsValue) -> String {
    js_sys::Reflect::get(&e, &JsValue::from_str("message"))
        .ok()
        .and_then(|m| m.as_string())
        .unwrap_or_else(|| "The clipboard refused the text.".to_owned())
}

/// Runs `f` once after `ms`; the returned guard cancels it.
fn after(ms: i32, f: impl FnOnce() + 'static) -> Box<dyn FnOnce()> {
    let Some(win) = dom::window() else {
        return Box::new(|| {});
    };
    let cb = Closure::once_into_js(f);
    let id = win
        .set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms)
        .unwrap_or(0);
    Box::new(move || win.clear_timeout_with_handle(id))
}

fn tab_visible() -> bool {
    dom::document().is_some_and(|d| !d.hidden())
}

/// What the body shows, keyed so the surface survives Live, Frozen and Replaying.
#[derive(PartialEq)]
enum Body {
    Opening,
    Failed(Option<String>),
    Surface,
    Hidden,
}

#[derive(PartialEq, Clone, Copy)]
enum Veil {
    Clear,
    Frozen,
    Replaying,
}

#[derive(PartialEq)]
struct Notes {
    error: Option<String>,
    retarget: Option<Retarget>,
    retarget_reason: Option<OffPlan>,
    pending: Option<(OffPlan, &'static str)>,
    teaching_off: Option<OffPlan>,
    drop_label: Option<String>,
    note: Option<String>,
    goto: Option<String>,
}

#[derive(PartialEq)]
struct Overlay {
    hover: Option<LiveTarget>,
    picked: Option<Picked>,
    choose: Option<LiveChoose>,
    vp: (f64, f64),
}

fn body_key(s: &Stage) -> Body {
    s.live.with(|l| match l {
        None => Body::Opening,
        Some(v) => match v.state {
            LiveState::Opening => Body::Opening,
            LiveState::Error => Body::Failed(v.error.clone()),
            LiveState::Closed => Body::Hidden,
            LiveState::Live | LiveState::Frozen | LiveState::Replaying => Body::Surface,
        },
    })
}

fn veil_key(s: &Stage) -> Veil {
    s.live.with(|l| match l.as_ref().map(|v| v.state) {
        Some(LiveState::Frozen) => Veil::Frozen,
        Some(LiveState::Replaying) => Veil::Replaying,
        _ => Veil::Clear,
    })
}

fn notes_key(s: &Stage) -> Notes {
    let live = s.live.get();
    let sync = s.sync.get();
    let pending = s.pending.get();
    let retarget = s.retarget.get();
    let step = s.step.get();
    let goto = s.goto_path();
    let picked = s.picked.get();
    let (retarget_reason, teaching_off) = s.edit.plan.with(|plan| {
        let retarget_reason = retarget
            .as_ref()
            .and_then(|(st, a, _)| {
                let live = live.as_ref()?;
                off_plan(
                    sync.as_ref(),
                    plan,
                    PlanPoint {
                        step: *st,
                        action: *a as usize,
                    },
                    &live.url,
                )
            })
            .filter(|_| pending.is_none());
        let teaching_off = match &live {
            Some(l) if l.teach && pending.is_none() => off_plan(
                sync.as_ref(),
                plan,
                end_of(plan, step),
                &l.url,
            ),
            _ => None,
        };
        (retarget_reason, teaching_off)
    });
    Notes {
        error: s.error.get(),
        retarget,
        retarget_reason,
        pending: pending.as_ref().map(|p| (p.reason, p.doing)),
        teaching_off,
        drop_label: picked
            .filter(|p| p.phase == Phase::Drop)
            .map(|p| p.target.label),
        note: s.note.get(),
        goto,
    }
}

fn overlay_key(s: &Stage) -> Overlay {
    let picked = s.picked.get();
    let hover = if s.picking.get() && picked.is_none() {
        s.hover.get()
    } else {
        None
    };
    Overlay {
        hover,
        picked,
        choose: s.choose.get(),
        vp: s.viewport(),
    }
}

fn error_banner(s: &Stage, msg: &str) -> E {
    let s = s.clone();
    E::new("div")
        .class("banner")
        .attr("role", "alert")
        .child(
            E::new("div")
                .child(E::new("strong").text("The Live Page could not do that."))
                .child(E::new("p").text(msg)),
        )
        .child(
            E::new("button")
                .attr("type", "button")
                .class("icon-btn")
                .attr("aria-label", "Dismiss")
                .on_click(move || s.error.set(None))
                .child(icon(Icon::X, 16)),
        )
}

fn build_notes(s: &Stage, k: &Notes) -> Vec<E> {
    let mut out = Vec::new();
    if let Some(msg) = &k.error {
        out.push(error_banner(s, msg));
    }
    if let Some((step, action, field)) = &k.retarget {
        let what = if field == "to" { "drop target" } else { "element" };
        let at = if *step < 0 {
            "Setup".to_owned()
        } else {
            format!("Step {}", step + 1)
        };
        let s2 = s.clone();
        out.push(
            E::new("div")
                .class("banner run")
                .child(E::new("strong").text(&format!(
                    "Pick the {what} for {at}, Action {}.",
                    action + 1
                )))
                .child(
                    E::new("button")
                        .attr("type", "button")
                        .class("btn small")
                        .text("Cancel")
                        .on_click(move || s2.stop_picking()),
                ),
        );
    }
    if let Some((step, action, _)) = k.retarget.clone() {
        if let Some(reason) = k.retarget_reason {
            let s2 = s.clone();
            let point = PlanPoint {
                step,
                action: action as usize,
            };
            out.push(
                OffPlanBanner {
                    reason,
                    goto_path: None,
                    doing: "Pick".to_owned(),
                    busy: s.busy.clone(),
                    on_goto: None,
                    on_replay: Rc::new(move || s2.attempt(s2.replay_job(point))),
                    on_anyway: None,
                    on_cancel: None,
                }
                .build(),
            );
        }
    }
    if let Some((reason, doing)) = k.pending {
        let (s_goto, s_replay, s_anyway, s_cancel) =
            (s.clone(), s.clone(), s.clone(), s.clone());
        out.push(
            OffPlanBanner {
                reason,
                goto_path: if reason == OffPlan::Elsewhere {
                    None
                } else {
                    k.goto.clone()
                },
                doing: doing.to_owned(),
                busy: s.busy.clone(),
                on_goto: Some(Rc::new(move || s_goto.settle(Settle::Goto))),
                on_replay: Rc::new(move || s_replay.settle(Settle::Replay)),
                on_anyway: Some(Rc::new(move || s_anyway.settle(Settle::Anyway))),
                on_cancel: Some(Rc::new(move || s_cancel.pending.set(None))),
            }
            .build(),
        );
    }
    if let Some(reason) = k.teaching_off {
        let (s_goto, s_replay) = (s.clone(), s.clone());
        out.push(
            OffPlanBanner {
                reason,
                goto_path: k.goto.clone(),
                doing: "Teach".to_owned(),
                busy: s.busy.clone(),
                on_goto: Some(Rc::new(move || {
                    if let Some(live) = s_goto.live_now() {
                        s_goto.append(vec![s_goto.goto_action()], &live.url);
                    }
                })),
                on_replay: Rc::new(move || {
                    let at = end_of(&s_replay.plan(), s_replay.step.get_untracked());
                    s_replay.attempt(s_replay.replay_job(at));
                }),
                on_anyway: None,
                on_cancel: None,
            }
            .build(),
        );
    }
    if let Some(label) = &k.drop_label {
        out.push(
            E::new("div")
                .class("banner run")
                .child(E::new("strong").text(&format!("Click where to drop {label}."))),
        );
    }
    if let Some(note) = &k.note {
        out.push(E::new("p").class("live-note").text(note));
    }
    out
}

fn build_overlay(s: &Stage, o: &Overlay) -> Vec<E> {
    let mut out = Vec::new();
    if let Some(h) = &o.hover {
        out.push(
            E::new("span")
                .class("live-box hover")
                .attr("style", &box_style(h.rect, o.vp))
                .child(E::new("span").class("live-box-label").text(&h.label)),
        );
    }
    if let Some(p) = &o.picked {
        let rect = p.target.rect;
        out.push(
            E::new("span")
                .class("live-box picked")
                .attr("style", &box_style(rect, o.vp)),
        );
        match p.phase {
            Phase::Menu => {
                let (s_verb, s_close) = (s.clone(), s.clone());
                out.push(pick_menu(
                    &p.target,
                    o.vp,
                    move |verb: PickVerb, value: Option<String>| s_verb.on_verb(verb, value),
                    move || s_close.close_menu(),
                ));
            }
            Phase::Type => {
                let (s_submit, s_cancel) = (s.clone(), s.clone());
                out.push(anchored(
                    rect,
                    o.vp,
                    type_into_form(
                        &p.target,
                        move |value: String| s_submit.commit(PickVerb::Fill, Some(value), None),
                        move || s_cancel.picked.set(None),
                    ),
                ));
            }
            Phase::Retarget => {
                let (s_apply, s_cancel) = (s.clone(), s.clone());
                let target = p.target.clone();
                out.push(anchored(
                    rect,
                    o.vp,
                    retarget_panel(
                        &p.target,
                        move |selector: String| s_apply.apply_retarget(&selector, &target),
                        move || s_cancel.picked.set(None),
                    ),
                ));
            }
            Phase::Drop => {}
        }
    }
    if let Some(c) = &o.choose {
        let (s_choose, s_close) = (s.clone(), s.clone());
        out.push(
            E::new("span")
                .class("live-box choose")
                .attr("style", &box_style(c.rect, o.vp)),
        );
        out.push(choose_menu(
            c.rect,
            o.vp,
            &c.options,
            move |value: String| s_choose.choose_value(value),
            move || s_close.choose.set(None),
        ));
    }
    out
}

/// The Live Page of one Demo. Port of `LiveStage`.
pub fn live_stage(
    did: &str,
    edit: &PlanEditor,
    step: Signal<i32>,
    retarget: Signal<Option<Retarget>>,
    locked: Signal<bool>,
    visible: Signal<bool>,
) -> E {
    let did: Rc<str> = Rc::from(did);
    let live: Signal<Option<LivePageView>> = {
        let did = did.clone();
        memo(move || store::with_state(|s| s.lives.get(&*did).cloned()))
    };
    let tab = Signal::new(tab_visible());
    if let Some(doc) = dom::document() {
        let tab = tab.clone();
        dom::listen(&doc, "visibilitychange", move |_| tab.set(tab_visible()));
    }
    let streaming = {
        let (visible, tab) = (visible.clone(), tab.clone());
        memo(move || visible.get() && tab.get())
    };
    let picking = Signal::new(false);
    let busy = Signal::new(false);
    let picking_live = {
        let (picking, busy) = (picking.clone(), busy.clone());
        memo(move || picking.get() && !busy.get())
    };
    let stage = Stage {
        did: did.clone(),
        edit: edit.clone(),
        step: step.clone(),
        retarget: retarget.clone(),
        live: live.clone(),
        streaming,
        picking_live,
        epoch: Signal::new(0),
        sync: Signal::new(None),
        error: Signal::new(None),
        note: Signal::new(None),
        picking: picking.clone(),
        hover: Signal::new(None),
        picked: Signal::new(None),
        choose: Signal::new(None),
        pending: Signal::new(None),
        busy: busy.clone(),
    };
    let inputs = live_inputs(
        &did,
        {
            let s = stage.clone();
            move |r: LiveResult| s.apply_result(r)
        },
        {
            let s = stage.clone();
            move |f: Failure| s.fail(f)
        },
    );

    // Open the Live Page once a viewer is visible and none exists (or it was closed).
    {
        let s = stage.clone();
        let live = live.clone();
        effect(move || {
            let needs_open = live.with(|l| l.as_ref().map_or(true, |v| v.state == LiveState::Closed));
            if visible.get() && needs_open {
                s.open();
            }
        });
    }

    // Bump the stream epoch when a Live Page becomes live, and sync the Plan on first open.
    {
        let s = stage.clone();
        let live = live.clone();
        let mut before = live.with_untracked(|l| l.as_ref().map(|v| v.state));
        effect(move || {
            let snapshot = live.with(|l| l.as_ref().map(|v| (v.state, v.url.clone())));
            let prev = std::mem::replace(&mut before, snapshot.as_ref().map(|(st, _)| *st));
            if let Some((LiveState::Live, url)) = snapshot {
                let was_live = matches!(
                    prev,
                    Some(LiveState::Live | LiveState::Frozen | LiveState::Replaying)
                );
                if !was_live {
                    s.epoch.update(|e| *e += 1);
                    if prev == Some(LiveState::Opening) {
                        let plan = s.plan();
                        s.sync.set(Some(LiveSync {
                            key: prefix_key(&plan, start_of(&plan)),
                            url,
                        }));
                    }
                }
            }
        });
    }

    // Hide the note after a while; a new note restarts the timer.
    {
        let note = stage.note.clone();
        effect(move || {
            if note.with(|v| v.is_some()) {
                let clear = note.clone();
                on_cleanup(after(NOTE_MS, move || clear.set(None)));
            }
        });
    }

    // Asking for a retarget means picking an element right away.
    {
        let s = stage.clone();
        effect(move || {
            if s.retarget.with(|r| r.is_some()) {
                s.picking.set(true);
                s.picked.set(None);
            }
        });
    }

    let step_label = {
        let (step, edit) = (step.clone(), edit.clone());
        memo(move || {
            let s = step.get();
            let len = edit.plan.with(|p| p.steps.len()) as i32;
            if s < 0 {
                "Setup".to_owned()
            } else {
                format!("Step {}", s.min((len - 1).max(0)) + 1)
            }
        })
    };
    let teaching = {
        let live = live.clone();
        memo(move || live.with(|l| l.as_ref().is_some_and(|v| v.teach)))
    };
    let blocked = {
        let locked = locked.clone();
        memo(move || locked.get().then(|| LOCKED.to_owned()))
    };
    let toolbar = Toolbar {
        live: live.clone(),
        step_label,
        picking: picking.clone(),
        teaching,
        blocked,
        on_navigate: {
            let s = stage.clone();
            Rc::new(move |to: &str| s.navigate(to))
        },
        on_pick: {
            let s = stage.clone();
            Rc::new(move |on: bool| {
                if on {
                    s.picking.set(true);
                } else {
                    s.stop_picking();
                }
            })
        },
        on_teach: {
            let s = stage.clone();
            Rc::new(move |on: bool| s.set_teach(on))
        },
        on_next_step: {
            let s = stage.clone();
            Rc::new(move || s.next_step())
        },
        on_replay: {
            let s = stage.clone();
            Rc::new(move || s.replay_here())
        },
    };

    let toolbar_host = {
        let tb = toolbar.clone();
        E::new("div")
            .attr("style", "display:contents")
            .region(move || live.with(|l| l.is_some()), move |present: &bool| {
                if *present {
                    vec![tb.clone().build()]
                } else {
                    Vec::new()
                }
            })
    };

    let notes = {
        let s = stage.clone();
        let key_stage = stage.clone();
        E::new("div")
            .class("live-notes")
            .attr("aria-live", "polite")
            .region(move || notes_key(&key_stage), move |k: &Notes| build_notes(&s, k))
    };

    let body = {
        let content = {
            let s = stage.clone();
            let key_stage = stage.clone();
            let inputs = inputs.clone();
            E::new("div")
                .attr("style", "display:contents")
                .region(move || body_key(&key_stage), move |b: &Body| match b {
                    Body::Opening => vec![E::new("div")
                        .class("live-status")
                        .text("Opening the Target App…")],
                    Body::Failed(message) => {
                        let open = s.clone();
                        vec![E::new("div")
                            .class("live-status error")
                            .child(E::new("strong").text("The Live Page did not open."))
                            .child(E::new("p").text(message.as_deref().unwrap_or("")))
                            .child(
                                E::new("button")
                                    .attr("type", "button")
                                    .class("btn")
                                    .text("Try again")
                                    .on_click(move || open.open()),
                            )]
                    }
                    Body::Surface => vec![s.surface(&inputs)],
                    Body::Hidden => Vec::new(),
                })
        };
        let veil = {
            let s = stage.clone();
            E::new("div")
                .attr("style", "display:contents")
                .region(move || veil_key(&s), move |v: &Veil| match v {
                    Veil::Clear => Vec::new(),
                    Veil::Frozen => vec![E::new("div")
                        .class("live-veil")
                        .child(icon(Icon::Clapperboard, 20))
                        .child(E::new("p").text(
                            "Filming… the Live Page resumes when the Take is done.",
                        ))],
                    Veil::Replaying => vec![E::new("div")
                        .class("live-veil")
                        .child(E::new("p").text("Replaying the Plan…"))],
                })
        };
        E::new("div").class("live-stage-body").child(content).child(veil)
    };

    E::new("section")
        .class("live-stage")
        .attr("aria-label", "Live Page")
        .child(toolbar_host)
        .child(notes)
        .child(body)
}
