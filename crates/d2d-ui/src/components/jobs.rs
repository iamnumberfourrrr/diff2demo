//! Port of `JobsIndicator` and `JobRow` in `components/TopBar.tsx`: the Jobs button and the popover listing
//! active Jobs first, then the most recent finished ones.
//!
//! Each row keeps its own UI state (log open, cancel in flight, cancel error) in a scope that outlives the
//! row's body. Otherwise a store update that re-renders the body would reset the log toggle mid-read.

use d2d_api::{Job, JobId, JobProgress, JobState};
use wasm_bindgen_futures::spawn_local;

use crate::api::{client, store};
use crate::dom::E;
use crate::format::{clean_line, is_active, job_state_label, live_line};
use crate::router::demo_href;
use crate::rt::{memo, Signal};
use crate::support::popover::Popover;
use crate::ui::icons::{icon, Icon};

/// How many finished Jobs the popover keeps after the active ones.
const RECENT_LIMIT: usize = 20;
/// Lines of a Job's log shown in the popover; the full log stays in the store.
const LOG_TAIL: usize = 60;
const EMPTY: &str = "No jobs yet. Planning, recording, Render and voice work shows up here.";

/// What the Jobs button shows: the active count, and the first active Job's title and state.
#[derive(Clone, PartialEq)]
struct Summary {
    active: usize,
    live: Option<Live>,
}

#[derive(Clone, PartialEq)]
struct Live {
    title: String,
    state: &'static str,
}

fn summary() -> Summary {
    store::with_state(|s| {
        let jobs = s.jobs.as_deref().unwrap_or_default();
        let active: Vec<&Job> = jobs.iter().filter(|j| is_active(j.state)).collect();
        let live = active.first().map(|j| Live {
            title: format!("{} · {}", j.label, live_line(j)),
            state: job_state_label(j.state),
        });
        Summary { active: active.len(), live }
    })
}

fn button_content(s: &Summary) -> Vec<E> {
    let mut out = vec![match &s.live {
        Some(live) => E::new("span")
            .class("jobs-live")
            .attr("role", "status")
            .attr("title", &live.title)
            .text(live.state),
        None => E::new("span").class("btn-text").text("Jobs"),
    }];
    if s.active > 0 {
        out.push(
            E::new("span")
                .class("count")
                .attr("aria-label", &format!("{} active", s.active))
                .text(&s.active.to_string()),
        );
    }
    out
}

/// The Jobs button with its popover. The popover's root is the `.jobs` wrapper, so an outside click
/// closes it while a click on the button (inside the wrapper) does not.
pub fn jobs_indicator() -> E {
    let popover = Popover::new();
    let expanded = popover.clone();
    let toggle = popover.clone();
    let button = E::new("button")
        .class("btn small jobs-btn")
        .attr("type", "button")
        .attr("aria-haspopup", "dialog")
        .bind_attr_with("aria-expanded", move || Some(expanded.is_open().to_string()))
        .region(summary, |s: &Summary| button_content(s))
        .on_click(move || toggle.set_open(!toggle.is_open()));
    let root = E::new("div").class("jobs").child(button);
    popover.set_root(root.el().as_ref());
    let shown = popover.clone();
    root.region(
        move || shown.is_open(),
        move |open: &bool| {
            if *open {
                vec![panel(popover.clone())]
            } else {
                Vec::new()
            }
        },
    )
}

fn panel(popover: Popover) -> E {
    let close = popover.clone();
    let header = E::new("header").child(E::new("span").text("Jobs")).child(
        E::new("button")
            .class("icon-btn")
            .attr("type", "button")
            .attr("aria-label", "Close jobs")
            .child(icon(Icon::X, 16))
            .on_click(move || close.set_open(false)),
    );
    E::new("div")
        .class("jobs-pop")
        .attr("role", "dialog")
        .attr("aria-label", "Jobs")
        .child(header)
        .child(E::new("div").region(list_key, list_body))
}

#[derive(Clone, PartialEq)]
struct ListKey {
    /// `None` until the first load completes.
    ids: Option<Vec<JobId>>,
    error: Option<String>,
}

fn list_key() -> ListKey {
    store::with_state(|s| ListKey {
        ids: s.jobs.as_deref().map(visible_ids),
        error: s.jobs_error.as_ref().map(|f| f.message.clone()),
    })
}

/// Active Jobs first, then the most recent finished ones. The store keeps Jobs newest first.
fn visible_ids(jobs: &[Job]) -> Vec<JobId> {
    let (active, idle): (Vec<&Job>, Vec<&Job>) = jobs.iter().partition(|j| is_active(j.state));
    active
        .into_iter()
        .chain(idle.into_iter().take(RECENT_LIMIT))
        .map(|j| j.id.clone())
        .collect()
}

fn list_body(key: &ListKey) -> Vec<E> {
    let mut out = Vec::new();
    if let Some(msg) = &key.error {
        out.push(E::new("p").class("job-err").text(msg));
    }
    match &key.ids {
        None if key.error.is_none() => out.push(E::new("p").class("jobs-empty").text("Loading jobs…")),
        None => {}
        Some(ids) if ids.is_empty() => out.push(E::new("p").class("jobs-empty").text(EMPTY)),
        Some(ids) => out.extend(ids.iter().map(|id| job_row(id.clone()))),
    }
    out
}

