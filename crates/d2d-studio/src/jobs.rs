//! The serial job queue for heavy work (plan, record, render, voice) and the SSE bus that reports it. A port of
//! `jobs.ts`, with threads in place of promises.
//!
//! At most one job runs at a time; a job waiting on the author (a Repair decision) releases the slot, so the next
//! queued job may run. Every job runs on its own thread and cancels through a shared `Cancel` flag.

use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use d2d_api::{DemoId, Job, JobId, JobKind, JobProgress, JobState, ProjectId, ServerEvent};
use d2d_http::{Conn, Response};
use d2d_types::util::{Cancel, Log};
use d2d_types::Result;

use crate::engine;
use crate::util::{lock, now, random_hex, Fail};

const LOG_TAIL: usize = 200;
/// Finished jobs kept for the Jobs list; older ones are dropped when a new job is queued.
const KEEP_FINISHED: usize = 50;
/// SSE keep-alive interval: proxies and browsers drop an idle stream.
const PING: Duration = Duration::from_secs(25);

/// Fans `ServerEvent`s out to every open SSE stream. Each stream owns a channel receiver, so a slow browser
/// never blocks the job that reports to it.
#[derive(Default)]
pub struct Bus {
    clients: std::sync::Mutex<Vec<mpsc::Sender<Arc<str>>>>,
}

impl Bus {
    /// Serialises once and drops the clients that have gone away.
    pub fn send(&self, ev: &ServerEvent) {
        let Ok(json) = serde_json::to_string(ev) else { return };
        let data: Arc<str> = format!("data: {json}\n\n").into();
        lock(&self.clients).retain(|c| c.send(data.clone()).is_ok());
    }

    /// Ends every stream: dropping the senders disconnects each receiver.
    pub fn close(&self) {
        lock(&self.clients).clear();
    }

    fn subscribe(&self) -> mpsc::Receiver<Arc<str>> {
        let (tx, rx) = mpsc::channel();
        lock(&self.clients).push(tx);
        rx
    }
}

/// The `GET /api/events` stream: a `: connected` comment, then each event as it happens, with a `: ping` every 25 s.
pub fn events_response(bus: Arc<Bus>) -> Response {
    Response::stream("text/event-stream", move |conn: &mut Conn| {
        let rx = bus.subscribe();
        conn.write_all(b": connected\n\n")?;
        let mut next_ping = Instant::now() + PING;
        loop {
            let wait = next_ping.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(data) => conn.write_all(data.as_bytes())?,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    conn.write_all(b": ping\n\n")?;
                    next_ping = Instant::now() + PING;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    })
    .header("cache-control", "no-store")
    .header("connection", "keep-alive")
}

/// The body of a job. It runs on the job's own thread and reports through the `JobCtx`.
pub type JobFn = Box<dyn FnOnce(&JobCtx) -> Result<()> + Send>;

type Listener = Arc<dyn Fn(&Job) + Send + Sync>;

struct Work {
    run: Option<JobFn>,
    cancel: Cancel,
}

#[derive(Default)]
struct Inner {
    /// Oldest first; the Jobs list reverses it.
    jobs: Vec<Job>,
    /// Queued and running jobs only: a job's body and its cancel flag leave the map when it finishes.
    work: HashMap<JobId, Work>,
}

pub struct Queue {
    bus: Arc<Bus>,
    /// Held for the whole of a change and its delivery, so listeners see state changes in the order they happened.
    /// It is never taken while `inner` is held, and listeners run after `inner` is released (they call `list`).
    order: std::sync::Mutex<()>,
    inner: std::sync::Mutex<Inner>,
    listeners: std::sync::Mutex<Vec<Listener>>,
}

fn is_finished(state: JobState) -> bool {
    matches!(state, JobState::Done | JobState::Failed | JobState::Cancelled)
}

fn busy_in(inner: &Inner, demo_id: &str) -> bool {
    inner.jobs.iter().any(|j| j.demo_id == demo_id && j.state.is_active())
}

fn find_mut<'a>(inner: &'a mut Inner, id: &str) -> Option<&'a mut Job> {
    inner.jobs.iter_mut().find(|j| j.id == id)
}

