//! Port of `App.tsx` and `main.tsx`: the page shell (skip link, reconnect banner, sidebar, routed screen).
//!
//! The wasm start function builds everything inside one never-disposed reactive root, so signals, effects and
//! listeners created here live as long as the page.

use wasm_bindgen::prelude::wasm_bindgen;

use crate::api::store::{self, Connection};
use crate::components::project_sidebar::project_sidebar;
use crate::dom::{by_id, document, E};
use crate::router::{self, Route};
use crate::rt::{effect, root, untrack};
use crate::screens;
use crate::support::open_demos;

/// Moves keyboard focus past the sidebar and top bar. A button, not a link: `#main` would change the route.
fn skip_link() -> E {
    E::new("button").class("skip-link").attr("type", "button").text("Skip to content").on_click(|| {
        use wasm_bindgen::JsCast;
        let main = document().and_then(|d| d.query_selector("main").ok().flatten());
        if let Some(main) = main.and_then(|m| m.dyn_into::<web_sys::HtmlElement>().ok()) {
            let _ = main.focus();
        }
    })
}

/// Shown while the event stream is down; the store keeps serving what it has.
fn net_bar() -> E {
    E::new("div").class("net-bar-slot").region(
        || store::with_state(|s| s.connection) == Connection::Reconnecting,
        |down: &bool| {
            if *down {
                vec![E::new("div")
                    .class("net-bar")
                    .attr("role", "status")
                    .text("Connection to the Studio server lost. Reconnecting…")]
            } else {
                Vec::new()
            }
        },
    )
}

/// The whole page, as the single child of `#root`.
pub fn app() -> E {
    // Opening a Demo route adds its tab, as the TS `useEffect([demoId])` did.
    effect(|| {
        if let Route::Demo { demo_id } = router::route() {
            untrack(|| open_demos::open(&demo_id));
        }
    });
    store::acquire_live();

    let main = E::new("div")
        .class("workspace-main")
        .region(router::route, |route: &Route| screens::view(route));
    E::new("div")
        .class("app")
        .child(skip_link())
        .child(net_bar())
        .child(E::new("div").class("workspace").child(project_sidebar()).child(main))
}

/// Entry point called by the wasm module on load: mounts the app into `#root`.
#[wasm_bindgen(start)]
pub fn start() {
    let Some(host) = by_id("root") else {
        wasm_bindgen::throw_str("Missing #root element.");
    };
    root(|| {
        router::install();
        let page = app().into_node();
        let _ = host.append_child(&page);
    });
}