/// UI state owned by one row. Cloning shares the signals.
#[derive(Clone)]
struct RowState {
    show_log: Signal<bool>,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
}

#[derive(Clone, PartialEq)]
struct RowKey {
    job: Option<Job>,
    show_log: bool,
    busy: bool,
    error: Option<String>,
}

fn job_row(id: JobId) -> E {
    let lookup = id.clone();
    let job = memo(move || {
        store::with_state(|s| {
            s.jobs
                .as_deref()
                .and_then(|js| js.iter().find(|j| j.id == lookup).cloned())
        })
    });
    let row = RowState {
        show_log: Signal::new(false),
        busy: Signal::new(false),
        error: Signal::new(None),
    };
    let (key_job, key_row, body_row) = (job.clone(), row.clone(), row.clone());
    let state_job = job.clone();
    E::new("article")
        .class("job")
        .bind_attr_with("data-state", move || {
            state_job.with(|j| j.as_ref().map(|j| state_attr(j.state)))
        })
        .region(
            move || RowKey {
                job: key_job.get(),
                show_log: key_row.show_log.get(),
                busy: key_row.busy.get(),
                error: key_row.error.get(),
            },
            move |k: &RowKey| row_body(k, &body_row, &id),
        )
}

/// The lowercase state name the stylesheet matches in `.job[data-state=…]`.
fn state_attr(state: JobState) -> String {
    format!("{state:?}").to_lowercase()
}

fn row_body(k: &RowKey, row: &RowState, id: &str) -> Vec<E> {
    let Some(job) = &k.job else {
        return Vec::new();
    };
    let mut out = vec![job_head(job)];
    if let Some(p) = &job.progress {
        out.push(progress_bar(p));
    }
    if let Some(msg) = job.progress.as_ref().and_then(|p| p.message.as_deref()) {
        out.push(E::new("p").class("job-msg").text(clean_line(msg)));
    }
    if let Some(err) = &job.error {
        out.push(E::new("p").class("job-err").text(err));
    }
    if let Some(err) = &k.error {
        out.push(E::new("p").class("job-err").text(err));
    }
    if let Some(bar) = action_bar(job, k, row, id) {
        out.push(bar);
    }
    if k.show_log && !job.log.is_empty() {
        out.push(log_pre(job));
    }
    out
}

fn job_head(job: &Job) -> E {
    let linked = !job.demo_id.is_empty();
    let mut label = E::new(if linked { "a" } else { "span" })
        .class("label")
        .attr("title", &job.label);
    if linked {
        label = label.attr("href", &demo_href(&job.demo_id));
    }
    E::new("div")
        .class("job-head")
        .child(label.text(&job.label))
        .child(E::new("span").class("job-state").text(job_state_label(job.state)))
}

fn progress_bar(p: &JobProgress) -> E {
    let fraction = if p.total == 0 {
        0.0
    } else {
        (f64::from(p.done) / f64::from(p.total)).min(1.0)
    };
    E::new("div")
        .class("progress")
        .attr("role", "progressbar")
        .attr("aria-valuemin", "0")
        .attr("aria-valuemax", &p.total.to_string())
        .attr("aria-valuenow", &p.done.to_string())
        .child(E::new("i").attr("style", &format!("transform: scaleX({fraction})")))
}

/// Cancel (active Jobs only) and show or hide the log (when there is one). `None` when neither applies.
fn action_bar(job: &Job, k: &RowKey, row: &RowState, id: &str) -> Option<E> {
    let active = is_active(job.state);
    let has_log = !job.log.is_empty();
    if !active && !has_log {
        return None;
    }
    let mut bar = E::new("div").class("job-head");
    if active {
        let (row, id) = (row.clone(), id.to_owned());
        bar = bar.child(
            E::new("button")
                .class("btn small")
                .attr("type", "button")
                .flag("disabled", k.busy)
                .text("Cancel")
                .on_click(move || cancel(&row, &id)),
        );
    }
    if has_log {
        let row = row.clone();
        let shown = k.show_log;
        bar = bar.child(
            E::new("button")
                .class("btn small")
                .attr("type", "button")
                .attr("aria-expanded", if shown { "true" } else { "false" })
                .text(if shown { "Hide log" } else { "Show log" })
                .on_click(move || row.show_log.update(|v| *v = !*v)),
        );
    }
    Some(bar)
}

/// Ask the server to cancel a Job. The reply carries the Job's new state and replaces it in the store;
/// a failure is shown on the row.
fn cancel(row: &RowState, id: &str) {
    if row.busy.get_untracked() {
        return;
    }
    row.busy.set(true);
    row.error.set(None);
    let (row, id) = (row.clone(), id.to_owned());
    spawn_local(async move {
        match client::cancel_job(&id).await {
            Ok(job) => store::put_job(job),
            Err(f) => row.error.set(Some(f.message)),
        }
        row.busy.set(false);
    });
}

fn log_pre(job: &Job) -> E {
    let start = job.log.len().saturating_sub(LOG_TAIL);
    let lines: Vec<&str> = job.log[start..].iter().map(|l| clean_line(l)).collect();
    E::new("pre").class("job-log").text(&lines.join("\n"))
}
