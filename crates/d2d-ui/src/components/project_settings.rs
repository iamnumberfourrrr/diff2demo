//! Port of `packages/studio/src/components/ProjectSettings.tsx`: a project's config and removal, in a sheet from the
//! right edge. The sheet mounts only while open, so the config form starts fresh each time. Focus moves into the sheet
//! on open, Tab stays inside it, Escape and the backdrop close it, and closing returns focus to the trigger (ADR 0010).

use std::rc::Rc;

use d2d_api::{AuthProfileInfo, ProjectSummary};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, EventTarget, HtmlElement, KeyboardEvent, Node};

use crate::api::{client, store};
use crate::components::config_editor::config_editor;
use crate::dom::{self, E};
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

const FOCUSABLE: &str = "button:not([disabled]), input:not([disabled]), select:not([disabled]), \
    textarea:not([disabled]), a[href], [tabindex]:not([tabindex='-1'])";

/// The Settings trigger and the sheet it opens. `open` is owned by the caller, so the page can open the sheet from its
/// own "set up" prompt. `project` reads the project from the store, so its config stays current while open.
pub fn project_settings(
    pid: String,
    project: impl Fn() -> Option<ProjectSummary> + 'static,
    open: Signal<bool>,
    profiles: Signal<Option<Vec<AuthProfileInfo>>>,
) -> Vec<E> {
    let trigger = E::new("button")
        .class("btn small")
        .attr("type", "button")
        .attr("aria-haspopup", "dialog")
        .bind_attr_with("aria-expanded", {
            let open = open.clone();
            move || Some(open.get().to_string())
        })
        .on_click({
            let open = open.clone();
            move || open.set(true)
        })
        .child(icon(Icon::Settings, 16))
        .text(" Settings");
    let sheet = Sheet {
        pid: Rc::from(pid),
        project: Rc::new(project),
        open: open.clone(),
        profiles,
        trigger: trigger.el().clone(),
    };
    // The sheet is portalled in React; here it sits in an empty host that takes no layout space.
    let host = E::new("span").attr("style", "display: contents").region(
        move || open.get(),
        move |is_open| {
            if *is_open {
                sheet_parts(&sheet)
            } else {
                Vec::new()
            }
        },
    );
    vec![trigger, host]
}

#[derive(Clone)]
struct Sheet {
    pid: Rc<str>,
    project: Rc<dyn Fn() -> Option<ProjectSummary>>,
    open: Signal<bool>,
    profiles: Signal<Option<Vec<AuthProfileInfo>>>,
    trigger: Element,
}

/// Closes the sheet and returns focus to the trigger that opened it.
fn close(s: &Sheet) {
    s.open.set(false);
    focus_element(&s.trigger);
}

/// The backdrop and the dialog, built only while the sheet is open.
fn sheet_parts(s: &Sheet) -> Vec<E> {
    let Some(project) = (s.project)() else { return Vec::new() };
    let title_id = format!("settings-title-{}", s.pid);

    let backdrop = {
        let s = s.clone();
        E::new("div").class("sheet-backdrop").on_click(move || close(&s))
    };

    let root = E::new("div")
        .class("sheet")
        .attr("role", "dialog")
        .attr("aria-modal", "true")
        .attr("aria-labelledby", &title_id);
    let root_el = root.el().clone();
    let keys = s.clone();
    let key_root = root_el.clone();
    // Document-level, so Escape and Tab still reach the sheet when focus has fallen to <body>.
    if let Some(doc) = dom::document() {
        dom::listen(doc.unchecked_ref::<EventTarget>(), "keydown", move |ev| {
            let Some(key) = ev.dyn_ref::<KeyboardEvent>() else { return };
            match key.key().as_str() {
                "Escape" => close(&keys),
                "Tab" => trap_tab(&key_root, key),
                _ => {}
            }
        });
    }

    let close_button = {
        let s = s.clone();
        E::new("button")
            .class("icon-btn")
            .attr("type", "button")
            .attr("aria-label", "Close settings")
            .on_click(move || close(&s))
            .child(icon(Icon::X, 16))
    };
    let header = E::new("header").class("sheet-head").child(close_button).child(
        E::new("div")
            .child(
                E::new("h2")
                    .class("sheet-title")
                    .attr("id", &title_id)
                    .text(&format!("{} settings", project.name)),
            )
            .child(E::new("p").class("muted meta").text("Saved to diff2demo.config.json in the repository.")),
    );

    let error_project = s.project.clone();
    let config_project = s.project.clone();
    let body = E::new("div")
        .class("sheet-body")
        .region(
            move || (error_project)().and_then(|p| p.config_error),
            |err| err.as_deref().map(config_error_banner).into_iter().collect(),
        )
        .child(config_editor(
            s.pid.to_string(),
            move || (config_project)().and_then(|p| p.config),
            s.profiles.clone(),
        ))
        .child(remove_project(s.pid.clone(), project.name.clone()));

    // Focus the first control once the sheet is in the document (the microtask runs after this build attaches it).
    let focus_root = root_el;
    spawn_local(async move {
        if let Ok(Some(first)) = focus_root.query_selector(FOCUSABLE) {
            focus_element(&first);
        }
    });

    vec![backdrop, root.child(header).child(body)]
}

