//! Port of `packages/studio/src/components/ConfigEditor.tsx`: the project's `diff2demo.config.json` as a form, with
//! Detect from repository and Save config. The fields edit a draft; the server's copy is adopted whenever the form
//! has no unsaved edits of its own.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use d2d_api::{AuthProfileInfo, BrowserConfig, PlannerConfig, ProjectConfigDTO, VoiceConfig};
use d2d_types::config::{BrowserSource, PlannerProviderId, Viewport, VoiceProviderId, DEFAULT_VIEWPORT};
use wasm_bindgen_futures::spawn_local;

use crate::api::client::{self, Failure};
use crate::api::store;
use crate::components::fields::{bind_control, check_box, select_field, text_field};
use crate::dom::E;
use crate::rt::{effect, Signal};
use crate::ui::icons::{icon, Icon};

const VOICE_OPTIONS: [(&str, &str); 4] = [("kokoro", "kokoro"), ("say", "say"), ("openai", "openai"), ("elevenlabs", "elevenlabs")];
const PLANNER_OPTIONS: [(&str, &str); 4] =
    [("openrouter", "openrouter"), ("claude-code", "claude-code"), ("anthropic", "anthropic"), ("openai", "openai")];
const ATTACH_HINT: &str = "Leave empty or “auto” for your own Chrome: open chrome://inspect/#remote-debugging there, turn remote debugging on, and click Allow when Chrome asks. Or give a debugging Chrome’s address, e.g. http://127.0.0.1:9222. The omp browser-relay can’t be used.";
const ENDPOINT_HINT: &str = "A Playwright browser server (ws://…) or a Chrome DevTools endpoint (http://…).";

/// The status line's state: TS's `status` union. `Saving` is set while a save is in flight, so the button reads
/// "Saving…" (the TS code never sets it, but its label already reads that way).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Idle,
    Saving,
    Saved,
    Detected,
    Error,
}

/// The form's state. Every signal is a clone of the one the editor owns, so each handler captures a cheap handle.
#[derive(Clone)]
struct Form {
    pid: Rc<str>,
    draft: Signal<ProjectConfigDTO>,
    ui: Signal<String>,
    stages: Signal<String>,
    dirty: Signal<bool>,
    status: Signal<Status>,
    failure: Signal<Option<Failure>>,
}

impl Form {
    /// Applies one edit to the draft and marks the form dirty, as TS's `edit` does.
    fn change(&self, edit: impl FnOnce(&mut ProjectConfigDTO)) {
        self.draft.update(edit);
        self.touch();
    }

    /// Marks the form dirty without changing the draft: the list boxes, and a number box that was rejected.
    fn touch(&self) {
        self.dirty.set(true);
        self.status.set(Status::Idle);
    }

    fn read<R>(&self, f: impl FnOnce(&ProjectConfigDTO) -> R) -> R {
        self.draft.with(f)
    }
}

/// The project's config form. `config` reads the server's copy from the store; `profiles` feeds the Auth Profile select.
pub fn config_editor(
    pid: String,
    config: impl Fn() -> Option<ProjectConfigDTO> + 'static,
    profiles: Signal<Option<Vec<AuthProfileInfo>>>,
) -> E {
    let form = Form {
        pid: Rc::from(pid),
        draft: Signal::new(ProjectConfigDTO::new("")),
        ui: Signal::new(String::new()),
        stages: Signal::new(String::new()),
        dirty: Signal::new(false),
        status: Signal::new(Status::Idle),
        failure: Signal::new(None),
    };
    adopt_server_copy(&form, config);

    let save_form = form.clone();
    let failure = form.failure.clone();
    E::new("form")
        .class("config")
        .attr("aria-label", "Project configuration")
        .on_submit(move || save(&save_form))
        .child(target_fieldset(&form, profiles))
        .child(disclosure(&form))
        .region(move || failure.get(), |f| f.iter().map(banner_for).collect())
        .child(actions(&form))
}

