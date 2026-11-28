//! Routed screens: one module per `packages/studio/src/screens/*.tsx`. `view` maps a route to the nodes the
//! `<main>` area shows; add a screen by adding a module and one match arm (PORTING.md has the recipe).

pub mod demo;
pub mod projects;

use crate::dom::E;
use crate::router::Route;

/// The screen for `route`. Rebuilt (old scope disposed) whenever the route value changes.
pub fn view(route: &Route) -> Vec<E> {
    match route {
        Route::Projects { project_id } => projects::view(project_id.as_deref()),
        Route::Demo { demo_id } => demo::view(demo_id),
    }
}