/// Keeps the newest `KEEP_FINISHED` finished jobs; active ones are never dropped.
fn trim(inner: &mut Inner) {
    let finished = inner.jobs.iter().filter(|j| is_finished(j.state)).count();
    let mut excess = finished.saturating_sub(KEEP_FINISHED);
    inner.jobs.retain(|j| {
        if excess > 0 && is_finished(j.state) {
            excess -= 1;
            false
        } else {
            true
        }
    });
}

/// Starts the oldest queued job when no job is running. Called with `inner` held; the new job's thread blocks on
/// `order` until the caller releases it, so the state change is visible before the job body runs.
fn pump(inner: &mut Inner, q: &Arc<Queue>, events: &mut Vec<Job>) {
    loop {
        if inner.jobs.iter().any(|j| j.state == JobState::Running) {
            return;
        }
        let Some(index) = inner.jobs.iter().position(|j| j.state == JobState::Queued) else { return };
        let id = inner.jobs[index].id.clone();
        let Some(work) = inner.work.get_mut(&id) else {
            // Unreachable while enqueue inserts work with the job: fail the job rather than spin.
            inner.jobs[index].state = JobState::Failed;
            inner.jobs[index].finished_at = Some(now());
            inner.jobs[index].error = Some("job has no body".into());
            events.push(inner.jobs[index].clone());
            continue;
        };
        let cancel = work.cancel.clone();
        let run = work.run.take();
        inner.jobs[index].state = JobState::Running;
        inner.jobs[index].started_at = Some(now());
        events.push(inner.jobs[index].clone());
        let Some(run) = run else { return };

        let ctx = JobCtx { queue: Arc::clone(q), id: id.clone(), cancel: cancel.clone() };
        let queue = Arc::clone(q);
        let spawned = thread::Builder::new().name(format!("job-{id}")).spawn(move || {
            let result = run(&ctx);
            queue.complete(&id, &cancel, result);
        });
        if let Err(e) = spawned {
            // The thread never started, so its completion will never run: fail the job here and start the next one.
            let job = &mut inner.jobs[index];
            job.state = JobState::Failed;
            job.finished_at = Some(now());
            job.error = Some(format!("cannot start job thread: {e}"));
            inner.work.remove(&inner.jobs[index].id.clone());
            events.push(inner.jobs[index].clone());
            continue;
        }
        return;
    }
}

impl Queue {
    pub fn new(bus: Arc<Bus>) -> Arc<Queue> {
        Arc::new(Queue {
            bus,
            order: std::sync::Mutex::new(()),
            inner: std::sync::Mutex::new(Inner::default()),
            listeners: std::sync::Mutex::new(Vec::new()),
        })
    }