/// Adopts the server's copy whenever it changes and the form has no unsaved edits of its own (TS's `useEffect`).
fn adopt_server_copy(form: &Form, config: impl Fn() -> Option<ProjectConfigDTO> + 'static) {
    let form = form.clone();
    let adopted: RefCell<Option<Option<ProjectConfigDTO>>> = RefCell::new(None);
    effect(move || {
        let server = config();
        if form.dirty.get() {
            return;
        }
        if adopted.borrow().as_ref() == Some(&server) {
            return;
        }
        let (ui, stages) = lists_of(server.as_ref());
        form.draft.set(server.clone().unwrap_or_else(|| ProjectConfigDTO::new("")));
        form.ui.set(ui);
        form.stages.set(stages);
        *adopted.borrow_mut() = Some(server);
    });
}

fn save(form: &Form) {
    let form = form.clone();
    form.failure.set(None);
    form.status.set(Status::Saving);
    spawn_local(async move {
        let draft = compile(&form.draft.get_untracked(), &form.ui.get_untracked(), &form.stages.get_untracked());
        match client::save_config(&form.pid, &draft).await {
            Ok(saved) => {
                store::put_project(saved);
                form.dirty.set(false);
                form.status.set(Status::Saved);
            }
            Err(f) => {
                form.status.set(Status::Error);
                form.failure.set(Some(f));
            }
        }
    });
}

fn detect(form: &Form) {
    let form = form.clone();
    form.failure.set(None);
    form.status.set(Status::Idle);
    spawn_local(async move {
        match client::detect_config(&form.pid).await {
            Ok(found) => {
                let (ui, stages) = lists_of(Some(&found));
                form.draft.set(found);
                form.ui.set(ui);
                form.stages.set(stages);
                form.dirty.set(true);
                form.status.set(Status::Detected);
            }
            Err(f) => {
                form.status.set(Status::Error);
                form.failure.set(Some(f));
            }
        }
    });
}

/// A getter over the draft, read tracked wherever it is called.
fn get<T: 'static>(form: &Form, f: impl Fn(&ProjectConfigDTO) -> T + 'static) -> impl Fn() -> T + 'static {
    let form = form.clone();
    move || form.read(&f)
}

/// A setter that applies one edit to the draft and marks the form dirty.
fn set<V: 'static>(form: &Form, apply: impl Fn(&mut ProjectConfigDTO, V) + 'static) -> impl Fn(V) + 'static {
    let form = form.clone();
    move |v| form.change(|d| apply(d, v))
}

fn target_fieldset(form: &Form, profiles: Signal<Option<Vec<AuthProfileInfo>>>) -> E {
    let never = Signal::new(false);
    let url = text_field(
        "URL",
        get(form, |d| d.url.clone()),
        set(form, |d, v: String| d.url = v),
        false,
        never.clone(),
        Some("http://localhost:3000"),
    )
    .class("field wide");
    let start = text_field(
        "Start command",
        get(form, |d| d.start.clone().unwrap_or_default()),
        set(form, |d, v: String| d.start = text(&v)),
        true,
        never,
        Some("npm run dev"),
    );
    E::new("fieldset")
        .child(E::new("legend").text("Target App"))
        .child(url)
        .child(start)
        .child(auth_profile_field(form, profiles))
}

/// The Auth Profile select. Its options follow the saved profiles, so the list is a region keyed on their names.
fn auth_profile_field(form: &Form, profiles: Signal<Option<Vec<AuthProfileInfo>>>) -> E {
    let form = form.clone();
    let names = move || {
        profiles.with(|p| {
            p.as_ref()
                .map(|list| list.iter().map(|a| a.name.clone()).collect::<Vec<_>>())
                .unwrap_or_default()
        })
    };
    E::new("label")
        .class("field")
        .child(E::new("span").text("Auth Profile"))
        .region(names, move |names| vec![auth_select(names, &form)])
}

fn auth_select(names: &[String], form: &Form) -> E {
    let options = std::iter::once(E::new("option").attr("value", "").text("None"))
        .chain(names.iter().map(|n| E::new("option").attr("value", n).text(n)));
    let select = E::new("select").class("select").children(options);
    bind_control(
        select,
        get(form, |d| d.auth_profile.clone().unwrap_or_default()),
        set(form, |d, v: String| d.auth_profile = text(&v)),
    )
}

