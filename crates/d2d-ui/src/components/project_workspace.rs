//! Port of `packages/studio/src/components/ProjectWorkspace.tsx`: one Project, who it is (name, path, git, settings),
//! its Demos as a board, then where a new Demo starts. Built once per Project; its parts read the store.

use std::rc::Rc;

use d2d_api::{AuthProfileInfo, DemoSummary, ProjectSummary};
use wasm_bindgen_futures::spawn_local;

use crate::api::store;
use crate::components::demo_board::demo_board;
use crate::components::git_controls::git_controls;
use crate::components::new_demo::new_demo;
use crate::components::project_settings::project_settings;
use crate::dom::E;
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

/// Reads the Project from the store; `None` when it is not (or no longer) listed.
fn with_project<R>(pid: &str, f: impl FnOnce(&ProjectSummary) -> R) -> Option<R> {
    store::with_state(|s| {
        s.projects
            .as_deref()
            .and_then(|ps| ps.iter().find(|p| p.id == pid))
            .map(f)
    })
}

/// Whether the Project needs setup before Demos can be planned: its config is missing or unreadable.
#[derive(Clone, PartialEq)]
enum Setup {
    Hidden,
    Missing,
    Broken(String),
}

fn setup_of(pid: &str) -> Setup {
    with_project(pid, |p| match (&p.config, &p.config_error) {
        (_, Some(e)) => Setup::Broken(e.clone()),
        (None, None) => Setup::Missing,
        (Some(_), None) => Setup::Hidden,
    })
    .unwrap_or(Setup::Hidden)
}

fn demos_of(pid: &str) -> Vec<DemoSummary> {
    with_project(pid, |p| p.demos.clone()).unwrap_or_default()
}

/// The project-level setup banner, the TS `needsSetup` branch.
fn setup_banner(setup: &Setup, open: Signal<bool>) -> Vec<E> {
    let (title, message) = match setup {
        Setup::Hidden => return Vec::new(),
        Setup::Missing => (
            "Set up this project first".to_owned(),
            "Tell the Studio where the Target App runs; then Demos can be planned and filmed.".to_owned(),
        ),
        Setup::Broken(e) => ("The config cannot be read".to_owned(), e.clone()),
    };
    vec![E::new("div")
        .class("banner")
        .attr("role", "alert")
        .child(icon(Icon::Settings, 20))
        .child(
            E::new("div")
                .child(E::new("strong").text(&title))
                .child(E::new("p").text(&message)),
        )
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "button")
                .on_click(move || open.set(true))
                .text("Open settings"),
        )]
}

/// The Project's workspace. `profiles` is the screen's Auth Profiles list, shared with the settings sheet.
pub fn project_workspace(pid: String, profiles: Signal<Option<Vec<AuthProfileInfo>>>) -> E {
    let load = pid.clone();
    spawn_local(async move { store::load_project(&load).await });

    let open = Signal::new(false);
    let has_git_pid = pid.clone();
    let git_pid = pid.clone();

    let tools = E::new("div")
        .class("project-tools")
        .region(
            move || {
                store::with_state(|s| {
                    s.project_details
                        .get(&has_git_pid)
                        .is_some_and(|d| d.git.is_some())
                })
            },
            move |has_git: &bool| {
                if *has_git {
                    vec![git_controls(&git_pid)]
                } else {
                    Vec::new()
                }
            },
        )
        .children({
            let settings_pid = pid.clone();
            project_settings(
                pid.clone(),
                move || with_project(&settings_pid, |p| p.clone()),
                open.clone(),
                profiles,
            )
        });

    let name_pid = pid.clone();
    let path_pid = pid.clone();
    let title_pid = pid.clone();
    let head = E::new("header").class("project-head").child(
        E::new("div")
            .class("project-id")
            .child(
                E::new("h1")
                    .attr("id", &format!("project-{pid}"))
                    .text_with(move || with_project(&name_pid, |p| p.name.clone()).unwrap_or_default()),
            )
            .child(
                E::new("p")
                    .class("mono path")
                    .bind_attr_with("title", move || with_project(&title_pid, |p| p.path.clone()))
                    .text_with(move || with_project(&path_pid, |p| p.path.clone()).unwrap_or_default()),
            ),
    )
    .child(tools);

    let setup_pid = pid.clone();
    let setup_open = open.clone();

    let count_pid = pid.clone();
    let demos_key_pid = pid.clone();
    let demos = E::new("section")
        .class("project-demos")
        .attr("aria-labelledby", &format!("demos-{pid}"))
        .child(
            E::new("h2")
                .attr("id", &format!("demos-{pid}"))
                .text("Demos ")
                .child(
                    E::new("span")
                        .class("count-chip")
                        .text_with(move || demos_of(&count_pid).len().to_string()),
                ),
        )
        .region(
            move || demos_of(&demos_key_pid),
            |demos: &Vec<DemoSummary>| vec![demo_board(demos.clone())],
        );

    let is_git = with_project(&pid, |p| p.is_git).unwrap_or(false);
    let can_plan_pid = pid.clone();
    let can_plan: Rc<dyn Fn() -> bool> =
        Rc::new(move || with_project(&can_plan_pid, |p| p.config.is_some()).unwrap_or(false));

    E::new("article")
        .class("workspace-project")
        .attr("aria-labelledby", &format!("project-{pid}"))
        .child(head)
        .region(
            move || setup_of(&setup_pid),
            move |setup: &Setup| setup_banner(setup, setup_open.clone()),
        )
        .child(demos)
        .child(new_demo(pid, is_git, can_plan))
}
