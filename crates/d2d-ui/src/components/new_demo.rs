//! Port of `packages/studio/src/components/NewDemo.tsx`: the one place a Demo starts, with the source as a tab:
//! commits, a Brief, a browser window the author shows it in, a recording or test to import, or nothing (Blank). Pull request is shown, off, so M3 has its slot. Commits lead when the
//! project is a git repository.

use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, HtmlElement, KeyboardEvent};

use d2d_api::body::{ImportFile, ImportPreview};
use wasm_bindgen_futures::JsFuture;

use crate::api::client;
use crate::components::change_list::commits_panel;
use crate::dom::{self, E};
use crate::router::demo_href;
use crate::rt::Signal;
use crate::ui::icons::{icon, Icon};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Commits,
    Brief,
    /// Teach in a browser window: the author shows it once and the Studio writes the Steps.
    Show,
    /// A Chrome Recorder export, a Playwright test or a Cypress test.
    Import,
    Blank,
    /// Off until M3: rendered as a disabled tab and never selected.
    Pr,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Commits, Tab::Brief, Tab::Show, Tab::Import, Tab::Blank, Tab::Pr];

    fn key(self) -> &'static str {
        match self {
            Tab::Commits => "commits",
            Tab::Brief => "brief",
            Tab::Show => "show",
            Tab::Import => "import",
            Tab::Blank => "blank",
            Tab::Pr => "pr",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Commits => "From commits",
            Tab::Brief => "From a Brief",
            Tab::Show => "Show it in a browser",
            Tab::Import => "Import",
            Tab::Blank => "Blank",
            Tab::Pr => "Pull request",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Commits => Icon::GitCommitHorizontal,
            Tab::Brief => Icon::NotebookPen,
            Tab::Show => Icon::MonitorPlay,
            Tab::Import => Icon::Download,
            Tab::Blank => Icon::SquarePen,
            Tab::Pr => Icon::GitPullRequest,
        }
    }

    fn disabled(self, is_git: bool) -> bool {
        match self {
            Tab::Commits => !is_git,
            Tab::Brief | Tab::Show | Tab::Import | Tab::Blank => false,
            Tab::Pr => true,
        }
    }
}

fn tab_id(pid: &str, t: Tab) -> String {
    format!("new-{pid}-tab-{}", t.key())
}

/// The New Demo sheet. `is_git` picks the first tab; `can_plan` reads whether the config is set up.
pub fn new_demo(pid: String, is_git: bool, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let tab = Signal::new(if is_git { Tab::Commits } else { Tab::Brief });
    let tablist = E::new("div")
        .class("tabs")
        .attr("role", "tablist")
        .attr("aria-label", "Plan the Demo from")
        .children(Tab::ALL.into_iter().map(|t| tab_button(t, &pid, is_git, tab.clone())));
    let head = E::new("header")
        .class("new-demo-head")
        .child(
            E::new("h2")
                .attr("id", &format!("new-{pid}"))
                .text("New Demo"),
        )
        .child(tablist);

    let panel_pid = pid.clone();
    E::new("section")
        .class("new-demo")
        .attr("aria-labelledby", &format!("new-{pid}"))
        .child(head)
        .region(
            move || tab.get(),
            move |t: &Tab| vec![panel(*t, &panel_pid, can_plan.clone())],
        )
}

fn tab_button(t: Tab, pid: &str, is_git: bool, tab: Signal<Tab>) -> E {
    let disabled = t.disabled(is_git);
    let id = tab_id(pid, t);
    let selected = tab.clone();
    let key_tab = tab.clone();
    let key_pid = pid.to_owned();
    let mut b = E::new("button")
        .class("tab")
        .attr("type", "button")
        .attr("role", "tab")
        .attr("id", &id)
        .flag("disabled", disabled)
        .bind_attr_with("aria-selected", move || {
            Some(if selected.get() == t { "true" } else { "false" }.to_owned())
        })
        .bind_attr_with("tabindex", {
            let tab = tab.clone();
            move || Some(if tab.get() == t { "0" } else { "-1" }.to_owned())
        })
        .child(icon(t.icon(), 16))
        .text(&format!(" {}", t.label()));
    if t == Tab::Pr {
        b = b.attr("title", "Coming in M3");
    }
    if !disabled {
        b = b
            .on_click(move || key_tab.set(t))
            .on("keydown", move |ev| on_tab_key(ev, &key_pid, is_git, t, &tab));
    }
    b
}

