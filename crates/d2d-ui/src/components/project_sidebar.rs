//! Port of `ProjectSidebar.tsx`: every project, and the Demos of the project the route is in. Collapsible;
//! the open state is remembered, and starts open only on wide screens.

use d2d_api::{DemoState, ProjectSummary};

use crate::api::store;
use crate::components::badge_class;
use crate::dom::{media_matches, E};
use crate::format::{demo_state_label, state_tone, Tone};
use crate::router::{demo_href, project_href, route, Route};
use crate::support::stored::Flag;
use crate::ui::icons::{icon, Icon};

const OPEN_KEY: &str = "diff2demo.sidebar.open";
/// Below this width the sidebar starts collapsed so it does not cover the workspace.
const WIDE_QUERY: &str = "(min-width: 900px)";

#[derive(Clone, Debug, PartialEq)]
pub struct DemoRow {
    pub id: String,
    pub title: String,
    pub steps: u32,
    pub state: DemoState,
    /// The Demo the route is showing.
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub count: usize,
    /// The project's page is the one showing (its Projects route, not a Demo inside it).
    pub current_page: bool,
    /// Listed only for the current project, so the sidebar stays short.
    pub demos: Vec<DemoRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SidebarView {
    Error(String),
    Loading,
    Empty,
    Projects(Vec<ProjectRow>),
}

/// The project the route is in: the one holding the shown Demo, else the one the Projects route names,
/// else the first. Index 0 when nothing matches.
fn current_project(projects: &[ProjectSummary], route: &Route) -> usize {
    let found = match route {
        Route::Demo { demo_id } => projects
            .iter()
            .position(|p| p.demos.iter().any(|d| &d.id == demo_id)),
        Route::Projects { project_id } => project_id
            .as_ref()
            .and_then(|pid| projects.iter().position(|p| &p.id == pid)),
    };
    found.unwrap_or(0)
}

/// Pure: the sidebar's content for a store snapshot and a route. Host-tested.
pub fn sidebar_view(
    error: Option<&str>,
    projects: Option<&[ProjectSummary]>,
    route: &Route,
) -> SidebarView {
    if let Some(msg) = error {
        return SidebarView::Error(msg.to_owned());
    }
    let Some(projects) = projects else {
        return SidebarView::Loading;
    };
    if projects.is_empty() {
        return SidebarView::Empty;
    }
    let current = current_project(projects, route);
    let showing_demo = matches!(route, Route::Demo { .. });
    let rows = projects
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let is_current = i == current;
            let demos = if is_current {
                p.demos
                    .iter()
                    .map(|d| DemoRow {
                        id: d.id.clone(),
                        title: d.title.clone(),
                        steps: d.steps,
                        state: d.state,
                        active: matches!(route, Route::Demo { demo_id } if *demo_id == d.id),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            ProjectRow {
                id: p.id.clone(),
                name: p.name.clone(),
                count: p.demos.len(),
                current_page: is_current && !showing_demo,
                demos,
            }
        })
        .collect();
    SidebarView::Projects(rows)
}

pub fn project_sidebar() -> E {
    let open = Flag::new(OPEN_KEY, || media_matches(WIDE_QUERY));
    let body_open = open.clone();
    let title_open = open.clone();
    let toggle = open.clone();
    let expanded = open.clone();
    let label = open.clone();

    let head = E::new("div")
        .class("sidebar-head")
        .child(
            E::new("button")
                .class("icon-btn")
                .attr("type", "button")
                .attr("aria-controls", "sidebar-body")
                .bind_attr_with("aria-expanded", move || Some(expanded.get().to_string()))
                .bind_attr_with("aria-label", move || {
                    Some(if label.get() { "Collapse sidebar" } else { "Expand sidebar" }.to_owned())
                })
                .child(icon(Icon::PanelLeft, 16))
                .on_click(move || toggle.set(!toggle.get())),
        )
        .region(
            move || title_open.get(),
            |open: &bool| {
                if *open {
                    vec![E::new("h2").class("sidebar-title").text("Projects")]
                } else {
                    Vec::new()
                }
            },
        );

    let body = E::new("div")
        .attr("id", "sidebar-body")
        .bind_attr_with("hidden", move || (!body_open.get()).then(String::new))
        .region(view_key, |v: &SidebarView| view_body(v));

    let class_open = open;
    E::new("aside")
        .attr("aria-label", "Projects and Demos")
        .bind_attr_with("class", move || {
            Some(if class_open.get() { "sidebar open" } else { "sidebar" }.to_owned())
        })
        .child(head)
        .child(body)
}

/// Re-derives the view from the store and route. Reading the route and the store subscribes the region.
fn view_key() -> SidebarView {
    let current = route();
    store::with_state(|s| {
        sidebar_view(
            s.projects_error.as_ref().map(|f| f.message.as_str()),
            s.projects.as_deref(),
            &current,
        )
    })
}

fn view_body(v: &SidebarView) -> Vec<E> {
    match v {
        SidebarView::Error(msg) => vec![E::new("p").class("error-text").attr("role", "alert").text(msg)],
        SidebarView::Loading => vec![E::new("div")
            .class("skeleton")
            .attr("aria-label", "Loading projects")],
        SidebarView::Empty => vec![E::new("p").class("muted meta").text("No projects yet.")],
        SidebarView::Projects(rows) => vec![E::new("ul")
            .class("sidebar-projects")
            .children(rows.iter().map(project_item))],
    }
}

fn project_item(p: &ProjectRow) -> E {
    let link = E::new("a")
        .class("sidebar-project")
        .attr("href", &project_href(&p.id))
        .current(p.current_page)
        .child(E::new("span").class("sidebar-project-name").text(&p.name))
        .child(E::new("span").class("count-chip").text(&p.count.to_string()));
    let mut item = E::new("li").child(link);
    if !p.demos.is_empty() {
        item = item.child(
            E::new("ul")
                .class("sidebar-demos")
                .children(p.demos.iter().map(demo_item)),
        );
    }
    item
}

fn demo_item(d: &DemoRow) -> E {
    // A rendered Demo gets the "done" tone; the others use their state's tone.
    let tone = if d.state == DemoState::Rendered {
        "done"
    } else {
        state_tone(d.state).map_or("", Tone::as_str)
    };
    let steps = if d.steps == 1 { "1 Step".to_owned() } else { format!("{} Steps", d.steps) };
    E::new("li").child(
        E::new("a")
            .class("sidebar-demo")
            .attr("href", &demo_href(&d.id))
            .attr("title", &d.title)
            .current(d.active)
            .child(E::new("span").class("demo-title").text(&d.title))
            .child(
                E::new("span")
                    .class("sidebar-demo-meta")
                    .child(E::new("span").class("muted meta").text(&steps))
                    .child(
                        E::new("span")
                            .class(&badge_class(tone))
                            .text(demo_state_label(d.state)),
                    ),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str, demos: &[(&str, &str)]) -> ProjectSummary {
        let demos: Vec<serde_json::Value> = demos
            .iter()
            .map(|(did, title)| {
                serde_json::json!({
                    "id": did,
                    "projectId": id,
                    "title": title,
                    "state": "recorded",
                    "updatedAt": "2026-01-01T00:00:00Z",
                    "steps": 3,
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "id": id,
            "name": format!("project {id}"),
            "path": "/tmp/x",
            "isGit": true,
            "config": null,
            "demos": demos,
        }))
        .expect("the fixture matches the wire shape")
    }

    fn projects() -> Vec<ProjectSummary> {
        vec![
            project("p1", &[("d1", "First")]),
            project("p2", &[("d2", "Second"), ("d3", "Third")]),
        ]
    }

    #[test]
    fn loading_empty_and_error_states() {
        let route = Route::Projects { project_id: None };
        assert_eq!(sidebar_view(None, None, &route), SidebarView::Loading);
        assert_eq!(sidebar_view(None, Some(&[]), &route), SidebarView::Empty);
        assert_eq!(
            sidebar_view(Some("down"), None, &route),
            SidebarView::Error("down".to_owned())
        );
    }

    #[test]
    fn demos_are_listed_only_for_the_project_the_demo_route_is_in() {
        let list = projects();
        let route = Route::Demo { demo_id: "d3".to_owned() };
        let SidebarView::Projects(rows) = sidebar_view(None, Some(&list), &route) else {
            panic!("expected project rows");
        };
        assert_eq!(rows[0].demos.len(), 0);
        assert_eq!(rows[1].demos.len(), 2);
        assert!(rows[1].demos[1].active);
        assert!(!rows[1].demos[0].active);
        assert!(!rows[0].current_page && !rows[1].current_page, "a Demo route is not a project page");
        assert_eq!(rows[1].count, 2);
    }

    #[test]
    fn projects_route_marks_its_project_and_falls_back_to_the_first() {
        let list = projects();
        let route = Route::Projects { project_id: Some("p2".to_owned()) };
        let SidebarView::Projects(rows) = sidebar_view(None, Some(&list), &route) else {
            panic!("expected project rows");
        };
        assert!(!rows[0].current_page);
        assert!(rows[1].current_page);
        assert_eq!(rows[1].demos.len(), 2);

        let unknown = Route::Projects { project_id: Some("nope".to_owned()) };
        let SidebarView::Projects(rows) = sidebar_view(None, Some(&list), &unknown) else {
            panic!("expected project rows");
        };
        assert!(rows[0].current_page);
        assert_eq!(rows[0].demos.len(), 1);
    }
}
