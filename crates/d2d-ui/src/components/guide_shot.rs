//! Port of `packages/studio/src/components/GuideShot.tsx`: a Step's Guide shot with a box over each Action's
//! Fingerprint, placed as percentages of the viewport so it scales with the frame.

use std::rc::Rc;

use d2d_api::{Action, Rect, ViewportDTO};

use crate::dom::E;

/// Called with the Action's index when its box is clicked.
pub type Pick = Rc<dyn Fn(usize)>;

/// `boxStyle`: CSS `left/top/width/height` as percentages of the viewport.
pub fn box_style(rect: Rect, viewport: ViewportDTO) -> String {
    let (w, h) = (f64::from(viewport.width), f64::from(viewport.height));
    format!(
        "left: {}%; top: {}%; width: {}%; height: {}%",
        rect.x / w * 100.0,
        rect.y / h * 100.0,
        rect.width / w * 100.0,
        rect.height / h * 100.0,
    )
}

/// `boxOf`: the Fingerprint box of an Action, when it has a Fingerprint.
pub fn box_of(action: &Action) -> Option<Rect> {
    match action {
        Action::Click { fingerprint, .. }
        | Action::Hover { fingerprint, .. }
        | Action::Highlight { fingerprint, .. }
        | Action::Fill { fingerprint, .. }
        | Action::Select { fingerprint, .. }
        | Action::Press { fingerprint, .. }
        | Action::Scroll { fingerprint, .. }
        | Action::Drag { fingerprint, .. } => fingerprint.as_ref().map(|f| f.rect),
        Action::Goto { .. } | Action::Wait { .. } | Action::WaitUntil { .. } => None,
    }
}

/// `shot`: the Step's Guide screenshot URL, when it has one.
pub fn guide_shot(
    viewport: ViewportDTO,
    shot: Option<&str>,
    actions: &[Action],
    selected: Option<usize>,
    failed: Option<usize>,
    on_select: Option<Pick>,
) -> E {
    let frame = E::new("div")
        .class("guide-frame")
        .attr("style", &format!("aspect-ratio: {} / {}", viewport.width, viewport.height))
        .child(match shot.filter(|s| !s.is_empty()) {
            Some(src) => E::new("img").attr("src", src).attr("alt", "Guide shot of this Step"),
            None => E::new("div")
                .class("guide-empty")
                .text("No Guide shot yet. Film the Step to capture one."),
        })
        .children(actions.iter().enumerate().filter_map(|(j, action)| {
            let rect = box_of(action)?;
            let mut class = String::from("fp-box");
            if selected == Some(j) {
                class.push_str(" selected");
            }
            if failed == Some(j) {
                class.push_str(" failed");
            }
            let pick = on_select.clone();
            Some(
                E::new("button")
                    .attr("type", "button")
                    .class(&class)
                    .attr("style", &box_style(rect, viewport))
                    .attr("aria-label", &format!("Action {}", j + 1))
                    .on_click(move || {
                        if let Some(pick) = &pick {
                            pick(j);
                        }
                    }),
            )
        }));
    E::new("figure")
        .class("guide")
        .child(frame)
        .child(E::new("figcaption").text("Guide shot. Boxes mark each Action's Fingerprint."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn box_style_is_percent_of_the_viewport() {
        let rect = Rect { x: 128.0, y: 72.0, width: 640.0, height: 36.0 };
        let vp = ViewportDTO { width: 1280, height: 720 };
        assert_eq!(box_style(rect, vp), "left: 10%; top: 10%; width: 50%; height: 5%");
    }

    #[test]
    fn only_fingerprinted_actions_have_a_box() {
        let fp = json!({"box": {"x": 1.0, "y": 2.0, "width": 3.0, "height": 4.0}, "tag": "button"});
        let click: Action = serde_json::from_value(json!({"action": "click", "selector": "#a", "fingerprint": fp})).expect("click");
        let goto: Action = serde_json::from_value(json!({"action": "goto", "path": "/"})).expect("goto");
        assert_eq!(box_of(&click), Some(Rect { x: 1.0, y: 2.0, width: 3.0, height: 4.0 }));
        assert_eq!(box_of(&goto), None);
    }
}