/// Arrow keys, Home and End move between the enabled tabs, selecting and focusing the new one.
fn on_tab_key(ev: Event, pid: &str, is_git: bool, cur: Tab, tab: &Signal<Tab>) {
    let Some(k) = ev.dyn_ref::<KeyboardEvent>() else { return };
    let enabled: Vec<Tab> = Tab::ALL.into_iter().filter(|t| !t.disabled(is_git)).collect();
    let Some(at) = enabled.iter().position(|t| *t == cur) else { return };
    let n = enabled.len();
    let next = match k.key().as_str() {
        "ArrowRight" => enabled.get((at + 1) % n).copied(),
        "ArrowLeft" => enabled.get((at + n - 1) % n).copied(),
        "Home" => enabled.first().copied(),
        "End" => enabled.last().copied(),
        _ => None,
    };
    let Some(next) = next else { return };
    ev.prevent_default();
    tab.set(next);
    if let Some(el) = dom::by_id(&tab_id(pid, next)).and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.focus();
    }
}

fn panel(t: Tab, pid: &str, can_plan: Rc<dyn Fn() -> bool>) -> E {
    match t {
        Tab::Commits => commits_panel(pid.to_owned(), can_plan).attr("role", "tabpanel").attr(
            "aria-labelledby",
            &tab_id(pid, t),
        ),
        Tab::Brief => tab_panel(pid, t, brief_form(pid.to_owned(), can_plan)),
        Tab::Show => tab_panel(pid, t, show_form(pid.to_owned(), can_plan)),
        Tab::Import => tab_panel(pid, t, import_form(pid.to_owned(), can_plan)),
        Tab::Blank => tab_panel(pid, t, blank_form(pid.to_owned(), can_plan)),
        // Disabled until M3, so it is never the selected tab.
        Tab::Pr => E::new("div").class("new-demo-panel"),
    }
}

fn tab_panel(pid: &str, t: Tab, form: E) -> E {
    E::new("div")
        .class("new-demo-panel")
        .attr("role", "tabpanel")
        .attr("aria-labelledby", &tab_id(pid, t))
        .child(form)
}

fn error_banner(message: &str) -> E {
    E::new("div")
        .class("empty error")
        .attr("role", "alert")
        .text(message)
}

fn navigate(hash: &str) {
    if let Some(w) = dom::window() {
        let _ = w.location().set_hash(hash);
    }
}