/// The "More settings" disclosure. Its panel mounts only while open, as the Radix panel does.
fn disclosure(form: &Form) -> E {
    let open = Signal::new(false);
    let (expanded, toggle, panel) = (open.clone(), open.clone(), open);
    let body_form = form.clone();
    E::new("div")
        .class("config-more")
        .child(
            E::new("button")
                .class("disclosure-trigger small")
                .attr("type", "button")
                .bind_attr_with("aria-expanded", move || Some(expanded.get().to_string()))
                .on_click(move || toggle.set(!toggle.get()))
                .child(icon(Icon::ChevronRight, 14))
                .text("More settings: browser, viewport, pages, voice, planner, render"),
        )
        .region(move || panel.get(), move |is_open| {
            if *is_open {
                vec![disclosure_body(&body_form)]
            } else {
                Vec::new()
            }
        })
}

fn disclosure_body(form: &Form) -> E {
    E::new("div").class("disclosure-body").child(E::new("div").class("config").children([
        browser_fieldset(form),
        changes_fieldset(form),
        narration_fieldset(form),
        render_fieldset(form),
    ]))
}

fn browser_fieldset(form: &Form) -> E {
    let never = Signal::new(false);
    let source = select_field(
        "Browser",
        get(form, |d| source_key(browser_of(d).source).to_owned()),
        &[("launch", "Launch a browser"), ("attach", "Attach to a running browser"), ("remote", "Remote browser")],
        never.clone(),
        set(form, |d, v: String| {
            let mut b = browser_of(d);
            b.source = source_of(&v);
            d.browser = Some(b);
        }),
    );
    let key_form = form.clone();
    let rest_form = form.clone();
    E::new("fieldset")
        .child(E::new("legend").text("Browser"))
        .child(viewport_pair(form))
        .child(source)
        .region(move || key_form.read(|d| browser_of(d).source), move |s| browser_rest(*s, &rest_form))
}

/// The endpoint box (for attach and remote) or the headed check box (for launch), keyed on the browser source.
fn browser_rest(source: BrowserSource, form: &Form) -> Vec<E> {
    let never = Signal::new(false);
    match source {
        BrowserSource::Launch => vec![E::new("label")
            .class("check")
            .child(check_box(
                get(form, |d| browser_of(d).headed.unwrap_or(false)),
                never,
                set(form, |d, on: bool| {
                    let mut b = browser_of(d);
                    b.headed = Some(on);
                    d.browser = Some(b);
                }),
            ))
            .child(E::new("span").text("Show the browser window while filming"))],
        BrowserSource::Attach | BrowserSource::Remote => {
            let attach = source == BrowserSource::Attach;
            let endpoint = text_field(
                "Endpoint",
                get(form, |d| browser_of(d).endpoint.unwrap_or_default()),
                set(form, |d, v: String| {
                    let mut b = browser_of(d);
                    b.endpoint = text(&v);
                    d.browser = Some(b);
                }),
                true,
                never,
                Some(if attach { "auto" } else { "ws://… or http://…" }),
            );
            let hint = if attach { ATTACH_HINT } else { ENDPOINT_HINT };
            vec![endpoint.child(E::new("small").class("muted").text(hint))]
        }
    }
}

#[derive(Clone, Copy)]
enum Side {
    Width,
    Height,
}

impl Side {
    fn get(self, vp: &Viewport) -> u32 {
        match self {
            Side::Width => vp.width,
            Side::Height => vp.height,
        }
    }

    fn set(self, vp: &mut Viewport, n: u32) {
        match self {
            Side::Width => vp.width = n,
            Side::Height => vp.height = n,
        }
    }
}

fn viewport_pair(form: &Form) -> E {
    E::new("div")
        .class("field pair")
        .child(E::new("span").text("Viewport"))
        .child(
            E::new("div")
                .child(viewport_box(form, "Viewport width", Side::Width))
                .child(E::new("span").attr("aria-hidden", "true").text("×"))
                .child(viewport_box(form, "Viewport height", Side::Height)),
        )
}

/// A viewport side. A value that is not a whole number leaves the viewport as it was, so the box snaps back.
fn viewport_box(form: &Form, label: &str, side: Side) -> E {
    let control = E::new("input")
        .class("input narrow")
        .attr("inputmode", "numeric")
        .attr("aria-label", label);
    bind_control(
        control,
        get(form, move |d| side.get(&viewport_of(d)).to_string()),
        set(form, move |d, v: String| {
            let mut vp = viewport_of(d);
            if let Some(n) = num(&v) {
                side.set(&mut vp, n);
            }
            d.viewport = Some(vp);
        }),
    )
}

