//! Port of `packages/studio/src/components/live/OffPlanBanner.tsx`: shown before writing at a point the Live Page may
//! not match. It offers to add a "Go to" first, replay to the point, go ahead anyway, or cancel.

use std::rc::Rc;

use crate::dom::E;
use crate::rt::Signal;
use crate::support::live_sync::OffPlan;
use crate::ui::icons::{icon, Icon};

/// The banner's props, as the TS component takes them. An absent `on_goto` or `goto_path` hides the Go-to button; an
/// absent `on_anyway` or `on_cancel` hides that button.
pub struct OffPlanBanner {
    pub reason: OffPlan,
    /// The Live Page's address as a "Go to" would write it; absent when adding one would not help.
    pub goto_path: Option<String>,
    /// What waits for the answer, e.g. "Add this Action" or "Teach".
    pub doing: String,
    pub busy: Signal<bool>,
    pub on_goto: Option<Rc<dyn Fn()>>,
    pub on_replay: Rc<dyn Fn()>,
    pub on_anyway: Option<Rc<dyn Fn()>>,
    pub on_cancel: Option<Rc<dyn Fn()>>,
}

fn why(reason: &OffPlan) -> &'static str {
    match reason {
        OffPlan::Unknown => "The Studio does not know whether the Live Page is where the Plan would be here.",
        OffPlan::Elsewhere => {
            "The Live Page was last in step with the Plan at another point, so filming may not find this page."
        }
        OffPlan::Url => "You browsed away from where the Plan leaves the page, so filming may not find it.",
    }
}

fn button(class: &'static str, label: &str, busy: &Signal<bool>, act: Rc<dyn Fn()>) -> E {
    let busy = busy.clone();
    E::new("button")
        .attr("type", "button")
        .class(class)
        .bind_flag("disabled", move || busy.get())
        .text(label)
        .on_click(move || act())
}

impl OffPlanBanner {
    pub fn build(self) -> E {
        let OffPlanBanner { reason, goto_path, doing, busy, on_goto, on_replay, on_anyway, on_cancel } = self;
        let mut actions = Vec::new();
        if let (Some(on_goto), Some(path)) = (on_goto, goto_path) {
            actions.push(button("btn small primary", &format!("Add \"Go to {path}\" first"), &busy, on_goto));
        }
        actions.push(button("btn small", "Replay to here", &busy, on_replay));
        if let Some(act) = on_anyway {
            actions.push(button("btn small", &format!("{doing} anyway"), &busy, act));
        }
        if let Some(act) = on_cancel {
            actions.push(button("btn small", "Cancel", &busy, act));
        }
        E::new("div")
            .class("banner quiet off-plan")
            .attr("role", "alert")
            .child(icon(Icon::MapPinOff, 18))
            .child(
                E::new("div")
                    .child(E::new("strong").text("The Live Page is off the Plan."))
                    .child(E::new("p").text(why(&reason))),
            )
            .child(E::new("div").class("off-plan-actions").children(actions))
    }
}