    /// Calls `cb` with a job each time its state or progress changes.
    pub fn on_change(&self, cb: impl Fn(&Job) + Send + Sync + 'static) {
        lock(&self.listeners).push(Arc::new(cb));
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Job> {
        lock(&self.inner).jobs.iter().rev().cloned().collect()
    }

    /// True while a job for this Demo is queued, running or waiting.
    pub fn busy(&self, demo_id: &str) -> bool {
        busy_in(&lock(&self.inner), demo_id)
    }

    /// Runs `f` under the ordering lock, then delivers every job it reports: to the bus and to the listeners.
    fn mutate<R>(self: &Arc<Self>, f: impl FnOnce(&mut Inner, &Arc<Self>, &mut Vec<Job>) -> R) -> R {
        let _order = lock(&self.order);
        let mut events = Vec::new();
        let out = {
            let mut inner = lock(&self.inner);
            f(&mut inner, self, &mut events)
        };
        let listeners = lock(&self.listeners).clone();
        for job in events {
            self.bus.send(&ServerEvent::Job { job: job.clone() });
            for cb in &listeners {
                cb(&job);
            }
        }
        out
    }

    /// Queues a job for a Demo. 409 when that Demo already has one queued, running or waiting.
    pub fn enqueue(
        self: &Arc<Self>,
        kind: JobKind,
        project_id: &ProjectId,
        demo_id: &DemoId,
        label: &str,
        run: JobFn,
    ) -> std::result::Result<Job, Fail> {
        let id = random_hex(8)?;
        self.mutate(|inner, q, events| {
            if busy_in(inner, demo_id) {
                return Err(Fail::new(409, "This Demo already has a job queued or running"));
            }
            let job = Job {
                id: id.clone(),
                kind,
                project_id: project_id.clone(),
                demo_id: demo_id.clone(),
                label: label.to_string(),
                state: JobState::Queued,
                created_at: now(),
                started_at: None,
                finished_at: None,
                progress: None,
                error: None,
                log: Vec::new(),
            };
            inner.jobs.push(job.clone());
            inner.work.insert(id.clone(), Work { run: Some(run), cancel: Cancel::new() });
            trim(inner);
            events.push(job.clone());
            pump(inner, q, events);
            Ok(job)
        })
    }

    /// Cancels a job. A queued job ends at once; a running or waiting one stops at its next check. 404 for an unknown
    /// id.
    pub fn cancel(self: &Arc<Self>, id: &str) -> std::result::Result<Job, Fail> {
        self.mutate(|inner, _q, events| {
            let Some(job) = inner.jobs.iter().find(|j| j.id == id).cloned() else {
                return Err(Fail::new(404, format!("No job {id}")));
            };
            match job.state {
                JobState::Queued => {
                    inner.work.remove(id);
                    if let Some(j) = find_mut(inner, id) {
                        j.state = JobState::Cancelled;
                        j.finished_at = Some(now());
                        events.push(j.clone());
                    }
                }
                JobState::Running | JobState::Waiting => {
                    if let Some(w) = inner.work.get(id) {
                        w.cancel.cancel();
                    }
                }
                _ => {}
            }
            Ok(find_mut(inner, id).map(|j| j.clone()).unwrap_or(job))
        })
    }

    /// Records a job's outcome, frees its slot and starts the next queued job.
    fn complete(self: &Arc<Self>, id: &str, cancel: &Cancel, result: Result<()>) {
        self.mutate(|inner, q, events| {
            inner.work.remove(id);
            let (state, error) = match result {
                Ok(()) if cancel.is_cancelled() => (JobState::Cancelled, None),
                Ok(()) => (JobState::Done, None),
                Err(e) if cancel.is_cancelled() || engine::is_cancelled(&e) => (JobState::Cancelled, None),
                Err(e) => (JobState::Failed, Some(e.0)),
            };
            if let Some(job) = find_mut(inner, id) {
                job.state = state;
                job.finished_at = Some(now());
                if let Some(e) = error {
                    job.error = Some(e);
                }
                events.push(job.clone());
            }
            pump(inner, q, events);
        })
    }
}

/// Appends `line` to a job's log tail (the last 200 lines) and streams it.
fn append_log(queue: &Queue, id: &str, line: &str) {
    let mut inner = lock(&queue.inner);
    if let Some(job) = find_mut(&mut inner, id) {
        job.log.push(line.to_string());
        if job.log.len() > LOG_TAIL {
            let excess = job.log.len() - LOG_TAIL;
            job.log.drain(..excess);
        }
    }
    queue.bus.send(&ServerEvent::Log { job_id: id.to_string(), line: line.to_string() });
}

/// What a running job uses to report. Shared with the job body by reference.
pub struct JobCtx {
    queue: Arc<Queue>,
    id: JobId,
    cancel: Cancel,
}

impl JobCtx {
    /// The flag the engine's long operations poll; it is set when the job is cancelled.
    pub fn cancel(&self) -> &Cancel {
        &self.cancel
    }

    /// Appends a line to the job's log tail (the last 200 lines) and streams it.
    pub fn log(&self, line: &str) {
        append_log(&self.queue, &self.id, line);
    }