fn config_error_banner(message: &str) -> E {
    E::new("div").class("banner").attr("role", "alert").child(
        E::new("div")
            .child(E::new("strong").text("This project's config cannot be read."))
            .child(E::new("p").text(message)),
    )
}

/// Keeps Tab and Shift+Tab inside the dialog: focus wraps from the last control to the first and back.
fn trap_tab(root: &Element, key: &KeyboardEvent) {
    let Ok(all) = root.query_selector_all(FOCUSABLE) else { return };
    let items: Vec<Element> = (0..all.length())
        .filter_map(|i| all.item(i))
        .filter_map(|n| n.dyn_into::<Element>().ok())
        .collect();
    let (Some(first), Some(last)) = (items.first(), items.last()) else { return };
    let active = dom::document().and_then(|d| d.active_element());
    let is_active = |el: &Element| active.as_ref().is_some_and(|a| el.is_same_node(Some(a.unchecked_ref::<Node>())));

    let shift = key.shift_key();
    let inside = items.iter().any(|i| is_active(i));
    let target = if !inside {
        Some(first)
    } else if shift && is_active(first) {
        Some(last)
    } else if !shift && is_active(last) {
        Some(first)
    } else {
        None
    };
    if let Some(el) = target {
        key.prevent_default();
        focus_element(el);
    }
}

fn focus_element(el: &Element) {
    if let Some(html) = el.dyn_ref::<HtmlElement>() {
        let _ = html.focus();
    }
}

/// The danger zone: removing a project from the Studio changes nothing in the repository.
fn remove_project(pid: Rc<str>, name: String) -> E {
    let remove = Remove {
        heading: format!("remove-{pid}"),
        pid,
        name,
        confirming: Signal::new(false),
        busy: Signal::new(false),
        error: Signal::new(None),
    };
    let confirming = remove.confirming.clone();
    let error = remove.error.clone();
    let heading = remove.heading.clone();
    let (ask_me, error_key) = (remove.clone(), error.clone());
    E::new("section")
        .class("sheet-danger")
        .attr("aria-labelledby", &heading)
        .child(E::new("h3").attr("id", &heading).text("Remove from the Studio"))
        .child(E::new("p").class("muted meta").text("Nothing in the repository is changed."))
        .region(move || confirming.get(), move |on| {
            if *on {
                vec![ask_me.confirm_row()]
            } else {
                vec![ask_me.ask()]
            }
        })
        .region(move || error_key.get(), |err| {
            err.as_ref()
                .map(|m| E::new("p").class("error-text").text(m))
                .into_iter()
                .collect()
        })
}

#[derive(Clone)]
struct Remove {
    pid: Rc<str>,
    heading: String,
    name: String,
    confirming: Signal<bool>,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
}

impl Remove {
    fn ask(&self) -> E {
        let confirming = self.confirming.clone();
        E::new("button")
            .class("btn danger small")
            .attr("type", "button")
            .on_click(move || confirming.set(true))
            .child(icon(Icon::Trash2, 16))
            .text(" Remove project")
    }

    fn confirm_row(&self) -> E {
        let (me, cancel) = (self.clone(), self.clone());
        let busy = self.busy.clone();
        let busy_keep = self.busy.clone();
        E::new("div")
            .class("confirm")
            .child(
                E::new("button")
                    .class("btn danger small")
                    .attr("type", "button")
                    .bind_flag("disabled", move || busy.get())
                    .on_click(move || me.remove())
                    .child(icon(Icon::Trash2, 16))
                    .text(&format!(" Remove {}", self.name)),
            )
            .child(
                E::new("button")
                    .class("btn small")
                    .attr("type", "button")
                    .bind_flag("disabled", move || busy_keep.get())
                    .on_click(move || cancel.confirming.set(false))
                    .text("Keep"),
            )
    }

    /// Removes the project from the Studio, then drops it from the store (which unmounts this sheet).
    fn remove(&self) {
        let me = self.clone();
        self.busy.set(true);
        self.error.set(None);
        spawn_local(async move {
            match client::remove_project(&me.pid).await {
                Ok(_) => store::drop_project(&me.pid),
                Err(f) => {
                    me.error.set(Some(f.message));
                    me.busy.set(false);
                }
            }
        });
    }
}
