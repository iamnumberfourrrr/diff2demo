//! Port of `LivePagesIndicator.tsx`: the Live Pages button and its popover. Each open Live Page lists its
//! Demo, browser source, viewers and the time left before it closes unwatched. Closed pages are not listed.

use std::collections::BTreeMap;

use d2d_api::{BrowserSourceDTO, DemoId, LiveInstance, LiveState};
use wasm_bindgen_futures::spawn_local;

use crate::api::{client, store};
use crate::components::badge_class;
use crate::dom::{interval, now_ms, E};
use crate::format::Tone;
use crate::router::demo_href;
use crate::rt::{effect, on_cleanup, untrack, Signal};
use crate::support::popover::Popover;
use crate::ui::icons::{icon, Icon};

/// How often an open popover re-reads the server's view (viewer counts and close times change without events).
const REFRESH_MS: i32 = 10_000;
const EMPTY: &str = "No Live Pages open. A Demo opens one when you view it; one nobody watches closes after 10 minutes.";

fn state_label(s: LiveState) -> &'static str {
    match s {
        LiveState::Opening => "Opening",
        LiveState::Live => "Live",
        LiveState::Frozen => "Filming",
        LiveState::Replaying => "Replaying",
        LiveState::Closed => "Closed",
        LiveState::Error => "Error",
    }
}

fn state_tone(s: LiveState) -> Option<Tone> {
    match s {
        LiveState::Opening | LiveState::Frozen | LiveState::Replaying => Some(Tone::Live),
        LiveState::Live => Some(Tone::Passed),
        LiveState::Closed => None,
        LiveState::Error => Some(Tone::Failed),
    }
}

fn source_label(s: BrowserSourceDTO) -> &'static str {
    match s {
        BrowserSourceDTO::Launch => "launched browser",
        BrowserSourceDTO::Attach => "your Chrome",
        BrowserSourceDTO::Remote => "remote browser",
    }
}

/// Whole minutes until `at_ms`, rounded up and never below 1, so a page closing in 20 seconds reads
/// "1 min", not "0 min". `None` when either time is unknown (NaN from an unparsable timestamp).
pub fn minutes_left(at_ms: f64, now: f64) -> Option<u32> {
    if at_ms.is_nan() || now.is_nan() {
        return None;
    }
    let minutes = ((at_ms - now) / 60_000.0).ceil();
    Some(minutes.max(1.0) as u32)
}

/// One open page as the popover shows it. The derived values (viewers, minutes left, current) come from
/// the server's last report, so they are fixed when the row is built.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRow {
    pub demo_id: DemoId,
    pub title: String,
    /// The owning project's name, or empty when the project list has not loaded.
    pub project: String,
    pub state: LiveState,
    pub url: String,
    pub source: BrowserSourceDTO,
    pub error: Option<String>,
    pub viewers: u32,
    /// Minutes until the page closes unwatched; `None` while someone watches it.
    pub closes_in: Option<u32>,
    /// The Demo this route is showing. Listed first.
    pub current: bool,
}

/// Rows for every page not closed. `details` carries the viewer counts and close times from the last
/// refresh; `now` is the time of that refresh.
pub fn page_rows(
    s: &store::State,
    details: &BTreeMap<DemoId, LiveInstance>,
    now: f64,
    current: Option<&str>,
) -> Vec<PageRow> {
    let mut rows: Vec<PageRow> = s
        .lives
        .values()
        .filter(|v| v.state != LiveState::Closed)
        .map(|v| {
            let detail = details.get(&v.demo_id);
            PageRow {
                demo_id: v.demo_id.clone(),
                title: s.demo_title(&v.demo_id),
                project: s.demo_project(&v.demo_id).map(|p| p.name.clone()).unwrap_or_default(),
                state: v.state,
                url: v.url.clone(),
                source: v.source,
                error: v.error.clone(),
                viewers: detail.map_or(0, |d| d.viewers),
                closes_in: detail.and_then(|d| closes_in(d, now)),
                current: current == Some(v.demo_id.as_str()),
            }
        })
        .collect();
    // Stable sort: the current Demo first, the rest in the store's order.
    rows.sort_by_key(|r| !r.current);
    rows
}

fn closes_in(detail: &LiveInstance, now: f64) -> Option<u32> {
    let at = detail.closes_at.as_deref()?;
    minutes_left(js_sys::Date::parse(at), now)
}

/// "project · source · watched or not · closes in" as one line under the URL.
fn detail_line(r: &PageRow) -> String {
    let mut parts = Vec::new();
    if !r.project.is_empty() {
        parts.push(r.project.clone());
    }
    parts.push(source_label(r.source).to_owned());
    if r.viewers > 0 {
        let tabs = if r.viewers == 1 { "tab" } else { "tabs" };
        parts.push(format!("watched in {} {tabs}", r.viewers));
    } else {
        parts.push("not watched".to_owned());
        if let Some(m) = r.closes_in {
            parts.push(format!("closes in {m} min"));
        }
    }
    parts.join(" · ")
}

