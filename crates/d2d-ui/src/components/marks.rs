//! Port of `packages/studio/src/components/Marks.tsx`: the check, cross, ring and brackets drawn over frames, the
//! status dot of the floor tally, and the spinner of a running frame.

use crate::dom::E;
use crate::support::run::FrameState;
use crate::ui::icon_data::Icon;
use crate::ui::icons::icon;

fn mark_svg(class: &str, view_box: &str) -> E {
    E::svg("svg")
        .class(class)
        .attr("viewBox", view_box)
        .attr("aria-hidden", "true")
}

/// Check drawn inside a boxed corner stamp when the Step was filmed.
fn check_mark() -> E {
    mark_svg("mark mark-check", "0 0 24 24")
        .child(E::svg("path").attr("d", "M4.5 12.8 9.6 18 19.5 6.2").attr("pathLength", "1"))
}

/// Red-pencil ring drawn around a failed sheet, outside its border.
fn pencil_ring() -> E {
    mark_svg("ring", "0 0 100 100")
        .attr("preserveAspectRatio", "none")
        .child(
            E::svg("rect")
                .attr("x", "2")
                .attr("y", "2")
                .attr("width", "96")
                .attr("height", "96")
                .attr("vector-effect", "non-scaling-stroke"),
        )
}

/// Corner brackets marking a frame whose Repair was accepted.
fn correction_brackets() -> E {
    mark_svg("brackets", "0 0 100 100")
        .attr("preserveAspectRatio", "none")
        .child(
            E::svg("path")
                .attr("d", "M1.5 14 V1.5 H14 M86 1.5 H98.5 V14 M98.5 86 V98.5 H86 M14 98.5 H1.5 V86")
                .attr("vector-effect", "non-scaling-stroke"),
        )
}

/// Red cross stamped on a failed frame. Also the "Failed here" mark of an Action.
pub fn fail_x() -> E {
    E::svg("svg")
        .class("fail-x mark")
        .attr("viewBox", "0 0 24 24")
        .attr("aria-label", "Failed")
        .attr("role", "img")
        .child(E::svg("path").attr("d", "M6 6 18 18").attr("pathLength", "1"))
        .child(E::svg("path").attr("d", "M18 6 6 18").attr("pathLength", "1"))
}

/// Status dot for the floor tally: filled when the Steps are settled, outlined when not reached.
pub fn status_dot(filled: bool) -> E {
    mark_svg(if filled { "dot filled" } else { "dot" }, "0 0 8 8")
        .child(E::svg("circle").attr("cx", "4").attr("cy", "4").attr("r", "3"))
}

fn spinner() -> E {
    icon(Icon::LoaderCircle, 22)
        .class("spin")
        .attr("aria-hidden", "false")
        .attr("aria-label", "Running")
        .attr("role", "img")
}

/// Marks drawn over a frame's shot. A not-reached frame gets a hatch class instead (see the frame grid).
/// `index` is the frame's place on the sheet order; it staggers the check draw through `--i`.
pub fn shot_marks(state: FrameState, repaired: bool, index: u32) -> Vec<E> {
    let delay = format!("--i: {index}");
    match state {
        FrameState::Filming | FrameState::Replaying => {
            vec![E::new("span").class("mark-slot").child(spinner())]
        }
        FrameState::Filmed | FrameState::Fresh | FrameState::Drifted => {
            let mut marks = Vec::new();
            if repaired {
                marks.push(E::new("span").class("mark-slot").child(correction_brackets()));
            }
            marks.push(
                E::new("span")
                    .class("stamp")
                    .attr("style", &delay)
                    .child(check_mark()),
            );
            marks
        }
        FrameState::Failed => vec![E::new("span")
            .class("stamp stamp-fail")
            .attr("style", &delay)
            .child(fail_x())],
        _ => Vec::new(),
    }
}

/// Marks drawn around a whole sheet: the red-pencil ring and its "Repair ready" tab.
pub fn sheet_marks(state: FrameState, repair_ready: bool) -> Vec<E> {
    if !matches!(state, FrameState::Failed) {
        return Vec::new();
    }
    let mut mark = E::new("span").class("sheet-mark").child(pencil_ring());
    if repair_ready {
        mark = mark.child(E::new("span").class("repair-tab").text("Repair ready"));
    }
    vec![mark]
}