    /// A [`Log`] that appends to this job's log. The engine keeps it past any borrow of this context, so it owns
    /// the queue and the id.
    pub fn log_sink(&self) -> Log {
        let queue = Arc::clone(&self.queue);
        let id = self.id.clone();
        Arc::new(move |line: &str| append_log(&queue, &id, line))
    }

    pub fn progress(&self, done: u32, total: u32, message: Option<&str>) {
        self.queue.mutate(|inner, _q, events| {
            if let Some(job) = find_mut(inner, &self.id) {
                job.progress = Some(JobProgress { done, total, message: message.map(str::to_string) });
                events.push(job.clone());
            }
        });
    }

    /// Marks the job as waiting on the author (a Repair decision) or running again. Waiting releases the slot.
    pub fn waiting(&self, on: bool, message: Option<&str>) {
        self.queue.mutate(|inner, q, events| {
            if let Some(job) = find_mut(inner, &self.id) {
                job.state = if on { JobState::Waiting } else { JobState::Running };
                if let Some(m) = message {
                    let (done, total) = job.progress.as_ref().map_or((0, 0), |p| (p.done, p.total));
                    job.progress = Some(JobProgress { done, total, message: Some(m.to_string()) });
                }
                events.push(job.clone());
            }
            if on {
                pump(inner, q, events);
            }
        });
    }

