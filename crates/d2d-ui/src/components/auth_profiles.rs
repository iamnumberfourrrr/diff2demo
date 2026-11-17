//! Port of `packages/studio/src/components/AuthProfiles.tsx`: the saved sign-ins kept on this machine, with a
//! folded form that opens a browser to sign in, then a Finish step that saves the session.
//!
//! The list and its error belong to the screen, as the TS props do; this component owns only the form. The
//! form stays folded behind "New" unless asked for, and opens by itself when there are no profiles yet.

use std::rc::Rc;

use d2d_api::AuthProfileInfo;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;

use crate::api::client::{self, Failure};
use crate::dom::{now_ms, E};
use crate::format::ago;
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

/// A sign-in whose browser window is open and waiting for the user to press Finish.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    login_id: String,
    name: String,
    url: String,
}

struct Ctx {
    profiles: Signal<Option<Vec<AuthProfileInfo>>>,
    error: Signal<Option<String>>,
    on_changed: Rc<dyn Fn()>,
    form_open: Signal<bool>,
    name: Signal<String>,
    url: Signal<String>,
    pending: Signal<Option<Pending>>,
    busy: Signal<bool>,
    failure: Signal<Option<Failure>>,
}

/// The Auth Profiles column. `profiles` is `None` while loading; `on_changed` runs after a sign-in is saved so
/// the screen reloads the list.
pub fn auth_profiles(
    profiles: Signal<Option<Vec<AuthProfileInfo>>>,
    error: Signal<Option<String>>,
    on_changed: impl Fn() + 'static,
) -> E {
    let c = Rc::new(Ctx {
        profiles,
        error,
        on_changed: Rc::new(on_changed),
        form_open: Signal::new(false),
        name: Signal::new(String::new()),
        url: Signal::new(String::new()),
        pending: Signal::new(None),
        busy: Signal::new(false),
        failure: Signal::new(None),
    });

    let header_c = c.clone();
    let error_c = c.clone();
    let list_c = c.clone();
    let panel_c = c.clone();
    let failure_c = c.clone();
    E::new("section")
        .class("side-section")
        .attr("aria-labelledby", "auth-title")
        .child(
            E::new("div")
                .class("side-stack")
                .child(
                    E::new("header").class("side-title").child(E::new("h2").attr("id", "auth-title").text("Auth Profiles")).region(
                        {
                            let c = header_c.clone();
                            move || (none_saved(&c.profiles.get()), c.pending.get().is_some())
                        },
                        {
                            let c = header_c.clone();
                            move |(none, pending)| {
                                if *none || *pending {
                                    Vec::new()
                                } else {
                                    vec![new_trigger(&c)]
                                }
                            }
                        },
                    ),
                )
                .child(
                    E::new("p")
                        .class("muted meta")
                        .text("Saved sign-ins, kept on this machine. A Project picks one in its settings."),
                )
                .region(move || error_c.error.get(), |error| match error {
                    Some(message) => vec![E::new("div")
                        .class("empty error")
                        .attr("role", "alert")
                        .text(message)],
                    None => Vec::new(),
                })
                .region(
                    move || (list_c.profiles.get(), list_c.error.get().is_some()),
                    |(profiles, has_error)| profile_list(profiles, *has_error),
                )
                .region(
                    {
                        let c = panel_c.clone();
                        move || (open_now(&c), c.pending.get())
                    },
                    {
                        let c = panel_c.clone();
                        move |(open, pending)| {
                            if !*open {
                                return Vec::new();
                            }
                            let body = match pending {
                                Some(p) => pending_panel(&c, p),
                                None => form(&c),
                            };
                            vec![E::new("div").class("disclosure-body").child(body)]
                        }
                    },
                )
                .region(move || failure_c.failure.get(), |failure| {
                    failure.iter().map(failure_banner).collect()
                }),
        )
}

/// Whether the form is open: asked for, or needed because there are no profiles, or a sign-in is pending.
fn open_now(c: &Ctx) -> bool {
    c.form_open.get() || none_saved(&c.profiles.get()) || c.pending.get().is_some()
}

/// True once the list has loaded and is empty.
pub fn none_saved(profiles: &Option<Vec<AuthProfileInfo>>) -> bool {
    matches!(profiles, Some(list) if list.is_empty())
}

fn new_trigger(c: &Rc<Ctx>) -> E {
    let open = c.clone();
    let toggle = c.clone();
    E::new("button")
        .attr("type", "button")
        .class("btn small")
        .bind_attr_with("aria-expanded", move || Some(open_now(&open).to_string()))
        .on_click(move || toggle.form_open.set(!toggle.form_open.get()))
        .child(icon(Icon::Plus, 14))
        .text("New")
}

fn profile_list(profiles: &Option<Vec<AuthProfileInfo>>, has_error: bool) -> Vec<E> {
    match profiles {
        None if has_error => Vec::new(),
        None => vec![E::new("div")
            .class("skeleton")
            .attr("aria-label", "Loading Auth Profiles")],
        Some(list) if list.is_empty() => Vec::new(),
        Some(list) => vec![E::new("ul").class("profile-list").children(list.iter().map(profile_row))],
    }
}

fn profile_row(p: &AuthProfileInfo) -> E {
    let saved_ago = ago(js_sys::Date::parse(&p.saved_at), now_ms(), || {
        locale_text(&p.saved_at, "toLocaleDateString", &JsValue::UNDEFINED)
    });
    E::new("li")
        .child(E::new("span").class("profile-name").text(&p.name))
        .child(
            E::new("span")
                .class("muted meta")
                .attr("title", &format!("Saved {}", date_time(&p.saved_at)))
                .text(&profile_meta(&p.origins, &saved_ago)),
        )
}