/// A Demo planned from a Brief: what to show, in the author's words, and the Target App as it is now.
fn brief_form(pid: String, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let brief = Signal::new(String::new());
    let busy = Signal::new(false);
    let error: Signal<Option<String>> = Signal::new(None);

    let submit_pid = pid.clone();
    let (s_brief, s_busy, s_error) = (brief.clone(), busy.clone(), error.clone());
    let disabled_brief = brief.clone();
    let disabled_busy = busy.clone();
    let text_busy = busy.clone();
    let can = can_plan.clone();

    let textarea = E::new("textarea")
        .class("textarea")
        .attr("rows", "4")
        .attr(
            "placeholder",
            "e.g. Sign in, add a task called “Ship the launch post”, then mark it done",
        )
        .bind_value(brief.clone());

    let foot = E::new("div")
        .class("compose-foot")
        .child(
            E::new("p")
                .class("muted meta")
                .text("The planner reads the Target App as it is now, the start page and the pages it links to, and writes the Steps. No commits needed."),
        )
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "submit")
                .bind_flag("disabled", move || {
                    disabled_busy.get()
                        || !can()
                        || disabled_brief.with(|b| b.trim().is_empty())
                })
                .child(icon(Icon::Plus, 16))
                .text_with(move || if text_busy.get() { " Planning…" } else { " Plan Demo" }.to_owned()),
        );

    E::new("form")
        .class("compose")
        .on_submit(move || {
            let text = s_brief.with_untracked(|b| b.trim().to_owned());
            s_busy.set(true);
            s_error.set(None);
            let (pid, busy, error) = (submit_pid.clone(), s_busy.clone(), s_error.clone());
            spawn_local(async move {
                match client::plan_brief(&pid, &text).await {
                    Ok(demo) => navigate(&demo_href(&demo.id)),
                    Err(f) => {
                        error.set(Some(f.message));
                        busy.set(false);
                    }
                }
            });
        })
        .child(
            E::new("label")
                .class("field")
                .child(
                    E::new("span")
                        .class("field-label")
                        .text("What should the Demo show?"),
                )
                .child(textarea),
        )
        .child(foot)
        .region(move || error.get(), |e: &Option<String>| {
            e.iter().map(|m| error_banner(m)).collect()
        })
}

/// A Demo written by hand on the Live Page: a title, no Change, no planner.
fn blank_form(pid: String, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let title = Signal::new(String::new());
    let busy = Signal::new(false);
    let error: Signal<Option<String>> = Signal::new(None);

    let submit_pid = pid.clone();
    let (s_title, s_busy, s_error) = (title.clone(), busy.clone(), error.clone());
    let disabled_title = title.clone();
    let disabled_busy = busy.clone();
    let text_busy = busy.clone();
    let can = can_plan.clone();

    let input = E::new("input")
        .class("input")
        .attr("placeholder", "e.g. Exporting a report")
        .bind_value(title.clone());

    let foot = E::new("div")
        .class("compose-foot")
        .child(
            E::new("p")
                .class("muted meta")
                .text("Show it once on the Live Page and the Studio writes the Steps. No commits or planner needed."),
        )
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "submit")
                .bind_flag("disabled", move || {
                    disabled_busy.get()
                        || !can()
                        || disabled_title.with(|t| t.trim().is_empty())
                })
                .child(icon(Icon::Plus, 16))
                .text_with(move || if text_busy.get() { " Creating…" } else { " Create Demo" }.to_owned()),
        );

    E::new("form")
        .class("compose")
        .on_submit(move || {
            let text = s_title.with_untracked(|t| t.trim().to_owned());
            s_busy.set(true);
            s_error.set(None);
            let (pid, busy, error) = (submit_pid.clone(), s_busy.clone(), s_error.clone());
            spawn_local(async move {
                match client::create_blank_demo(&pid, &text).await {
                    Ok(demo) => navigate(&demo_href(&demo.id)),
                    Err(f) => {
                        error.set(Some(f.message));
                        busy.set(false);
                    }
                }
            });
        })
        .child(
            E::new("label")
                .class("field")
                .child(E::new("span").class("field-label").text("Title"))
                .child(input),
        )
        .child(foot)
        .region(move || error.get(), |e: &Option<String>| {
            e.iter().map(|m| error_banner(m)).collect()
        })
}

/// Where a window the author is showing a Demo in stands.
#[derive(Clone, PartialEq)]
enum Showing {
    /// Nothing open: the form.
    No,
    Opening,
    /// The window is open and watched. `actions` and `step` are what it has seen so far.
    Watching { id: String, actions: u32, step: u32 },
    /// The window closed; the Plan is being written (and, after a Talk-through, the words written down).
    Writing,
    /// The Demo exists. `notes` is what the author should know about it.
    Made { href: String, notes: Vec<String> },
}

