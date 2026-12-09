//! Port of `packages/studio/src/components/DemoBoard.tsx`: a project's Demos as storyboard sheets. The first
//! Guide shot, the title, where the Demo came from, and its state.

use d2d_api::{DemoState, DemoSummary};
use wasm_bindgen::{JsCast, JsValue};

use super::badge_class;
use crate::dom::{now_ms, E};
use crate::format::{ago, demo_state_label, state_tone, Tone};
use crate::router::demo_href;

/// Failures first, then work in flight, then everything else.
fn rank(state: DemoState) -> u8 {
    match state {
        DemoState::Error | DemoState::NeedsRepairDecision => 0,
        DemoState::Planning | DemoState::Recording | DemoState::Rendering => 1,
        DemoState::Draft | DemoState::Recorded | DemoState::Rendered => 2,
    }
}

/// `new Date(iso).toLocaleDateString()`, the fallback `ago` uses after thirty days.
fn locale_date(iso: &str) -> String {
    let date = JsValue::from(js_sys::Date::new(&JsValue::from_str(iso)));
    js_sys::Reflect::get(&date, &JsValue::from_str("toLocaleDateString"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call0(&date).ok())
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

/// The Demos of one project, failures first, newest first inside each rank.
pub fn demo_board(mut demos: Vec<DemoSummary>) -> E {
    if demos.is_empty() {
        return E::new("div")
            .class("empty")
            .child(E::new("strong").text("No Demos yet"))
            .text("Start one below: from commits, a Brief, a browser window you show it in, a recording or test, or a blank page.");
    }
    demos.sort_by(|a, b| rank(a.state).cmp(&rank(b.state)).then_with(|| b.updated_at.cmp(&a.updated_at)));
    E::new("ul")
        .class("demo-board")
        .children(demos.iter().map(|demo| E::new("li").child(demo_sheet(demo))))
}

fn demo_sheet(demo: &DemoSummary) -> E {
    let tone = state_tone(demo.state);
    let class = if tone == Some(Tone::Failed) { "demo-sheet failed" } else { "demo-sheet" };
    let shot = match &demo.thumb_url {
        Some(url) => E::new("img").attr("src", url).attr("alt", "").attr("loading", "lazy"),
        None => E::new("span").class("demo-sheet-blank").text("Not filmed yet"),
    };
    let badge_tone = if demo.state == DemoState::Rendered { "done" } else { tone.map_or("", Tone::as_str) };
    let head = E::new("span")
        .class("demo-sheet-head")
        .child(E::new("span").class("demo-title").attr("title", &demo.title).text(&demo.title))
        .child(E::new("span").class(&badge_class(badge_tone)).text(demo_state_label(demo.state)));
    let updated = demo.updated_at.clone();
    let ago_text = ago(js_sys::Date::parse(&updated), now_ms(), || locale_date(&updated));
    let noun = if demo.steps == 1 { "Step" } else { "Steps" };
    let meta = E::new("span")
        .class("muted meta")
        .text(&format!("{} {noun} · updated {ago_text}", demo.steps));
    let body = E::new("span")
        .class("demo-sheet-body")
        .child(head)
        .child(source(demo))
        .child(meta);
    E::new("a")
        .class(class)
        .attr("href", &demo_href(&demo.id))
        .child(E::new("span").class("demo-sheet-shot").child(shot))
        .child(body)
}

/// Where the Demo was planned from, in one line: the uncommitted work, the commits, the Brief, or nothing.
fn source(demo: &DemoSummary) -> E {
    let root = E::new("span").class("demo-sheet-source");
    if let Some(change) = demo.change.as_ref().filter(|c| c.uncommitted == Some(true)) {
        return root
            .child(E::new("code").class("sha-chip").text("uncommitted"))
            .text(&format!(" {}", change.subject));
    }
    if let Some(change) = &demo.change {
        let first = change.shas.first().map_or("", |sha| &sha[..sha.len().min(7)]);
        let more = if change.shas.len() > 1 { format!(" +{}", change.shas.len() - 1) } else { String::new() };
        return root
            .child(E::new("code").class("sha-chip").text(&format!("{first}{more}")))
            .text(&format!(" {}", change.subject));
    }
    if let Some(brief) = &demo.brief {
        return root
            .child(E::new("code").class("sha-chip").text("Brief"))
            .text(&format!(" {brief}"));
    }
    if let Some(made) = &demo.made_from {
        return root.child(E::new("span").class("muted").text(made));
    }
    root.child(E::new("span").class("muted").text("Blank, taught on the Live Page"))
}
