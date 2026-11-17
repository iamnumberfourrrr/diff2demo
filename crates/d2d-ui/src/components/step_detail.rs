//! Port of `packages/studio/src/components/StepDetail.tsx`

use std::future::Future;
use std::rc::Rc;

use d2d_api::{ClipInfo, TakeStatus, TakeView};
use d2d_types::plan::Action;
use wasm_bindgen_futures::spawn_local;

use crate::api::client::{self, Res};
use crate::api::store;
use crate::components::action_list::action_list;
use crate::components::auth_profiles::locale_date;
use crate::components::fields::bind_control;
use crate::components::guide_shot::{guide_shot, Pick};
use crate::components::step_pane::PaneCtx;
use crate::dom::{now_ms, E};
use crate::format::{ago, fixed1, seconds};
use crate::rt::{memo, Signal};
use crate::support::plan::{actions_of, move_step, remove_step, set_actions, set_narration, RetargetField};
use crate::ui::icons::{icon, Icon};

/// The call in flight, if any: drives the disabled and label states of the detail's buttons.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Voice,
    Record,
    Draft,
}

/// Per-detail call state: the last failure shown as a banner, and the call in flight.
#[derive(Clone)]
struct Calls {
    error: Signal<Option<String>>,
    busy: Signal<Option<Busy>>,
}

impl Calls {
    /// Runs `call`, showing its failure in the banner; `busy` holds `what` until it settles.
    fn run(&self, what: Busy, call: impl Future<Output = Res<()>> + 'static) {
        self.busy.set(Some(what));
        self.error.set(None);
        let (error, busy) = (self.error.clone(), self.busy.clone());
        spawn_local(async move {
            if let Err(e) = call.await {
                error.set(Some(e.message));
            }
            busy.set(None);
        });
    }
}

/// Everything one StepDetail reads: the pane's context, its Step, and derived reads of the live Plan.
#[derive(Clone)]
struct Detail {
    cx: PaneCtx,
    step: i32,
    calls: Calls,
    clip: Option<ClipInfo>,
    take: Option<TakeView>,
    narration: Rc<dyn Fn() -> String>,
    count: Rc<dyn Fn() -> usize>,
    silent: Rc<dyn Fn() -> bool>,
    film_blocked: Rc<dyn Fn() -> Option<&'static str>>,
}