/// Shared by the button and the panel. Cloning shares the signals.
#[derive(Clone)]
struct Panel {
    popover: Popover,
    current: Option<String>,
    /// Viewer counts and close times from the last refresh, keyed by Demo.
    details: Signal<BTreeMap<DemoId, LiveInstance>>,
    error: Signal<Option<String>>,
    /// Epoch ms of the last refresh; close times are measured from it.
    now: Signal<f64>,
}

impl Panel {
    /// Re-read the server's list. Views go to the store; the viewer and close details stay local.
    fn refresh(&self) {
        let panel = self.clone();
        spawn_local(async move {
            match client::live_list().await {
                Ok(list) => {
                    let mut details = BTreeMap::new();
                    for inst in list {
                        store::put_live(inst.view.clone());
                        details.insert(inst.view.demo_id.clone(), inst);
                    }
                    panel.details.set(details);
                    panel.now.set(now_ms());
                    panel.error.set_if_changed(None);
                }
                Err(f) => panel.error.set(Some(f.message)),
            }
        });
    }
}

/// Load the views once at mount, so the button shows the open count before the popover is ever opened.
/// Errors are ignored: the popover reports them on open.
fn load_views() {
    spawn_local(async {
        if let Ok(list) = client::live_list().await {
            for inst in list {
                store::put_live(inst.view);
            }
        }
    });
}

fn open_count() -> usize {
    store::with_state(|s| s.lives.values().filter(|v| v.state != LiveState::Closed).count())
}

fn count_chip(n: usize) -> Vec<E> {
    if n == 0 {
        return Vec::new();
    }
    vec![E::new("span")
        .class("count")
        .attr("aria-label", &format!("{n} open"))
        .text(&n.to_string())]
}

pub fn live_pages_indicator(current: Option<String>) -> E {
    let popover = Popover::new();
    let panel = Panel {
        popover: popover.clone(),
        current,
        details: Signal::new(BTreeMap::new()),
        error: Signal::new(None),
        now: Signal::new(0.0),
    };
    load_views();

    // Refresh when the popover opens, then every REFRESH_MS while it stays open. The cleanup stops the timer.
    let watch = panel.clone();
    effect(move || {
        if watch.popover.is_open() {
            let tick = watch.clone();
            untrack(|| tick.refresh());
            let again = watch.clone();
            on_cleanup(interval(REFRESH_MS, move || again.refresh()));
        }
    });

    let expanded = popover.clone();
    let toggle = popover.clone();
    let button = E::new("button")
        .class("btn small jobs-btn")
        .attr("type", "button")
        .attr("aria-haspopup", "dialog")
        .bind_attr_with("aria-expanded", move || Some(expanded.is_open().to_string()))
        .child(icon(Icon::MonitorPlay, 16))
        .child(E::new("span").class("btn-text").text("Live Pages"))
        .region(open_count, |n: &usize| count_chip(*n))
        .on_click(move || toggle.set_open(!toggle.is_open()));
    let root = E::new("div").class("jobs").child(button);
    popover.set_root(root.el().as_ref());
    root.region(
        move || popover.is_open(),
        move |open: &bool| {
            if *open {
                vec![panel_view(panel.clone())]
            } else {
                Vec::new()
            }
        },
    )
}

fn panel_view(p: Panel) -> E {
    let close = p.popover.clone();
    let tools = E::new("span")
        .class("live-pop-tools")
        .region(open_count, close_all_when_several(p.clone()));
    let header = E::new("header")
        .child(E::new("span").text("Live Pages"))
        .child(tools)
        .child(
            E::new("button")
                .class("icon-btn")
                .attr("type", "button")
                .attr("aria-label", "Close Live Pages")
                .child(icon(Icon::X, 16))
                .on_click(move || close.set_open(false)),
        );
    let error = p.error.clone();
    let rows_panel = p.clone();
    E::new("div")
        .class("jobs-pop")
        .attr("role", "dialog")
        .attr("aria-label", "Live Pages")
        .child(header)
        .region(move || error.get(), |e: &Option<String>| {
            e.iter()
                .map(|m| E::new("p").class("job-err live-pop-error").text(m))
                .collect()
        })
        .region(
            move || rows_now(&rows_panel),
            move |rows: &Vec<PageRow>| {
                if rows.is_empty() {
                    return vec![E::new("p").class("jobs-empty").text(EMPTY)];
                }
                rows.iter().map(|r| page_card(r, &p)).collect()
            },
        )
}

fn close_all_when_several(p: Panel) -> impl Fn(&usize) -> Vec<E> + 'static {
    move |n: &usize| {
        if *n > 1 {
            vec![E::new("button")
                .class("btn small")
                .attr("type", "button")
                .text("Close all")
                .on_click({
                    let p = p.clone();
                    move || close_all(&p)
                })]
        } else {
            Vec::new()
        }
    }
}

fn rows_now(p: &Panel) -> Vec<PageRow> {
    let now = p.now.get();
    let current = p.current.clone();
    p.details.with(|details| {
        store::with_state(|s| page_rows(s, details, now, current.as_deref()))
    })
}