    /// Fails with the Cancelled error once the job was cancelled.
    pub fn check(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            Err(engine::cancelled())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue() -> Arc<Queue> {
        Queue::new(Arc::new(Bus::default()))
    }

    fn wait_for(q: &Queue, id: &str, want: JobState) -> Job {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let job = q.list().into_iter().find(|j| j.id == id).expect("job is listed");
            if job.state == want {
                return job;
            }
            assert!(Instant::now() < deadline, "job {id} stuck in {:?}, want {want:?}", job.state);
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn quick() -> JobFn {
        Box::new(|_ctx| Ok(()))
    }

    #[test]
    fn a_job_runs_and_finishes_done() {
        let q = queue();
        let job = q.enqueue(JobKind::Plan, &"p".into(), &"d".into(), "Plan", quick()).expect("enqueue");
        wait_for(&q, &job.id, JobState::Done);
    }

    #[test]
    fn one_job_per_demo_is_refused_with_409() {
        let q = queue();
        let (hold_tx, hold_rx) = mpsc::channel::<()>();
        let job = q
            .enqueue(
                JobKind::Record,
                &"p".into(),
                &"d".into(),
                "Record",
                Box::new(move |_ctx| {
                    let _ = hold_rx.recv();
                    Ok(())
                }),
            )
            .expect("enqueue");
        let err = q.enqueue(JobKind::Plan, &"p".into(), &"d".into(), "Plan", quick()).expect_err("second job");
        assert_eq!(err.0.status, 409);
        hold_tx.send(()).expect("release");
        wait_for(&q, &job.id, JobState::Done);
    }

    #[test]
    fn jobs_run_one_at_a_time_in_order() {
        let q = queue();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let first = q
            .enqueue(
                JobKind::Plan,
                &"p".into(),
                &"a".into(),
                "first",
                Box::new(move |_ctx| {
                    let _ = gate_rx.recv();
                    Ok(())
                }),
            )
            .expect("first");
        let second = q.enqueue(JobKind::Plan, &"p".into(), &"b".into(), "second", quick()).expect("second");
        wait_for(&q, &first.id, JobState::Running);
        assert_eq!(wait_for_state(&q, &second.id), JobState::Queued);
        gate_tx.send(()).expect("release");
        wait_for(&q, &second.id, JobState::Done);
    }

    fn wait_for_state(q: &Queue, id: &str) -> JobState {
        q.list().into_iter().find(|j| j.id == id).map_or(JobState::Failed, |j| j.state)
    }

    #[test]
    fn a_waiting_job_frees_the_slot_for_the_next() {
        let q = queue();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (waited_tx, waited_rx) = mpsc::channel::<()>();
        let first = q
            .enqueue(
                JobKind::Record,
                &"p".into(),
                &"a".into(),
                "decides",
                Box::new(move |ctx| {
                    ctx.waiting(true, Some("Repair?"));
                    let _ = waited_tx.send(());
                    let _ = release_rx.recv();
                    ctx.waiting(false, None);
                    Ok(())
                }),
            )
            .expect("first");
        waited_rx.recv().expect("first is waiting");
        let second = q.enqueue(JobKind::Plan, &"p".into(), &"b".into(), "second", quick()).expect("second");
        wait_for(&q, &second.id, JobState::Done);
        release_tx.send(()).expect("release");
        wait_for(&q, &first.id, JobState::Done);
    }

    #[test]
    fn cancelling_a_queued_job_ends_it_without_running() {
        let q = queue();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let first = q
            .enqueue(
                JobKind::Plan,
                &"p".into(),
                &"a".into(),
                "first",
                Box::new(move |_ctx| {
                    let _ = gate_rx.recv();
                    Ok(())
                }),
            )
            .expect("first");
        let second = q.enqueue(JobKind::Plan, &"p".into(), &"b".into(), "second", quick()).expect("second");
        let cancelled = q.cancel(&second.id).expect("cancel");
        assert_eq!(cancelled.state, JobState::Cancelled);
        gate_tx.send(()).expect("release");
        wait_for(&q, &first.id, JobState::Done);
        assert_eq!(wait_for_state(&q, &second.id), JobState::Cancelled);
    }

    #[test]
    fn cancelling_a_running_job_stops_it_at_its_next_check() {
        let q = queue();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let job = q
            .enqueue(
                JobKind::Render,
                &"p".into(),
                &"a".into(),
                "render",
                Box::new(move |ctx| {
                    let _ = started_tx.send(());
                    loop {
                        ctx.check()?;
                        thread::sleep(Duration::from_millis(2));
                    }
                }),
            )
            .expect("enqueue");
        started_rx.recv().expect("started");
        q.cancel(&job.id).expect("cancel");
        wait_for(&q, &job.id, JobState::Cancelled);
    }

    #[test]
    fn a_failed_job_keeps_its_message_and_logs_are_tailed() {
        let q = queue();
        let job = q
            .enqueue(
                JobKind::Voice,
                &"p".into(),
                &"a".into(),
                "voice",
                Box::new(|ctx| {
                    for i in 0..250 {
                        ctx.log(&format!("line {i}"));
                    }
                    Err(d2d_types::Error::new("boom"))
                }),
            )
            .expect("enqueue");
        let failed = wait_for(&q, &job.id, JobState::Failed);
        assert_eq!(failed.error.as_deref(), Some("boom"));
        assert_eq!(failed.log.len(), LOG_TAIL);
        assert_eq!(failed.log.first().map(String::as_str), Some("line 50"));
    }

    #[test]
    fn finished_jobs_are_trimmed_to_fifty() {
        let q = queue();
        for i in 0..60 {
            let job = q.enqueue(JobKind::Plan, &"p".into(), &format!("d{i}"), "p", quick()).expect("enqueue");
            wait_for(&q, &job.id, JobState::Done);
        }
        // Trimming runs when a job is queued, so the list holds at most 50 finished plus the newest one.
        assert!(q.list().len() <= KEEP_FINISHED + 1, "kept {}", q.list().len());
    }

    #[test]
    fn listeners_see_each_change_and_may_query_the_queue() {
        let q = queue();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let qq = Arc::clone(&q);
        q.on_change(move |job| {
            // Calling back into the queue from a listener must not deadlock.
            let _ = qq.list().len();
            lock(&sink).push(job.state);
        });
        let job = q.enqueue(JobKind::Plan, &"p".into(), &"a".into(), "p", quick()).expect("enqueue");
        wait_for(&q, &job.id, JobState::Done);
        let states = lock(&seen).clone();
        assert_eq!(states.first(), Some(&JobState::Queued));
        assert_eq!(states.last(), Some(&JobState::Done));
    }
}
