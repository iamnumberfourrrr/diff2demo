//! Port of `DemoTabs.tsx`: the row of open Demos under the top bar. Closing the active tab moves to a neighbour.

use crate::api::store;
use crate::dom::{window, E};
use crate::router::demo_href;
use crate::support::open_demos;
use crate::ui::icons::{icon, Icon};

/// Open tabs as (demo id, title). Reads the tab list and the store, so the row follows both.
fn tab_rows() -> Vec<(String, String)> {
    let ids = open_demos::tabs();
    store::with_state(|s| {
        ids.into_iter()
            .map(|id| {
                let title = s.demo_title(&id);
                (id, title)
            })
            .collect()
    })
}

/// The tab row is hidden when no Demo is open, so the empty bar takes no space.
pub fn demo_tabs(active: Option<String>) -> E {
    let list = E::new("ul").region(tab_rows, move |rows: &Vec<(String, String)>| {
        rows.iter()
            .map(|(id, title)| {
                let is_active = active.as_deref() == Some(id.as_str());
                tab_item(id, title, is_active)
            })
            .collect()
    });
    E::new("nav")
        .class("demo-tabs")
        .attr("aria-label", "Open Demos")
        .bind_attr_with("hidden", || open_demos::tabs().is_empty().then(String::new))
        .child(list)
}

fn tab_item(id: &str, title: &str, is_active: bool) -> E {
    let did = id.to_owned();
    let close = E::new("button")
        .class("icon-btn demo-tab-close")
        .attr("type", "button")
        .attr("aria-label", &format!("Close {title}"))
        .child(icon(Icon::X, 14))
        .on_click(move || close_tab(&did, is_active));
    E::new("li")
        .class(if is_active { "demo-tab active" } else { "demo-tab" })
        .child(
            E::new("a")
                .class("demo-tab-link")
                .attr("href", &demo_href(id))
                .attr("title", title)
                .current(is_active)
                .text(title),
        )
        .child(close)
}

/// Close one tab. When the closed tab was the active one, navigation moves to the tab on its right, else
/// its left, else the Projects route.
fn close_tab(did: &str, was_active: bool) {
    let ids = open_demos::tabs();
    let next = ids
        .iter()
        .position(|id| id == did)
        .and_then(|at| {
            ids.get(at + 1)
                .or_else(|| at.checked_sub(1).and_then(|left| ids.get(left)))
        })
        .cloned();
    open_demos::close(did);
    if was_active {
        let hash = next.map_or_else(|| "#/".to_owned(), |n| demo_href(&n));
        if let Some(w) = window() {
            let _ = w.location().set_hash(&hash);
        }
    }
}
