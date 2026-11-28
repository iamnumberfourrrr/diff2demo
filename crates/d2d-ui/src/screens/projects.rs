//! Port of `packages/studio/src/screens/ProjectsScreen.tsx`: the Projects list's one open Project (its workspace) on the
//! left, and on the right the Add a Project form with the Auth Profiles. Projects are loaded once; the open one follows
//! the route, or the first when none is named.

use wasm_bindgen_futures::spawn_local;

use d2d_api::AuthProfileInfo;

use crate::api::client::{self, Failure};
use crate::api::store;
use crate::components::auth_profiles::auth_profiles;
use crate::components::project_workspace::project_workspace;
use crate::components::top_bar::{top_bar, Active};
use crate::dom::{self, E};
use crate::router::project_href;
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

/// What the main column shows for the Projects list itself: loading, empty, or nothing (a Project or an error).
#[derive(Clone, PartialEq)]
enum List {
    Hidden,
    Loading,
    Empty,
    Ready,
}

pub fn view(project_id: Option<&str>) -> Vec<E> {
    let profiles: Signal<Option<Vec<AuthProfileInfo>>> = Signal::new(None);
    let profiles_error: Signal<Option<String>> = Signal::new(None);
    spawn_local(load_profiles(profiles.clone(), profiles_error.clone()));

    let reload_profiles = profiles.clone();
    let reload_error = profiles_error.clone();
    let reload = move || spawn_local(load_profiles(reload_profiles.clone(), reload_error.clone()));

    let pref: Option<String> = project_id.map(str::to_owned);
    let workspace_profiles = profiles.clone();
    let main = E::new("main")
        .class("projects-main")
        .attr("tabindex", "-1")
        .region(
            || store::with_state(|s| s.projects_error.as_ref().map(|f| f.message.clone())),
            |error: &Option<String>| match error {
                Some(msg) => vec![load_error(msg)],
                None => Vec::new(),
            },
        )
        .region(
            || {
                store::with_state(|s| {
                    if s.projects_error.is_some() {
                        List::Hidden
                    } else {
                        match &s.projects {
                            None => List::Loading,
                            Some(p) if p.is_empty() => List::Empty,
                            Some(_) => List::Ready,
                        }
                    }
                })
            },
            |list: &List| match list {
                List::Loading => vec![
                    E::new("div")
                        .class("skeleton tall")
                        .attr("aria-label", "Loading projects"),
                ],
                List::Empty => vec![empty_list()],
                List::Hidden | List::Ready => Vec::new(),
            },
        )
        .region(
            move || resolve(pref.as_deref()),
            move |pid: &Option<String>| match pid {
                Some(pid) => vec![project_workspace(pid.clone(), workspace_profiles.clone())],
                None => Vec::new(),
            },
        );

    let side = E::new("aside")
        .class("projects-side")
        .attr("aria-label", "Add a Project and Auth Profiles")
        .child(add_project())
        .child(auth_profiles(profiles, profiles_error, reload));

    let body = E::new("div").class("projects").child(main).child(side);

    let mut out = top_bar(Active::Projects, None, None, Vec::new());
    out.push(E::new("div").class("screen").child(body));
    out
}

async fn load_profiles(
    profiles: Signal<Option<Vec<AuthProfileInfo>>>,
    error: Signal<Option<String>>,
) {
    match client::auth_profiles().await {
        Ok(list) => {
            profiles.set(Some(list));
            error.set(None);
        }
        Err(f) => error.set(Some(f.message)),
    }
}

/// The Project the screen shows: the one named by the route, else the first listed.
fn resolve(pref: Option<&str>) -> Option<String> {
    store::with_state(|s| {
        let ps = s.projects.as_deref()?;
        pref.and_then(|id| ps.iter().find(|p| p.id == id))
            .or_else(|| ps.first())
            .map(|p| p.id.clone())
    })
}

fn load_error(message: &str) -> E {
    E::new("div")
        .class("empty error")
        .attr("role", "alert")
        .child(E::new("span").text(&format!("Could not load projects: {message}")))
        .child(
            E::new("button")
                .class("btn small")
                .attr("type", "button")
                .on_click(|| spawn_local(store::load_projects()))
                .child(icon(Icon::RefreshCw, 16))
                .text("Retry"),
        )
}

fn empty_list() -> E {
    E::new("div")
        .class("empty")
        .child(E::new("strong").text("No Projects yet"))
        .text("A Project is a repository on this machine. Add one with its path on the right.")
}

/// The Add a Project form. A successful add opens the new Project.
fn add_project() -> E {
    let path: Signal<String> = Signal::new(String::new());
    let adding = Signal::new(false);
    let failure: Signal<Option<Failure>> = Signal::new(None);

    let disabled_path = path.clone();
    let disabled_adding = adding.clone();
    let label_adding = adding.clone();
    let region_adding = adding.clone();

    let form = E::new("form")
        .class("add-form")
        .on_submit({
            let (path, adding, failure) = (path.clone(), adding.clone(), failure.clone());
            move || add(path.clone(), adding.clone(), failure.clone())
        })
        .child(
            E::new("label")
                .class("field grow")
                .child(E::new("span").class("sr-only").text("Repository path"))
                .child(
                    E::new("input")
                        .class("input mono")
                        .attr("placeholder", "/Users/you/code/my-app")
                        .flag("required", true)
                        .bind_value(path),
                ),
        )
        .child(
            E::new("button")
                .class("btn")
                .attr("type", "submit")
                .bind_flag("disabled", move || {
                    disabled_adding.get() || disabled_path.with(|p| p.trim().is_empty())
                })
                .child(icon(Icon::Plus, 16))
                .text_with(move || if label_adding.get() { "Adding…" } else { "Add" }.to_owned())
                .region(
                    move || region_adding.get(),
                    |adding: &bool| {
                        if *adding {
                            Vec::new()
                        } else {
                            vec![E::new("span").class("sr-only").text(" Project")]
                        }
                    },
                ),
        );

    E::new("section")
        .class("side-section")
        .attr("aria-labelledby", "add-title")
        .child(E::new("h2").attr("id", "add-title").class("side-title").text("Add a Project"))
        .child(form)
        .child(
            E::new("p")
                .class("muted meta")
                .text("The absolute path to a repository on this machine."),
        )
        .region(
            move || failure.get(),
            |f: &Option<Failure>| f.iter().map(add_failure).collect(),
        )
}

fn add_failure(f: &Failure) -> E {
    let mut banner = E::new("div")
        .class("empty error")
        .attr("role", "alert")
        .child(E::new("strong").text(&f.message));
    for line in &f.details {
        banner = banner.child(E::new("p").class("muted meta").text(line));
    }
    banner
}

fn add(path: Signal<String>, adding: Signal<bool>, failure: Signal<Option<Failure>>) {
    let p = path.with_untracked(|p| p.trim().to_owned());
    adding.set(true);
    failure.set(None);
    spawn_local(async move {
        match client::add_project(&p).await {
            Ok(project) => {
                let id = project.id.clone();
                store::put_project(project);
                path.set(String::new());
                navigate(&project_href(&id));
            }
            Err(f) => failure.set(Some(f)),
        }
        adding.set(false);
    });
}

fn navigate(hash: &str) {
    if let Some(w) = dom::window() {
        let _ = w.location().set_hash(hash);
    }
}
