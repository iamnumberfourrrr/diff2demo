//! Port of `TopBar.tsx`: brand, navigation, the open Demo tabs, and the header actions every screen shares.
//! Screens render it themselves (as in TS), so it is rebuilt with each route.

use crate::components::demo_tabs::demo_tabs;
use crate::components::jobs::jobs_indicator;
use crate::components::live_pages::live_pages_indicator;
use crate::components::logo_mark::logo_mark;
use crate::components::theme_toggle::theme_toggle;
use crate::dom::E;
use crate::router::demo_href;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Active {
    Projects,
    Demo,
}

/// The header and the Demo tab row, as the sibling nodes a screen renders first.
pub fn top_bar(active: Active, demo_id: Option<String>, crumb: Option<E>, actions: Vec<E>) -> Vec<E> {
    let mut nav = E::new("nav")
        .class("nav")
        .attr("aria-label", "Studio")
        .child(
            E::new("a")
                .attr("href", "#/")
                .current(active == Active::Projects)
                .text("Projects"),
        );
    if let Some(did) = &demo_id {
        nav = nav.child(
            E::new("a")
                .attr("href", &demo_href(did))
                .current(active == Active::Demo)
                .text("Demo"),
        );
    }

    let brand = E::new("a")
        .class("brand")
        .attr("href", "#/")
        .child(logo_mark(24))
        .child(
            E::new("span")
                .text("diff")
                .child(E::new("span").class("brand-2").text("2"))
                .text("demo"),
        );

    let top_actions = E::new("div")
        .class("top-actions")
        .children(actions)
        .child(live_pages_indicator(demo_id.clone()))
        .child(jobs_indicator())
        .child(theme_toggle());

    let mut header = E::new("header").class("top").child(brand).child(nav);
    if let Some(c) = crumb {
        header = header.child(c);
    }
    vec![header.child(top_actions), demo_tabs(demo_id)]
}