fn changes_fieldset(form: &Form) -> E {
    E::new("fieldset")
        .child(E::new("legend").text("Changes"))
        .child(list_field(
            "UI files (globs), one per line: Changes and planning read only these",
            3,
            "src/**/*.tsx\napp/**/*.css",
            form.ui.clone(),
            form.clone(),
        ))
        .child(list_field(
            "Stages: name = path, one per line",
            2,
            "settings-modal = /settings?modal=1",
            form.stages.clone(),
            form.clone(),
        ))
}

/// A multi-line list box. Its text is kept apart from the draft and compiled on save.
fn list_field(caption: &str, rows: u32, placeholder: &str, value: Signal<String>, form: Form) -> E {
    let control = E::new("textarea")
        .class("textarea mono")
        .attr("rows", &rows.to_string())
        .attr("placeholder", placeholder);
    let write_value = value.clone();
    E::new("label").class("field wide").child(E::new("span").text(caption)).child(bind_control(
        control,
        move || value.get(),
        move |v| {
            write_value.set(v);
            form.touch();
        },
    ))
}

fn narration_fieldset(form: &Form) -> E {
    let never = Signal::new(false);
    let voice = select_field(
        "Voice",
        get(form, |d| voice_key(voice_config(d).provider).to_owned()),
        &VOICE_OPTIONS,
        never.clone(),
        set(form, |d, v: String| {
            let mut vc = voice_config(d);
            vc.provider = voice_of(&v);
            d.voice = Some(vc);
        }),
    );
    let voice_name = text_field(
        "Voice name",
        get(form, |d| voice_config(d).voice.unwrap_or_default()),
        set(form, |d, v: String| {
            let mut vc = voice_config(d);
            vc.voice = text(&v);
            d.voice = Some(vc);
        }),
        false,
        never.clone(),
        None,
    );
    let planner = select_field(
        "Planner",
        get(form, |d| planner_key(planner_config(d).provider).to_owned()),
        &PLANNER_OPTIONS,
        never.clone(),
        set(form, |d, v: String| {
            let mut pc = planner_config(d);
            pc.provider = planner_of(&v);
            d.planner = Some(pc);
        }),
    );
    let planner_model = text_field(
        "Planner model",
        get(form, |d| planner_config(d).model.unwrap_or_default()),
        set(form, |d, v: String| {
            let mut pc = planner_config(d);
            pc.model = text(&v);
            d.planner = Some(pc);
        }),
        true,
        never,
        None,
    );
    E::new("fieldset")
        .child(E::new("legend").text("Narration and planning"))
        .children([voice, voice_name, planner, planner_model])
}

fn render_fieldset(form: &Form) -> E {
    E::new("fieldset")
        .child(E::new("legend").text("Render"))
        .child(count_field(form, "Repair attempts", "2", |d| d.repair_attempts, |d, n| d.repair_attempts = n))
        .child(count_field(form, "Output width (px)", "1920", |d| d.out_width, |d, n| d.out_width = n))
}

/// A whole-number box. A blank or non-whole value clears the setting.
fn count_field(
    form: &Form,
    label: &'static str,
    placeholder: &'static str,
    read: fn(&ProjectConfigDTO) -> Option<u32>,
    write: fn(&mut ProjectConfigDTO, Option<u32>),
) -> E {
    let control = E::new("input")
        .class("input narrow")
        .attr("inputmode", "numeric")
        .attr("placeholder", placeholder);
    E::new("label").class("field").child(E::new("span").text(label)).child(bind_control(
        control,
        get(form, move |d| read(d).map(|n| n.to_string()).unwrap_or_default()),
        set(form, move |d, v: String| write(d, num(&v))),
    ))
}

fn actions(form: &Form) -> E {
    let detect_form = form.clone();
    let disabled_form = form.clone();
    let label_form = form.clone();
    let status_form = form.clone();
    E::new("div")
        .class("config-actions")
        .child(
            E::new("button")
                .class("btn")
                .attr("type", "button")
                .on_click(move || detect(&detect_form))
                .child(icon(Icon::ScanSearch, 16))
                .text("Detect from repository"),
        )
        .child(
            E::new("button")
                .class("btn primary")
                .attr("type", "submit")
                .bind_flag("disabled", move || {
                    disabled_form.status.get() == Status::Saving || !disabled_form.dirty.get()
                })
                .text_with(move || {
                    String::from(if label_form.status.get() == Status::Saving { "Saving…" } else { "Save config" })
                }),
        )
        .child(E::new("span").class("config-status").attr("role", "status").text_with(move || {
            String::from(status_text(status_form.status.get(), status_form.dirty.get()))
        }))
}