/// The meta line of a profile: its origins with cookies or storage, then when it was saved.
pub fn profile_meta(origins: &[String], saved_ago: &str) -> String {
    let prefix = if origins.is_empty() {
        String::new()
    } else {
        format!("{} · ", origins.join(", "))
    };
    format!("{prefix}saved {saved_ago}")
}

fn form(c: &Rc<Ctx>) -> E {
    let (name, url, busy) = (c.name.clone(), c.url.clone(), c.busy.clone());
    let disabled = {
        let (name, url, busy) = (name.clone(), url.clone(), busy.clone());
        move || busy.get() || name.get().trim().is_empty() || url.get().trim().is_empty()
    };
    let submit = c.clone();
    let label_busy = c.busy.clone();
    E::new("form")
        .class("profile-form")
        .on_submit(move || start_sign_in(&submit))
        .child(field(
            "Profile name",
            E::new("input")
                .class("input")
                .attr("placeholder", "e.g. demo-user")
                .flag("required", true)
                .bind_value(name),
        ))
        .child(field(
            "Sign-in page URL",
            E::new("input")
                .class("input mono")
                .attr("placeholder", "http://localhost:3000/login")
                .flag("required", true)
                .bind_value(url),
        ))
        .child(
            E::new("button")
                .attr("type", "submit")
                .class("btn small")
                .bind_flag("disabled", disabled)
                .child(icon(Icon::LogIn, 14))
                .text_with(move || {
                    if label_busy.get() {
                        "Opening the browser…".to_owned()
                    } else {
                        "Open browser to sign in".to_owned()
                    }
                }),
        )
}

fn field(label: &str, input: E) -> E {
    E::new("label")
        .class("field")
        .child(E::new("span").text(label))
        .child(input)
}

fn pending_panel(c: &Rc<Ctx>, p: &Pending) -> E {
    let finish = c.clone();
    let busy = c.busy.clone();
    E::new("div")
        .class("side-pending")
        .attr("role", "status")
        .child(E::new("strong").text("A browser window is open on this machine."))
        .child(
            E::new("p")
                .text("Sign in to ")
                .child(E::new("span").class("mono").text(&p.url))
                .text(&format!(" there, then press Finish to save it as “{}”.", p.name)),
        )
        .child(
            E::new("button")
                .attr("type", "button")
                .class("btn primary small")
                .bind_flag("disabled", move || busy.get())
                .on_click(move || finish_sign_in(&finish))
                .text("Finish sign-in"),
        )
}

fn start_sign_in(c: &Rc<Ctx>) {
    let name = c.name.get().trim().to_owned();
    let url = c.url.get().trim().to_owned();
    c.busy.set(true);
    c.failure.set(None);
    let c = c.clone();
    spawn_local(async move {
        match client::start_login(&name, &url).await {
            Ok(started) => c.pending.set(Some(Pending {
                login_id: started.login_id,
                name,
                url,
            })),
            Err(f) => c.failure.set(Some(f)),
        }
        c.busy.set(false);
    });
}

fn finish_sign_in(c: &Rc<Ctx>) {
    let Some(pending) = c.pending.get() else { return };
    c.busy.set(true);
    c.failure.set(None);
    let c = c.clone();
    spawn_local(async move {
        match client::finish_login(&pending.login_id).await {
            Ok(_) => {
                c.pending.set(None);
                c.form_open.set(false);
                c.name.set(String::new());
                c.url.set(String::new());
                (c.on_changed)();
            }
            Err(f) => c.failure.set(Some(f)),
        }
        c.busy.set(false);
    });
}

/// A `div.empty.error[role=alert]` with the failure message and one line per detail.
pub fn failure_banner(f: &Failure) -> E {
    E::new("div")
        .class("empty error")
        .attr("role", "alert")
        .text(&f.message)
        .children(f.details.iter().map(|d| E::new("div").text(d)))
}

/// `Date.prototype.toLocale*` with the browser's locale (the TS code passes `undefined`).
fn locale_text(iso: &str, method: &str, options: &JsValue) -> String {
    let date = JsValue::from(js_sys::Date::new(&JsValue::from_str(iso)));
    js_sys::Reflect::get(&date, &JsValue::from_str(method))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call2(&date, &JsValue::UNDEFINED, options).ok())
        .and_then(|v| v.as_string())
        .unwrap_or_default()
}

/// `new Date(iso).toLocaleDateString()`, the fallback `ago` uses after thirty days.
pub fn locale_date(iso: &str) -> String {
    locale_text(iso, "toLocaleDateString", &JsValue::UNDEFINED)
}

/// `dateTime` of the TS format module: a medium date and a short time.
fn date_time(iso: &str) -> String {
    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&options, &JsValue::from_str("dateStyle"), &JsValue::from_str("medium"));
    let _ = js_sys::Reflect::set(&options, &JsValue::from_str("timeStyle"), &JsValue::from_str("short"));
    locale_text(iso, "toLocaleString", &options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> AuthProfileInfo {
        AuthProfileInfo {
            name: name.into(),
            saved_at: "2026-01-01T00:00:00Z".into(),
            origins: Vec::new(),
        }
    }

    #[test]
    fn none_saved_is_only_an_empty_loaded_list() {
        assert!(none_saved(&Some(Vec::new())));
        assert!(!none_saved(&None));
        assert!(!none_saved(&Some(vec![profile("a")])));
    }

    #[test]
    fn profile_meta_lists_origins_before_the_save_time() {
        assert_eq!(profile_meta(&[], "5 min ago"), "saved 5 min ago");
        assert_eq!(
            profile_meta(&["http://a".into(), "http://b".into()], "just now"),
            "http://a, http://b · saved just now"
        );
    }
}
