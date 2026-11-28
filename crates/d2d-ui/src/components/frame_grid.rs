//! Port of `packages/studio/src/components/FrameGrid.tsx`: the storyboard, one sheet per Step with the Setup
//! first when the Plan has Setup Actions. `selected` is a Step index or -1 for Setup; `data-step` on each sheet
//! is the Step index (-1 for Setup).

use std::rc::Rc;

use d2d_api::{Action, DemoDetail};

use super::marks::{sheet_marks, shot_marks};
use crate::dom::E;
use crate::format::seconds;
use crate::support::plan::describe_action;
use crate::support::run::{frame_state, was_repaired, FrameState};

/// A Step's clip or timeline duration in seconds: the rendered timeline wins, the Narration clip is the fallback.
pub fn duration_of(demo: &DemoDetail, step: usize) -> Option<f64> {
    demo.timeline
        .as_ref()
        .and_then(|t| t.get(step))
        .map(|entry| entry.duration)
        .or_else(|| demo.media.clips.get(step).and_then(|c| c.as_ref()).map(|c| c.duration))
}

/// The storyboard of a Demo. `recording`: a record job holds the Demo, so the frames show what it does with each Step.
pub fn frame_grid(demo: &DemoDetail, selected: i32, recording: bool, on_select: Rc<dyn Fn(i32)>) -> E {
    let repair_step = demo.run.as_ref().and_then(|run| run.proposal.as_ref()).map(|p| p.step);
    let setup = demo.plan.setup.as_deref().unwrap_or_default();
    let setup_state = frame_state(demo, -1, recording);
    let has_setup = !setup.is_empty();
    let offset = u32::from(has_setup);

    let mut sheets = Vec::new();
    if has_setup {
        let state = setup_state;
        let failed = state == FrameState::Failed;
        let mut class = String::from("frame setup-frame");
        if selected == -1 {
            class.push_str(" selected");
        }
        if failed {
            class.push_str(" failed");
        }
        let count = if setup.len() == 1 { "1 Action".to_owned() } else { format!("{} Actions", setup.len()) };
        let status = if state == FrameState::Idle { String::new() } else { format!(", {}", state.label().0) };
        let label = format!("Setup{status}: {count}, not filmed");
        let head = E::new("span")
            .class("frame-head")
            .child(E::new("span").class("frame-num").text("Setup"))
            .children((state != FrameState::Idle).then(|| status_word(state)));
        let narr = if setup.len() == 1 { "1 Action, not filmed".to_owned() } else { format!("{} Actions, not filmed", setup.len()) };
        let body = E::new("span")
            .class("frame-body")
            .child(E::new("span").class("frame-narr").text(&narr))
            .children(notation(setup));
        let button = frame_button(-1, &class, selected == -1, &label, &on_select)
            .children(sheet_marks(state, repair_step == Some(-1)))
            .children(shot_marks(state, false, 0))
            .child(head)
            .child(body);
        sheets.push(E::new("li").child(button));
    }

    for (i, step) in demo.plan.steps.iter().enumerate() {
        let state = frame_state(demo, i as i32, recording);
        let shot = demo.media.shots.get(i).and_then(|s| s.as_deref());
        let duration = duration_of(demo, i);
        let mut class = String::from("frame");
        if selected == i as i32 {
            class.push_str(" selected");
        }
        if state == FrameState::NotReached {
            class.push_str(" hatched");
        }
        if state == FrameState::Failed {
            class.push_str(" failed");
        }
        let narration = if step.narration.is_empty() { "No Narration" } else { step.narration.as_str() };
        let duration_text = duration.map(|d| format!(", {}", seconds(d))).unwrap_or_default();
        let label = format!("Step {}, {}{duration_text}: {narration}", i + 1, state.label().0);
        let mut head = E::new("span")
            .class("frame-head")
            .child(E::new("span").class("frame-num").text(&format!("{:02}", i + 1)))
            .child(status_word(state));
        if let Some(d) = duration {
            head = head.child(E::new("span").class("frame-dur").text(&seconds(d)));
        }
        let picture = match shot {
            Some(url) => E::new("img").attr("src", url).attr("alt", "").attr("loading", "lazy").attr("decoding", "async"),
            None => E::new("span").class("frame-empty").text("Not filmed yet"),
        };
        let repaired = was_repaired(demo.run.as_ref(), i as i32);
        let frame_shot = E::new("span")
            .class("frame-shot")
            .child(picture)
            .children(shot_marks(state, repaired, offset + i as u32));
        let body = E::new("span")
            .class("frame-body")
            .child(frame_shot)
            .child(E::new("span").class("frame-narr").text(narration))
            .children(notation(&step.actions));
        let button = frame_button(i as i32, &class, selected == i as i32, &label, &on_select)
            .children(sheet_marks(state, repair_step == Some(i as i32)))
            .child(head)
            .child(body);
        sheets.push(E::new("li").child(button));
    }

    let class = if recording { "frames recording" } else { "frames" };
    E::new("ol").class(class).attr("aria-label", "Storyboard").children(sheets)
}

/// The status word of a frame: `frame-status <tone>`.
pub fn status_word(state: FrameState) -> E {
    let (text, tone) = state.label();
    E::new("span").class(&format!("frame-status {tone}")).text(text)
}

fn frame_button(step: i32, class: &str, selected: bool, label: &str, on_select: &Rc<dyn Fn(i32)>) -> E {
    let pick = on_select.clone();
    E::new("button")
        .attr("type", "button")
        .attr("data-step", &step.to_string())
        .class(class)
        .attr("aria-pressed", if selected { "true" } else { "false" })
        .attr("aria-label", label)
        .on_click(move || (*pick)(step))
}

/// The Actions of a Step as one line each, or nothing when there are none.
fn notation(actions: &[Action]) -> Option<E> {
    if actions.is_empty() {
        return None;
    }
    Some(
        E::new("span")
            .class("frame-actions")
            .children(actions.iter().map(|a| E::new("span").class("frame-action").text(&describe_action(a)))),
    )
}