/// A failure, with its details as a list, in the config form's banner.
fn banner_for(f: &Failure) -> E {
    let mut body = E::new("div").child(E::new("strong").text(&f.message));
    if !f.details.is_empty() {
        body = body.child(E::new("ul").children(f.details.iter().map(|d| E::new("li").text(d))));
    }
    E::new("div").class("banner").attr("role", "alert").child(body)
}

fn browser_of(d: &ProjectConfigDTO) -> BrowserConfig {
    d.browser.clone().unwrap_or(BrowserConfig {
        source: BrowserSource::Launch,
        endpoint: None,
        headed: None,
    })
}

fn voice_config(d: &ProjectConfigDTO) -> VoiceConfig {
    d.voice.clone().unwrap_or(VoiceConfig {
        provider: VoiceProviderId::Kokoro,
        voice: None,
        model: None,
        speed: None,
    })
}

fn planner_config(d: &ProjectConfigDTO) -> PlannerConfig {
    d.planner.clone().unwrap_or(PlannerConfig {
        provider: PlannerProviderId::Openrouter,
        model: None,
        base_url: None,
    })
}

/// The viewport the form shows: the engine's default when none is set.
fn viewport_of(d: &ProjectConfigDTO) -> Viewport {
    d.viewport.unwrap_or(DEFAULT_VIEWPORT)
}

/// A text box's value as the config stores it: blank means unset.
fn text(v: &str) -> Option<String> {
    (!v.trim().is_empty()).then(|| v.to_owned())
}

/// A whole-number box's value: blank or not a whole number means unset.
fn num(v: &str) -> Option<u32> {
    v.trim().parse().ok()
}

/// The draft with the two list boxes folded in: blank lines drop out, and a stage needs both a name and a path.
pub fn compile(draft: &ProjectConfigDTO, ui: &str, stages: &str) -> ProjectConfigDTO {
    let ui_paths: Vec<String> = ui
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let mut map = BTreeMap::new();
    for line in stages.lines() {
        if let Some((name, path)) = line.split_once('=') {
            let (name, path) = (name.trim(), path.trim());
            if !name.is_empty() && !path.is_empty() {
                map.insert(name.to_owned(), path.to_owned());
            }
        }
    }
    ProjectConfigDTO {
        ui_paths: (!ui_paths.is_empty()).then_some(ui_paths),
        stages: (!map.is_empty()).then_some(map),
        ..draft.clone()
    }
}

/// The two list boxes' text for a config: one glob per line, and `name = path` per stage.
pub fn lists_of(config: Option<&ProjectConfigDTO>) -> (String, String) {
    let ui = config
        .and_then(|c| c.ui_paths.as_ref())
        .map(|paths| paths.join("\n"))
        .unwrap_or_default();
    let stages = config
        .and_then(|c| c.stages.as_ref())
        .map(|map| map.iter().map(|(name, path)| format!("{name} = {path}")).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    (ui, stages)
}

/// The status line under the buttons.
fn status_text(status: Status, dirty: bool) -> &'static str {
    match (status, dirty) {
        (Status::Detected, _) => "Detected. Review, then save.",
        (Status::Saved, false) => "Saved.",
        (_, true) => "Unsaved changes.",
        _ => "",
    }
}

fn source_key(s: BrowserSource) -> &'static str {
    match s {
        BrowserSource::Launch => "launch",
        BrowserSource::Attach => "attach",
        BrowserSource::Remote => "remote",
    }
}

fn source_of(v: &str) -> BrowserSource {
    match v {
        "attach" => BrowserSource::Attach,
        "remote" => BrowserSource::Remote,
        _ => BrowserSource::Launch,
    }
}

fn voice_key(p: VoiceProviderId) -> &'static str {
    match p {
        VoiceProviderId::Kokoro => "kokoro",
        VoiceProviderId::Say => "say",
        VoiceProviderId::Openai => "openai",
        VoiceProviderId::Elevenlabs => "elevenlabs",
    }
}

