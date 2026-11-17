//! Port of `packages/studio/src/components/StartPoint.tsx`.

use std::future::Future;

use d2d_api::{AuthProfileInfo, DemoDetail, Plan};
use d2d_types::config::BrowserSource;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlSelectElement;

use crate::api::client::{self, Res};
use crate::api::store;
use crate::components::fields::{field, text_field};
use crate::components::step_pane::PaneCtx;
use crate::dom::E;
use crate::router::project_href;
use crate::rt::{memo, Signal};
use crate::ui::icons::{icon, Icon};

/// Select value for "the Project's Auth Profile": a colon never appears in a profile name.
const PROJECT: &str = ":project";

/// The Start Point's own state (the TS `useState`). The caller holds it, so it survives the Pane's rebuilds on each
/// snapshot change.
#[derive(Clone)]
pub struct StartState {
    profiles: Signal<Option<Vec<AuthProfileInfo>>>,
    /// The Auth Profile the list was loaded for; `None` until the first mount.
    loaded_for: Signal<Option<Option<String>>>,
    save_as: Signal<String>,
    saved: Signal<Option<String>>,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
}

impl StartState {
    pub fn new() -> Self {
        StartState {
            profiles: Signal::new(None),
            loaded_for: Signal::new(None),
            save_as: Signal::new(String::new()),
            saved: Signal::new(None),
            busy: Signal::new(false),
            error: Signal::new(None),
        }
    }
}

/// Where the Demo begins and as whom (GLOSSARY: Start Point): its start path, its Auth Profile, and a way to sign in on
/// the Live Page and keep that sign-in as an Auth Profile. Browser source and viewport belong to the Project config.
pub fn start_point(cx: &PaneCtx) -> E {
    let state = cx.state.start.clone();
    let demo = cx.demo.clone();
    let did = demo.summary.id.clone();
    let locked = cx.locked.clone();
    let project_profile = cx.project_profile.clone();

    sync_profiles(&state, demo.settings.auth_profile.clone());

    let attach = matches!(demo.settings.browser.source, BrowserSource::Attach);
    let own = demo.settings.auth_profile.clone().filter(|a| project_profile.as_deref() != Some(a.as_str()));
    let value = own.clone().unwrap_or_else(|| PROJECT.to_owned());

    let mut head = E::new("header")
        .class("start-point-head")
        .child(icon(Icon::Flag, 16))
        .child(E::new("h2").attr("id", "start-point-title").text("Start Point"));
    if !demo.start_point_set {
        head = head.child(E::new("span").class("muted").text("Set where the Demo begins, then Start."));
    }

    let banner_state = state.clone();
    let editor = cx.editor.clone();
    let plan = cx.editor.plan.clone();
    let path = text_field(
        "Start path",
        move || plan.with(|p| p.start_path.clone()),
        move |v: String| editor.edit(move |p: &Plan| Plan { start_path: v, ..p.clone() }),
        true,
        locked.clone(),
        Some("/"),
    );

    let mut root = E::new("section")
        .class(if demo.start_point_set { "start-point" } else { "start-point unset" })
        .attr("aria-labelledby", "start-point-title")
        .child(head)
        .region(move || banner_state.error.get(), |e| e.iter().map(|m| error_banner(m)).collect())
        .child(path);

    if attach {
        root = root.child(
            E::new("p")
                .class("muted")
                .text("The Live Page and filming use a tab in your own Chrome, signed in as you are there."),
        );
    } else {
        let profile_state = state.clone();
        let profile_did = did.clone();
        let profile_project = project_profile.clone();
        let profile_own = own.clone();
        let profile_value = value.clone();
        let profile_locked = locked.clone();
        root = root.region(
            {
                let key_state = state.clone();
                move || {
                    (
                        key_state.profiles.with(|p| p.as_ref().map(|l| l.iter().map(|x| x.name.clone()).collect::<Vec<String>>())),
                        key_state.error.with(Option::is_some),
                    )
                }
            },
            move |key: &(Option<Vec<String>>, bool)| {
                vec![profile_field(
                    &profile_state,
                    profile_locked.clone(),
                    profile_did.clone(),
                    profile_project.clone(),
                    profile_own.clone(),
                    profile_value.clone(),
                    key.0.clone(),
                )]
            },
        );
        root = root.child(sign_in_form(&state, locked.clone(), did.clone()));
    }

    let facts = E::new("p")
        .class("start-point-facts muted")
        .text(&format!(
            "Browser: {} · Viewport {}×{} · ",
            source_name(&demo.settings.browser.source),
            demo.viewport.width,
            demo.viewport.height
        ))
        .child(E::new("a").attr("href", &project_href(&demo.summary.project_id)).text("change in the Project settings"));
    root = root.child(facts);

    if !demo.start_point_set {
        let st = state.clone();
        let start_busy = state.busy.clone();
        root = root.child(
            E::new("button")
                .class("btn primary")
                .attr("type", "button")
                .bind_flag("disabled", move || locked.get() || start_busy.get())
                .text("Start")
                .on_click(move || start(&st, did.clone(), value.clone())),
        );
    }
    root
}