/// Resolves after `ms`.
async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(w) = dom::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = JsFuture::from(promise).await;
}

/// Makes what was taught in window `id` a Demo, unless something else already ended that window.
async fn finish_showing(id: String, state: Signal<Showing>, error: Signal<Option<String>>) {
    if !state.with_untracked(|s| matches!(s, Showing::Watching { id: now, .. } if *now == id)) {
        return;
    }
    state.set(Showing::Writing);
    match client::finish_teach(&id).await {
        Ok(done) => state.set(Showing::Made { href: demo_href(&done.demo.id), notes: done.notes }),
        Err(f) => {
            error.set(Some(f.message));
            state.set(Showing::No);
        }
    }
}

/// A Demo the author shows once in a real browser window: the Studio watches, writes the Steps, and films them
/// cleanly later. With a Talk-through, what the author says becomes the Narration.
fn show_form(pid: String, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let title = Signal::new(String::new());
    let start_path = Signal::new("/".to_owned());
    let talk = Signal::new(false);
    let state = Signal::new(Showing::No);
    let error: Signal<Option<String>> = Signal::new(None);

    let form = {
        let (title, start_path, talk, state, error, pid, can) =
            (title.clone(), start_path.clone(), talk.clone(), state.clone(), error.clone(), pid.clone(), can_plan.clone());
        move |opening: bool| show_fields(&pid, &title, &start_path, &talk, &state, &error, can.clone(), opening)
    };
    let view_state = state.clone();
    let view_error = error.clone();
    E::new("div")
        .class("compose")
        .region(
            move || state.get(),
            move |s: &Showing| match s {
                Showing::No => vec![form(false)],
                Showing::Opening => vec![form(true)],
                Showing::Watching { id, actions, step } => vec![watching_card(id, *actions, *step, &view_state, &view_error)],
                Showing::Writing => vec![E::new("div").class("empty").attr("role", "status").text("Writing the Plan…")],
                Showing::Made { href, notes } => vec![made_card(href, notes)],
            },
        )
        .region(move || error.get(), |e: &Option<String>| e.iter().map(|m| error_banner(m)).collect())
}

#[allow(clippy::too_many_arguments)]
fn show_fields(
    pid: &str,
    title: &Signal<String>,
    start_path: &Signal<String>,
    talk: &Signal<bool>,
    state: &Signal<Showing>,
    error: &Signal<Option<String>>,
    can_plan: Rc<dyn Fn() -> bool>,
    opening: bool,
) -> E {
    let disabled_title = title.clone();
    let (s_pid, s_title, s_path, s_talk, s_state, s_error) =
        (pid.to_owned(), title.clone(), start_path.clone(), talk.clone(), state.clone(), error.clone());
    let fields = E::new("div")
        .class("compose-foot")
        .child(
            E::new("label")
                .class("field grow")
                .child(E::new("span").class("field-label").text("Title"))
                .child(E::new("input").class("input").attr("placeholder", "e.g. Exporting a report").bind_value(title.clone())),
        )
        .child(
            E::new("label")
                .class("field")
                .child(E::new("span").class("field-label").text("Start page"))
                .child(E::new("input").class("input").attr("placeholder", "/").bind_value(start_path.clone())),
        );
    let talk_box = E::new("label")
        .class("check")
        .child(E::new("input").attr("type", "checkbox").bind_checked(talk.clone()))
        .child(icon(Icon::Mic, 16))
        .child(E::new("span").text(
            " Talk-through: say what you are showing as you click, and your words become the Narration. Uses this computer's microphone.",
        ));
    let foot = E::new("div")
        .class("compose-foot")
        .child(E::new("p").class("muted meta").text(
            "A browser window opens on the Target App. Show the Demo there once; the Studio writes the Steps and films them cleanly afterwards. No planner needed.",
        ))
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "submit")
                .bind_flag("disabled", move || opening || !can_plan() || disabled_title.with(|t| t.trim().is_empty()))
                .child(icon(Icon::MonitorPlay, 16))
                .text(if opening { " Opening…" } else { " Open the browser window" }),
        );
    E::new("form")
        .class("compose")
        .on_submit(move || {
            let (title, path, talk) =
                (s_title.with_untracked(|t| t.trim().to_owned()), s_path.get_untracked(), s_talk.get_untracked());
            s_state.set(Showing::Opening);
            s_error.set(None);
            let (pid, state, error) = (s_pid.clone(), s_state.clone(), s_error.clone());
            spawn_local(async move {
                let id = match client::start_teach(&pid, &title, &path, talk).await {
                    Ok(started) => started.teach_id,
                    Err(f) => {
                        error.set(Some(f.message));
                        state.set(Showing::No);
                        return;
                    }
                };
                state.set(Showing::Watching { id: id.clone(), actions: 0, step: 1 });
                // Follow the window until the author presses Done, in the page or here, or gives up.
                loop {
                    sleep(700).await;
                    if !state.with_untracked(|s| matches!(s, Showing::Watching { id: now, .. } if *now == id)) {
                        return;
                    }
                    match client::teach_status(&id).await {
                        Ok(st) if st.done => break,
                        Ok(st) => state.set_if_changed(Showing::Watching { id: id.clone(), actions: st.actions, step: st.step }),
                        // The window is gone on the server (the Studio restarted): nothing left to follow.
                        Err(f) if f.status == Some(404) => {
                            state.set(Showing::No);
                            return;
                        }
                        Err(_) => {}
                    }
                }
                finish_showing(id, state, error).await;
            });
        })
        .child(fields)
        .child(talk_box)
        .child(foot)
}