/// One Step opened in the Step pane: Narration, voice, Take, Guide shot, then its Actions. Step -1 is the Setup.
pub fn step_detail(cx: &PaneCtx, step: i32) -> E {
    let plan = cx.editor.plan.clone();
    let narration: Rc<dyn Fn() -> String> = {
        let plan = plan.clone();
        Rc::new(move || plan.with(|p| narration_of(p, step)))
    };
    let count: Rc<dyn Fn() -> usize> = {
        let plan = plan.clone();
        Rc::new(move || plan.with(|p| p.steps.len()))
    };
    let silent: Rc<dyn Fn() -> bool> = {
        let narration = narration.clone();
        Rc::new(move || narration().trim().is_empty())
    };
    let film_blocked: Rc<dyn Fn() -> Option<&'static str>> = {
        let (silent, unsaved) = (silent.clone(), cx.unsaved.clone());
        Rc::new(move || {
            if unsaved.get() {
                Some("Save the Plan first.")
            } else if silent() {
                Some("Write or draft the Narration first.")
            } else {
                None
            }
        })
    };
    let idx = usize::try_from(step).ok();
    let clip = idx.and_then(|i| cx.demo.media.clips.get(i).cloned().flatten());
    let take = idx.and_then(|i| cx.demo.media.takes.get(i).cloned().flatten());
    let shot = idx.and_then(|i| cx.demo.media.shots.get(i).cloned().flatten());
    let is_step = idx.is_some();
    let d = Detail {
        cx: cx.clone(),
        step,
        calls: Calls { error: Signal::new(None), busy: Signal::new(None) },
        clip,
        take,
        narration,
        count,
        silent,
        film_blocked,
    };

    let label = if is_step { format!("Step {}", step + 1) } else { "Setup".to_string() };
    let mut root = E::new("section")
        .class("step-detail")
        .attr("aria-label", label.as_str())
        .region(
            {
                let error = d.calls.error.clone();
                move || error.get()
            },
            |msg: &Option<String>| msg.iter().map(|m| banner(m)).collect(),
        );

    if is_step {
        root = root.child(d.narration_block()).child(d.voice()).child(d.take_block());
    }
    if let Some(shot) = shot {
        let viewport = cx.demo.viewport.clone();
        let actions = memo({
            let plan = plan.clone();
            move || plan.with(|p| actions_of(p, step))
        });
        let pick: Pick = {
            let action = cx.action.clone();
            Rc::new(move |j: usize| action.set(Some(j)))
        };
        let key = {
            let (actions, action, failed) = (actions.clone(), cx.action.clone(), cx.failed.clone());
            move || (actions.get(), action.get(), failed.get())
        };
        root = root.region(key, move |k| {
            let (acts, sel, fail) = k;
            vec![guide_shot(viewport.clone(), Some(shot.as_str()), acts, *sel, *fail, Some(pick.clone()))]
        });
    }

    let actions = memo({
        let plan = plan.clone();
        move || plan.with(|p| actions_of(p, step))
    });
    let on_select: Rc<dyn Fn(usize)> = {
        let action = cx.action.clone();
        Rc::new(move |j: usize| action.set(Some(j)))
    };
    let on_change: Rc<dyn Fn(Vec<Action>)> = {
        let editor = cx.editor.clone();
        Rc::new(move |next: Vec<Action>| editor.edit(move |p| set_actions(p, step, next)))
    };
    let on_pick: Rc<dyn Fn(usize, RetargetField)> = {
        let pick = cx.on_pick.clone();
        Rc::new(move |j: usize, field: RetargetField| pick(step, j, field))
    };
    root = root.child(action_list(
        actions,
        cx.locked.clone(),
        cx.action.clone(),
        cx.failed.clone(),
        on_select,
        on_change,
        on_pick,
    ));
    if !is_step {
        root = root.child(E::new("p").class("muted").text("The Setup runs before filming and is never narrated or shown."));
    }
    root
}

fn narration_of(plan: &d2d_types::plan::Plan, step: i32) -> String {
    usize::try_from(step)
        .ok()
        .and_then(|i| plan.steps.get(i))
        .map(|s| s.narration.clone())
        .unwrap_or_default()
}

fn banner(message: &str) -> E {
    E::new("div").class("banner").attr("role", "alert").child(
        E::new("div")
            .child(E::new("strong").text("That did not work."))
            .child(E::new("p").text(message)),
    )
}

/// An icon-only tool in the Narration row.
fn icon_button(label: String, glyph: Icon, danger: bool, disabled: impl Fn() -> bool + 'static, press: impl FnMut() + 'static) -> E {
    E::new("button")
        .attr("type", "button")
        .class(if danger { "icon-btn danger" } else { "icon-btn" })
        .attr("aria-label", label.as_str())
        .bind_flag("disabled", disabled)
        .on_click(press)
        .child(icon(glyph, 16))
}