/// The Auth Profile select: "Project default", every saved profile, and the Demo's own profile when it is not saved.
/// The list is loaded asynchronously, so the select is rebuilt when it arrives (`names` is its key).
fn profile_field(
    state: &StartState,
    locked: Signal<bool>,
    did: String,
    project_profile: Option<String>,
    own: Option<String>,
    value: String,
    names: Option<Vec<String>>,
) -> E {
    let mut options = vec![(
        PROJECT.to_owned(),
        format!("Project default ({})", project_profile.as_deref().unwrap_or("nobody")),
    )];
    options.extend(names.iter().flatten().map(|n| (n.clone(), n.clone())));
    if let Some(o) = own.as_ref() {
        if !names.as_ref().is_some_and(|l| l.contains(o)) {
            options.push((o.clone(), format!("{o} (not saved)")));
        }
    }

    let st = state.clone();
    let profiles = state.profiles.clone();
    let busy = state.busy.clone();
    let select = E::new("select")
        .class("select")
        .bind_flag("disabled", move || locked.get() || busy.get() || profiles.with(Option::is_none))
        .children(options.iter().map(|(v, text)| {
            let option = E::new("option").attr("value", v).text(text);
            if *v == value {
                option.attr("selected", "")
            } else {
                option
            }
        }))
        .on("change", move |ev| {
            let picked = ev.target().and_then(|t| t.dyn_into::<HtmlSelectElement>().ok()).map(|s| s.value());
            if let Some(v) = picked {
                let profile = (v != PROJECT).then_some(v);
                let did = did.clone();
                run(&st, async move { client::set_auth_profile(&did, profile.as_deref()).await }, None);
            }
        });
    field("Signed in as", select)
}

/// Need to sign in? Do it on the Live Page, then keep it as an Auth Profile.
fn sign_in_form(state: &StartState, locked: Signal<bool>, did: String) -> E {
    let save_as = state.save_as.clone();
    let busy = state.busy.clone();
    let (l, b) = (locked.clone(), busy.clone());
    let input_off = memo(move || l.get() || b.get());

    let read = save_as.clone();
    let write = save_as.clone();
    let save_row = E::new("div")
        .class("selector-row")
        .child(text_field(
            "Save the sign-in as",
            move || read.get(),
            move |v: String| write.set(v),
            true,
            input_off,
            None,
        ))
        .child(
            E::new("button")
                .class("btn small")
                .attr("type", "submit")
                .bind_flag("disabled", {
                    let (locked, busy, save_as) = (locked.clone(), state.busy.clone(), save_as.clone());
                    move || locked.get() || busy.get() || save_as.with(|s| !valid_name(s.trim()))
                })
                .child(icon(Icon::LogIn, 16))
                .text(" Save"),
        );

    let st = state.clone();
    E::new("form")
        .class("sign-in")
        .on_submit(move || save_sign_in(&st, did.clone()))
        .child(E::new("p").class("muted").text("Need to sign in? Do it on the Live Page, then keep it:"))
        .child(save_row)
        .region(
            {
                let saved = state.saved.clone();
                move || saved.get()
            },
            |s| {
                s.iter()
                    .map(|name| {
                        E::new("p")
                            .class("muted")
                            .text(&format!("Saved as {name}; this Demo now starts signed in as {name}."))
                    })
                    .collect()
            },
        )
}

/// Sync the profile list with the Demo's Auth Profile: load on the first mount and whenever that profile changes.
fn sync_profiles(state: &StartState, auth: Option<String>) {
    let loaded = state.loaded_for.get_untracked();
    if loaded.is_none() {
        state.save_as.set(auth.clone().unwrap_or_else(|| "demo-user".to_owned()));
    }
    if loaded == Some(auth.clone()) {
        return;
    }
    state.loaded_for.set(Some(auth));
    let st = state.clone();
    spawn_local(async move {
        match client::auth_profiles().await {
            Ok(list) => st.profiles.set(Some(list)),
            Err(e) => st.error.set(Some(e.message)),
        }
    });
}

fn save_sign_in(state: &StartState, did: String) {
    let name = state.save_as.get_untracked().trim().to_owned();
    if !valid_name(&name) {
        return;
    }
    let saved = name.clone();
    run(state, async move { client::save_live_auth_profile(&did, &name).await }, Some(saved));
}

fn start(state: &StartState, did: String, value: String) {
    let profile = (value != PROJECT).then_some(value);
    run(state, async move { client::set_start_point(&did, profile.as_deref()).await }, None);
}

/// Busy while the call runs; the Demo it returns is stored, and the error is shown on failure.
fn run(state: &StartState, call: impl Future<Output = Res<DemoDetail>> + 'static, saved: Option<String>) {
    state.busy.set(true);
    state.error.set(None);
    let st = state.clone();
    spawn_local(async move {
        match call.await {
            Ok(demo) => {
                store::put_demo(demo);
                if let Some(name) = saved {
                    st.saved.set(Some(name));
                }
            }
            Err(e) => st.error.set(Some(e.message)),
        }
        st.busy.set(false);
    });
}

fn error_banner(message: &str) -> E {
    E::new("div").class("banner").attr("role", "alert").child(
        E::new("div")
            .child(E::new("strong").text("That did not work."))
            .child(E::new("p").text(message)),
    )
}

/// A profile name the Live Page can save: letters, digits, `_`, `.` and `-` (the TS `^[\w.-]+$`).
fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn source_name(source: &BrowserSource) -> &'static str {
    match source {
        BrowserSource::Launch => "launch",
        BrowserSource::Attach => "attach",
        BrowserSource::Remote => "remote",
    }
}