fn watching_card(id: &str, actions: u32, step: u32, state: &Signal<Showing>, error: &Signal<Option<String>>) -> E {
    let seen = format!("Step {step} · {actions} {}", if actions == 1 { "Action" } else { "Actions" });
    let (done_id, done_state, done_error) = (id.to_owned(), state.clone(), error.clone());
    let (cancel_id, cancel_state) = (id.to_owned(), state.clone());
    E::new("div")
        .class("empty")
        .attr("role", "status")
        .child(E::new("p").child(E::new("strong").text("The Studio is watching the browser window. ")).text(&seen))
        .child(E::new("p").class("muted meta").text(
            "Show the Demo there the way a viewer should see it. Press New Step in the page when you move on to the next thing (in a Talk-through, just say it), and Done when you have finished.",
        ))
        .child(
            E::new("div")
                .class("compose-foot")
                .child(
                    E::new("button")
                        .class("btn")
                        .attr("type", "button")
                        .text("Cancel")
                        .on_click(move || {
                            cancel_state.set(Showing::No);
                            let id = cancel_id.clone();
                            spawn_local(async move {
                                let _ = client::cancel_teach(&id).await;
                            });
                        }),
                )
                .child(
                    E::new("button")
                        .class("btn primary")
                        .attr("type", "button")
                        .child(icon(Icon::Check, 16))
                        .text(" Done")
                        .on_click(move || {
                            spawn_local(finish_showing(done_id.clone(), done_state.clone(), done_error.clone()));
                        }),
                ),
        )
}

fn made_card(href: &str, notes: &[String]) -> E {
    E::new("div")
        .class("empty")
        .attr("role", "status")
        .child(E::new("p").child(E::new("strong").text("The Demo is written.")))
        .child(E::new("ul").class("muted meta").children(notes.iter().map(|n| E::new("li").text(n))))
        .child(
            E::new("div").class("compose-foot").child(E::new("span")).child(
                E::new("a").class("btn primary").attr("href", href).child(icon(Icon::ArrowRight, 16)).text(" Open the Demo"),
            ),
        )
}