impl Detail {
    fn narration_block(&self) -> E {
        let cx = &self.cx;
        let step = self.step;
        let id = format!("narration-{step}");
        let locked = cx.locked.clone();

        let up = {
            let (locked, sel, editor) = (locked.clone(), cx.on_select.clone(), cx.editor.clone());
            icon_button(
                format!("Move Step {} up", step + 1),
                Icon::ArrowUp,
                false,
                move || locked.get() || step == 0,
                move || {
                    editor.edit(move |p| move_step(p, step, -1));
                    sel(step - 1);
                },
            )
        };
        let down = {
            let (locked, sel, editor, count) = (locked.clone(), cx.on_select.clone(), cx.editor.clone(), self.count.clone());
            icon_button(
                format!("Move Step {} down", step + 1),
                Icon::ArrowDown,
                false,
                move || locked.get() || step + 1 == count() as i32,
                move || {
                    editor.edit(move |p| move_step(p, step, 1));
                    sel(step + 1);
                },
            )
        };
        let remove = {
            let (locked, sel, editor, count) = (locked.clone(), cx.on_select.clone(), cx.editor.clone(), self.count.clone());
            icon_button(
                format!("Remove Step {}", step + 1),
                Icon::Trash2,
                true,
                move || locked.get(),
                move || {
                    let next = step.min(count() as i32 - 2);
                    editor.edit(move |p| remove_step(p, step));
                    sel(next);
                },
            )
        };

        let head = E::new("div")
            .class("narration-head")
            .child(
                E::new("label")
                    .class("field-label")
                    .attr("for", id.as_str())
                    .text("Narration ")
                    .region(
                        {
                            let silent = self.silent.clone();
                            move || silent()
                        },
                        |silent: &bool| {
                            if *silent {
                                vec![E::new("em").class("needs").text("needs a line")]
                            } else {
                                Vec::new()
                            }
                        },
                    ),
            )
            .child(E::new("div").class("step-tools").child(up).child(down).child(remove));

        let textarea = E::new("textarea")
            .class("textarea")
            .attr("id", id.as_str())
            .attr("placeholder", "What the voice says while this Step plays")
            .bind_flag("disabled", {
                let locked = locked.clone();
                move || locked.get()
            });
        let value = self.narration.clone();
        let editor = cx.editor.clone();
        let textarea = bind_control(textarea, move || value(), move |text: String| {
            editor.edit(move |p| set_narration(p, step, &text))
        });

        let planner = cx.demo.settings.planner.is_some();
        let draft = {
            let (calls, editor, did) = (self.calls.clone(), cx.editor.clone(), cx.demo.summary.id.clone());
            E::new("button")
                .attr("type", "button")
                .class("btn small")
                .attr(
                    "title",
                    if planner {
                        "The planner writes one line from this Step's Actions"
                    } else {
                        "No planner is set up: add a key or install claude"
                    },
                )
                .bind_flag("disabled", {
                    let (locked, busy) = (locked.clone(), self.calls.busy.clone());
                    move || locked.get() || busy.get().is_some() || !planner
                })
                .on_click(move || {
                    let plan = editor.plan.get_untracked();
                    let (editor, did) = (editor.clone(), did.clone());
                    calls.run(Busy::Draft, async move {
                        let drafted = client::draft_narration(&did, &plan, Some(&[step as u32][..])).await?;
                        for line in drafted.narrations {
                            editor.edit(move |p| set_narration(p, line.step as i32, &line.text));
                        }
                        Ok(())
                    });
                })
                .child(icon(Icon::Sparkles, 16))
                .text(" ")
                .text_with({
                    let busy = self.calls.busy.clone();
                    move || if busy.get() == Some(Busy::Draft) { "Drafting…".to_string() } else { "Draft Narration".to_string() }
                })
        };

        E::new("div").class("narration-block").child(head).child(textarea).child(draft)
    }

    fn voice(&self) -> E {
        let cx = &self.cx;
        let step = self.step;
        let clip = self.clip.clone();
        let silent = self.silent.clone();
        let (locked, unsaved, busy) = (cx.locked.clone(), cx.unsaved.clone(), self.calls.busy.clone());
        let synth = E::new("button")
            .attr("type", "button")
            .class("btn small")
            .bind_flag("disabled", move || locked.get() || unsaved.get() || busy.get().is_some() || silent())
            .on_click({
                let (calls, did) = (self.calls.clone(), cx.demo.summary.id.clone());
                move || {
                    let did = did.clone();
                    calls.run(Busy::Voice, async move {
                        client::synthesize_voice(&did, step as u32).await?;
                        store::refresh_demo(&did).await
                    });
                }
            })
            .child(icon(Icon::Mic, 16))
            .text(if clip.is_some() { "Synthesize again" } else { "Synthesize" });

        let body = match clip {
            Some(clip) => {
                let narration = self.narration.clone();
                let saved = clip.narration.clone();
                let duration = clip.duration;
                vec![
                    E::new("audio").attr("controls", "").attr("src", clip.url.as_str()).attr("preload", "none"),
                    E::new("p").class("muted").text_with(move || {
                        let stale = if narration() != saved { " · stale: the Narration changed since this clip" } else { "" };
                        format!("{} s{stale}", fixed1(duration))
                    }),
                ]
            }
            None => vec![E::new("p").class("muted").text("No audio yet for this Narration.")],
        };
        E::new("div")
            .class("voice")
            .child(E::new("div").class("voice-head").child(E::new("h4").text("Narration audio")).child(synth))
            .children(body)
    }