fn voice_of(v: &str) -> VoiceProviderId {
    match v {
        "say" => VoiceProviderId::Say,
        "openai" => VoiceProviderId::Openai,
        "elevenlabs" => VoiceProviderId::Elevenlabs,
        _ => VoiceProviderId::Kokoro,
    }
}

fn planner_key(p: PlannerProviderId) -> &'static str {
    match p {
        PlannerProviderId::Openrouter => "openrouter",
        PlannerProviderId::ClaudeCode => "claude-code",
        PlannerProviderId::Anthropic => "anthropic",
        PlannerProviderId::Openai => "openai",
    }
}

fn planner_of(v: &str) -> PlannerProviderId {
    match v {
        "claude-code" => PlannerProviderId::ClaudeCode,
        "anthropic" => PlannerProviderId::Anthropic,
        "openai" => PlannerProviderId::Openai,
        _ => PlannerProviderId::Openrouter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_drops_blank_lines_and_incomplete_stages() {
        let draft = ProjectConfigDTO::new("http://localhost:3000");
        let cfg = compile(
            &draft,
            "  src/**/*.tsx \n\n app/**/*.css  ",
            "settings = /settings?x=1\nno equals here\n = /nope\nname =\n  pages = /p  ",
        );
        assert_eq!(cfg.url, "http://localhost:3000");
        assert_eq!(cfg.ui_paths, Some(vec!["src/**/*.tsx".to_owned(), "app/**/*.css".to_owned()]));
        let stages = cfg.stages.expect("two complete stages");
        assert_eq!(stages.len(), 2);
        assert_eq!(stages.get("settings").map(String::as_str), Some("/settings?x=1"));
        assert_eq!(stages.get("pages").map(String::as_str), Some("/p"));
    }

    #[test]
    fn compile_leaves_empty_lists_unset() {
        let cfg = compile(&ProjectConfigDTO::new("u"), "  \n ", "no equals");
        assert_eq!(cfg.ui_paths, None);
        assert_eq!(cfg.stages, None);
    }

    #[test]
    fn list_boxes_round_trip_through_compile() {
        let cfg = compile(&ProjectConfigDTO::new("u"), "a\n b ", "x = /x\ny=/y");
        let (ui, stages) = lists_of(Some(&cfg));
        assert_eq!(ui, "a\nb");
        assert_eq!(stages, "x = /x\ny = /y");
        assert_eq!(lists_of(None), (String::new(), String::new()));
    }

    #[test]
    fn status_line_follows_status_and_dirtiness() {
        assert_eq!(status_text(Status::Detected, true), "Detected. Review, then save.");
        assert_eq!(status_text(Status::Saved, false), "Saved.");
        assert_eq!(status_text(Status::Saved, true), "Unsaved changes.");
        assert_eq!(status_text(Status::Idle, true), "Unsaved changes.");
        assert_eq!(status_text(Status::Error, false), "");
        assert_eq!(status_text(Status::Idle, false), "");
    }

    #[test]
    fn blank_boxes_mean_unset() {
        assert_eq!(text("  "), None);
        assert_eq!(text(" x "), Some(" x ".to_owned()));
        assert_eq!(num(" 12 "), Some(12));
        assert_eq!(num("1.5"), None);
        assert_eq!(num(""), None);
    }

    #[test]
    fn enum_keys_round_trip_and_fall_back() {
        for s in [BrowserSource::Launch, BrowserSource::Attach, BrowserSource::Remote] {
            assert_eq!(source_of(source_key(s)), s);
        }
        for p in [VoiceProviderId::Kokoro, VoiceProviderId::Say, VoiceProviderId::Openai, VoiceProviderId::Elevenlabs] {
            assert_eq!(voice_of(voice_key(p)), p);
        }
        for p in [
            PlannerProviderId::Openrouter,
            PlannerProviderId::ClaudeCode,
            PlannerProviderId::Anthropic,
            PlannerProviderId::Openai,
        ] {
            assert_eq!(planner_of(planner_key(p)), p);
        }
        assert_eq!(source_of("bogus"), BrowserSource::Launch);
        assert_eq!(voice_of("bogus"), VoiceProviderId::Kokoro);
        assert_eq!(planner_of("bogus"), PlannerProviderId::Openrouter);
    }
}