fn page_card(r: &PageRow, p: &Panel) -> E {
    let mut head = E::new("div").class("job-head").child(
        E::new("a")
            .class("label")
            .attr("href", &demo_href(&r.demo_id))
            .attr("title", &r.title)
            .text(&r.title),
    );
    if r.current {
        head = head.child(E::new("span").class(&badge_class("current")).text("Current"));
    }
    let tone = state_tone(r.state).map_or("", Tone::as_str);
    head = head.child(
        E::new("span")
            .class(&badge_class(tone))
            .text(state_label(r.state)),
    );

    let mut card = E::new("article").class("job").child(head);
    if !r.url.is_empty() {
        card = card.child(
            E::new("p")
                .class("job-msg live-pop-url")
                .attr("title", &r.url)
                .text(&r.url),
        );
    }
    card = card.child(E::new("p").class("job-msg").text(&detail_line(r)));
    if let Some(err) = &r.error {
        card = card.child(E::new("p").class("job-err").text(err));
    }

    let (close_panel, close_id) = (p.clone(), r.demo_id.clone());
    card.child(
        E::new("div")
            .class("job-head")
            .child(
                E::new("a")
                    .class("btn small")
                    .attr("href", &demo_href(&r.demo_id))
                    .text("Open Demo"),
            )
            .child(
                E::new("button")
                    .class("btn small")
                    .attr("type", "button")
                    .text("Close")
                    .on_click(move || close_page(&close_panel, &close_id)),
            ),
    )
}

/// Ask the server to close one page. On success the view is marked Closed locally (so it drops out of the
/// list at once) and the list is re-read; on failure the popover shows the message.
fn close_page(p: &Panel, demo_id: &str) {
    let (p, id) = (p.clone(), demo_id.to_owned());
    spawn_local(async move {
        match client::close_live(&id).await {
            Ok(_) => {
                mark_closed(&id);
                p.refresh();
            }
            Err(f) => p.error.set(Some(f.message)),
        }
    });
}

fn mark_closed(demo_id: &str) {
    let view = store::with_state(|s| s.lives.get(demo_id).cloned());
    if let Some(mut view) = view {
        view.state = LiveState::Closed;
        store::put_live(view);
    }
}

fn close_all(p: &Panel) {
    let ids: Vec<DemoId> = store::with_state(|s| {
        s.lives
            .values()
            .filter(|v| v.state != LiveState::Closed)
            .map(|v| v.demo_id.clone())
            .collect()
    });
    for id in ids {
        close_page(p, &id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_api::LivePageView;

    fn view(demo_id: &str, state: &str) -> LivePageView {
        serde_json::from_value(serde_json::json!({
            "demoId": demo_id,
            "state": state,
            "url": "https://example.test/",
            "viewport": { "width": 1280, "height": 800 },
            "streamUrl": "/api/live/stream",
            "teach": false,
            "source": "launch",
        }))
        .expect("the fixture matches the wire shape")
    }

    fn instance(demo_id: &str, viewers: u32) -> LiveInstance {
        LiveInstance { view: view(demo_id, "live"), viewers, closes_at: None }
    }

    #[test]
    fn minutes_left_rounds_up_and_never_reads_zero() {
        let now = 1_000_000.0;
        assert_eq!(minutes_left(now + 20_000.0, now), Some(1));
        assert_eq!(minutes_left(now + 60_000.0, now), Some(1));
        assert_eq!(minutes_left(now + 60_001.0, now), Some(2));
        assert_eq!(minutes_left(now + 9.0 * 60_000.0, now), Some(9));
        assert_eq!(minutes_left(now - 5_000.0, now), Some(1));
        assert_eq!(minutes_left(f64::NAN, now), None);
        assert_eq!(minutes_left(now, f64::NAN), None);
    }

    #[test]
    fn page_rows_skip_closed_pages_and_put_the_current_demo_first() {
        let mut s = store::State::default();
        s.put_live(view("a", "live"));
        s.put_live(view("b", "closed"));
        s.put_live(view("c", "error"));
        s.put_live(view("d", "opening"));
        let details = BTreeMap::from([("a".to_owned(), instance("a", 2))]);

        let rows = page_rows(&s, &details, 0.0, Some("d"));
        let ids: Vec<&str> = rows.iter().map(|r| r.demo_id.as_str()).collect();
        assert_eq!(ids, ["d", "a", "c"]);
        assert!(rows[0].current);
        assert_eq!(rows[1].viewers, 2);
        assert_eq!(rows[1].closes_in, None);
        assert_eq!(rows[2].viewers, 0);
    }

    #[test]
    fn detail_line_reports_watchers_or_the_time_left() {
        let mut row = PageRow {
            demo_id: "a".to_owned(),
            title: "Demo".to_owned(),
            project: "shop".to_owned(),
            state: LiveState::Live,
            url: String::new(),
            source: BrowserSourceDTO::Attach,
            error: None,
            viewers: 1,
            closes_in: None,
            current: false,
        };
        assert_eq!(detail_line(&row), "shop · your Chrome · watched in 1 tab");
        row.viewers = 0;
        row.closes_in = Some(7);
        row.project = String::new();
        assert_eq!(detail_line(&row), "your Chrome · not watched · closes in 7 min");
    }
}