    fn take_block(&self) -> E {
        let step = self.step;
        let take = self.take.clone();
        let fallback_count = self.count.clone();
        let tools = E::new("div")
            .class("take-tools")
            .child(self.film(
                step,
                Icon::Clapperboard,
                if take.is_some() { "Film again" } else { "Film this Step" },
                {
                    let fb = self.film_blocked.clone();
                    Rc::new(move || fb().map(String::from))
                },
            ))
            .region(
                move || fallback_count(),
                {
                    let detail = self.clone();
                    move |n: &usize| {
                        let n = *n as i32;
                        if step + 1 < n {
                            let fb = detail.film_blocked.clone();
                            let title = format!("Films Steps {} to {} in one go", step + 1, n);
                            vec![detail.film(
                                n - 1,
                                Icon::ListEnd,
                                " From here to the end",
                                Rc::new(move || Some(fb().map(String::from).unwrap_or_else(|| title.clone()))),
                            )]
                        } else {
                            Vec::new()
                        }
                    }
                },
            );

        let body = match take {
            Some(take) => {
                let mut text = format!(
                    "{} · filmed {}",
                    seconds(take.length),
                    ago(js_sys::Date::parse(&take.recorded_at), now_ms(), || locale_date(&take.recorded_at)),
                );
                if take.status == TakeStatus::Stale {
                    let reason = take.reason.as_deref().unwrap_or("the Step changed since");
                    text.push_str(&format!(" · {reason}: film it again before Render"));
                }
                if take.status == TakeStatus::Fresh && take.drifted == Some(true) {
                    text.push_str(" · an earlier Step or the Setup changed since; check that it still follows on");
                }
                vec![
                    E::new("video")
                        .attr("controls", "")
                        .attr("src", take.url.as_str())
                        .attr("preload", "metadata")
                        .class("take-video"),
                    E::new("p").class("muted").text(&text),
                ]
            }
            None => vec![E::new("p").class("muted").text(
                "Not filmed yet. Steps before it are replayed unfilmed to reach where it starts; a failing Step is never filmed.",
            )],
        };
        E::new("div")
            .class("take")
            .child(E::new("div").class("voice-head").child(E::new("h4").text("Take")).child(tools))
            .children(body)
    }

    /// One filming tool: records Steps `step..=to` as one job.
    fn film(&self, to: i32, glyph: Icon, label: &str, title: Rc<dyn Fn() -> Option<String>>) -> E {
        let (calls, did, from) = (self.calls.clone(), self.cx.demo.summary.id.clone(), self.step);
        let (locked, busy, blocked) = (self.cx.locked.clone(), self.calls.busy.clone(), self.film_blocked.clone());
        E::new("button")
            .attr("type", "button")
            .class("btn small")
            .bind_flag("disabled", move || locked.get() || busy.get().is_some() || blocked().is_some())
            .bind_attr_with("title", move || title())
            .on_click(move || {
                let steps: Vec<u32> = (from..=to).map(|s| s as u32).collect();
                let did = did.clone();
                calls.run(Busy::Record, async move {
                    let job = client::record(&did, Some(steps.as_slice())).await?;
                    store::put_job(job);
                    Ok(())
                });
            })
            .child(icon(glyph, 16))
            .text(label)
    }
}
