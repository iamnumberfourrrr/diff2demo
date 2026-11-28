//! Port of `packages/studio/src/components/RepairCard.tsx`.

use std::rc::Rc;

use d2d_api::DemoDetail;

use crate::dom::E;
use crate::rt::Signal;
use crate::support::plan::{repair_rows, repair_side, RepairRow};
use crate::support::run::active_failure;
use crate::ui::icons::{icon, Icon};

/// The Repair awaiting a decision, or nothing when the Demo has none. `on_decide(true)` accepts it, `on_decide(false)` rejects it.
pub fn repair_card(demo: &DemoDetail, busy: Signal<bool>, on_decide: Rc<dyn Fn(bool)>) -> Option<E> {
    let run = demo.run.as_ref()?;
    let proposal = run.proposal.as_ref()?;
    let place = if proposal.step < 0 { "Setup".to_owned() } else { format!("Step {}", proposal.step + 1) };

    let (before_n, _) = repair_side(&proposal.before);
    let (after_n, _) = repair_side(&proposal.after);
    let narration_changed = before_n.is_some() && before_n != after_n;
    let rows = repair_rows(&proposal.before, &proposal.after);

    let head = E::new("header")
        .child(icon(Icon::TriangleAlert, 20))
        .child(E::new("h2").attr("id", "repair-title").attr("tabindex", "-1").text(&format!("Repair proposed for {place}")))
        .child(E::new("span").class("repair-by").text(&format!("by {}", proposal.by)));

    let mut section = E::new("section")
        .class("repair")
        .attr("aria-labelledby", "repair-title")
        .child(head);

    if let Some(failure) = active_failure(Some(run)) {
        section = section.child(
            E::new("div")
                .class("repair-error")
                .child(E::new("span").class("mono").text(&failure.error))
                .child(E::new("span").class("mono muted").text(&failure.url)),
        );
    }

    let compare = E::new("div")
        .class("repair-compare")
        .child(repair_row_el(true, before_n, narration_changed, &rows))
        .child(repair_row_el(false, after_n, narration_changed, &rows));

    let actions = E::new("div")
        .class("repair-actions")
        .child({
            let yes = on_decide.clone();
            E::new("button")
                .class("btn primary")
                .attr("type", "button")
                .bind_flag("disabled", {
                    let busy = busy.clone();
                    move || busy.get()
                })
                .child(icon(Icon::Check, 16))
                .text(" Accept Repair")
                .on_click(move || yes(true))
        })
        .child({
            let no = on_decide.clone();
            E::new("button")
                .class("btn")
                .attr("type", "button")
                .bind_flag("disabled", move || busy.get())
                .child(icon(Icon::X, 16))
                .text(" Reject")
                .on_click(move || no(false))
        });

    Some(
        section
            .child(compare)
            .child(
                E::new("p")
                    .class("muted")
                    .text(&format!("Accept to change your Plan and film {place} again, or reject it and fix the {place} yourself.")),
            )
            .child(actions),
    )
}

/// One column of the comparison: the Before side shows what was struck out, the After side what replaces it.
fn repair_row_el(before: bool, narration: Option<&str>, narration_changed: bool, rows: &[RepairRow]) -> E {
    let mut body = E::new("div").class("repair-body");
    if let (true, Some(n)) = (narration_changed, narration) {
        let class = if before { "narration-was" } else { "narration-now" };
        body = body.child(E::new("p").class(class).text(n));
    }
    let diff = E::new("ol").class("diff").children(rows.iter().filter_map(|r| {
        let value = if before { r.was.as_deref() } else { r.now.as_deref() }?;
        let item = if r.was == r.now {
            E::new("li").class("same").text(value)
        } else {
            let mark = if before { E::new("s").class("was") } else { E::new("span").class("now") };
            E::new("li").class("changed").child(mark.text(value))
        };
        Some(item)
    }));
    body = body.child(diff);

    let label = if before { "Before" } else { "After" };
    let class = if before { "repair-row before" } else { "repair-row after" };
    E::new("div")
        .class(class)
        .child(E::new("span").class("repair-label").text(label))
        .child(body)
}
