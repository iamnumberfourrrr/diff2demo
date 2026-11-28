//! Port of `packages/studio/src/components/OutputsTab.tsx`: the rendered files and the timeline of the last
//! Render. Rendering is available once every Step has a current Take.

use std::rc::Rc;

use d2d_api::{DemoDetail, DemoState, OutputKind};
use wasm_bindgen_futures::spawn_local;

use crate::api::{client, store};
use crate::dom::E;
use crate::format::{bytes, seconds};
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

fn kind_label(kind: OutputKind) -> &'static str {
    match kind {
        OutputKind::Demo => "Demo",
        OutputKind::Captions => "Captions",
        OutputKind::Preview => "Preview",
        OutputKind::Guide => "Guide",
        OutputKind::Report => "Report",
        OutputKind::Plan => "Plan",
    }
}

/// `busy` is the Render request in flight. The caller owns it, so rebuilding this body after a store
/// update cannot forget that a Render is still pending.
pub fn outputs_tab(demo: &DemoDetail, locked: bool, busy: Signal<bool>, on_error: Rc<dyn Fn(String)>) -> E {
    let rendered = demo.summary.state == DemoState::Rendered;
    let can_render = rendered || demo.summary.state == DemoState::Recorded;
    let did = demo.summary.id.clone();
    let busy_flag = busy.clone();

    let render = move || {
        busy.set(true);
        let busy = busy.clone();
        let did = did.clone();
        let on_error = on_error.clone();
        spawn_local(async move {
            match client::render(&did).await {
                Ok(job) => store::put_job(job),
                Err(failure) => on_error(failure.message),
            }
            busy.set(false);
        });
    };
    let button = E::new("button")
        .class("btn primary")
        .attr("type", "button")
        .bind_flag("disabled", move || !can_render || locked || busy_flag.get())
        .on_click(render)
        .child(icon(Icon::Film, 16))
        .text(if rendered { "Render again" } else { "Render" });

    let intro = E::new("div")
        .child(E::new("h2").text("Outputs"))
        .child(E::new("p").class("muted").text(if can_render {
            "Render joins the Takes with their Narration and writes the files below. Nothing is filmed again."
        } else {
            "Render is available once every Step has a current Take."
        }));
    let head = E::new("div").class("outputs-head").child(intro).child(button);

    let outputs = demo.outputs.as_deref().unwrap_or_default();
    let files = if outputs.is_empty() {
        E::new("div")
            .class("empty")
            .child(E::new("strong").text("Nothing rendered yet."))
            .child(E::new("p").text("The Demo, captions and the last recording report appear here."))
    } else {
        E::new("ul").class("output-list").children(outputs.iter().map(|file| {
            E::new("li")
                .child(E::new("span").class("output-kind").text(kind_label(file.kind)))
                .child(
                    E::new("a")
                        .attr("href", &file.url)
                        .attr("download", &file.name)
                        .attr("target", "_blank")
                        .attr("rel", "noreferrer")
                        .text(&file.name),
                )
                .child(E::new("span").class("muted").text(&bytes(file.bytes as f64)))
        }))
    };

    let mut root = E::new("div").class("outputs").child(head).child(files);
    let timeline = demo.timeline.as_deref().unwrap_or_default();
    if !timeline.is_empty() {
        let header = E::new("tr").children(
            ["Step", "Start", "End", "Length"].map(|h| E::new("th").attr("scope", "col").text(h)),
        );
        let rows = timeline.iter().enumerate().map(|(i, t)| {
            E::new("tr")
                .child(E::new("th").attr("scope", "row").text(&format!("Step {}", i + 1)))
                .child(E::new("td").text(&seconds(t.start)))
                .child(E::new("td").text(&seconds(t.end)))
                .child(E::new("td").text(&seconds(t.duration)))
        });
        root = root.child(
            E::new("table")
                .class("timeline")
                .child(E::new("caption").text("Placement in the rendered Demo"))
                .child(E::new("thead").child(header))
                .child(E::new("tbody").children(rows)),
        );
    }
    root
}