/// A Demo read from a recording or a test the author already has.
fn import_form(pid: String, can_plan: Rc<dyn Fn() -> bool>) -> E {
    let file: Signal<Option<ImportFile>> = Signal::new(None);
    let preview: Signal<Option<ImportPreview>> = Signal::new(None);
    let busy = Signal::new(false);
    let error: Signal<Option<String>> = Signal::new(None);

    let input = E::new("input")
        .class("input")
        .attr("type", "file")
        .attr("accept", ".json,.js,.jsx,.ts,.tsx,.mjs,.cjs,application/json,text/javascript,text/plain");
    let input_el = input.el().clone();
    let (c_pid, c_file, c_preview, c_error) = (pid.clone(), file.clone(), preview.clone(), error.clone());
    let input = input.on("change", move |_| {
        let chosen = input_el.dyn_ref::<web_sys::HtmlInputElement>().and_then(|i| i.files()).and_then(|l| l.get(0));
        c_file.set(None);
        c_preview.set(None);
        c_error.set(None);
        let Some(chosen) = chosen else { return };
        let (pid, file, preview, error) = (c_pid.clone(), c_file.clone(), c_preview.clone(), c_error.clone());
        spawn_local(async move {
            let text = JsFuture::from(chosen.text()).await.ok().and_then(|t| t.as_string());
            let Some(text) = text else {
                error.set(Some("That file could not be read as text.".to_owned()));
                return;
            };
            let picked = ImportFile { name: chosen.name(), text };
            match client::import_preview(&pid, &picked).await {
                Ok(p) => {
                    preview.set(Some(p));
                    file.set(Some(picked));
                }
                Err(f) => error.set(Some(f.message)),
            }
        });
    });

    let (d_busy, d_file, t_busy) = (busy.clone(), file.clone(), busy.clone());
    let foot = E::new("div")
        .class("compose-foot")
        .child(E::new("p").class("muted meta").text(
            "A Chrome DevTools Recorder export (.json), a Playwright test or a Cypress test. Clicks, typing and checks become Steps; nothing is run. No planner needed.",
        ))
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "submit")
                .bind_flag("disabled", move || d_busy.get() || !can_plan() || d_file.with(Option::is_none))
                .child(icon(Icon::Plus, 16))
                .text_with(move || if t_busy.get() { " Creating…" } else { " Create Demo" }.to_owned()),
        );

    let (s_pid, s_file, s_busy, s_error) = (pid, file, busy, error.clone());
    E::new("form")
        .class("compose")
        .on_submit(move || {
            let Some(picked) = s_file.get_untracked() else { return };
            s_busy.set(true);
            s_error.set(None);
            let (pid, busy, error) = (s_pid.clone(), s_busy.clone(), s_error.clone());
            spawn_local(async move {
                match client::import_demo(&pid, &picked).await {
                    Ok(demo) => navigate(&demo_href(&demo.id)),
                    Err(f) => {
                        error.set(Some(f.message));
                        busy.set(false);
                    }
                }
            });
        })
        .child(
            E::new("label")
                .class("field")
                .child(E::new("span").class("field-label").text("Recording or test file"))
                .child(input),
        )
        .region(move || preview.get(), |p: &Option<ImportPreview>| p.iter().map(preview_card).collect())
        .child(foot)
        .region(move || error.get(), |e: &Option<String>| e.iter().map(|m| error_banner(m)).collect())
}

fn preview_card(p: &ImportPreview) -> E {
    let steps = format!("{} {}", p.steps, if p.steps == 1 { "Step" } else { "Steps" });
    let mut card = E::new("div")
        .class("empty")
        .attr("role", "status")
        .child(E::new("p").child(E::new("strong").text(&p.title)))
        .child(E::new("p").text(&format!("Read as a {}: {steps}.", p.source)));
    if !p.notes.is_empty() {
        card = card.child(E::new("ul").class("muted meta").children(p.notes.iter().map(|n| E::new("li").text(n))));
    }
    card
}
