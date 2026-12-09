//! The Studio: the local web app that plans, records and renders Demos (TS `packages/studio/server`).
//!
//! It runs on synchronous threads: one per job, one per HTTP connection, one reaper for idle Live Pages. All engine
//! work goes through the [`engine::Engine`] trait, so this crate never links the browser, ffmpeg or the planner.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use d2d_http::{HttpError, HttpResult, Request, Server};
use d2d_types::util::Log;
use d2d_types::{err, Error, Result};

pub mod config_watch;
pub mod engine;
pub mod git;
pub mod jobs;
pub mod live;
pub mod pipelines;
pub mod routes;
pub mod store;
pub mod takes;
pub mod ui;
pub mod util;
#[cfg(feature = "testing")]
pub mod testing;

use config_watch::ConfigWatcher;
use engine::Engine;
use jobs::{Bus, Queue};
use live::LiveHub;
use pipelines::{config_changed, Env};
use routes::Studio;
use util::{first_line, Clock};

/// How the Studio starts: where it listens, which repositories it registers, where its log lines go.
pub struct StudioOptions {
    /// Port on 127.0.0.1; 0 picks a free one (see [`StudioHandle::url`]).
    pub port: u16,
    /// Repositories to register before serving; already-registered ones are skipped.
    pub repos: Vec<String>,
    pub log: Log,
    pub engine: Arc<dyn Engine>,
}

/// A running Studio. [`StudioHandle::close`] stops it; dropping the handle leaves it running.
pub struct StudioHandle {
    /// `http://127.0.0.1:<port>/`, with the port the server actually bound.
    pub url: String,
    studio: Arc<Studio>,
    server: Server,
    stop: Arc<AtomicBool>,
}

/// Starts the Studio on 127.0.0.1. Repositories in the registry get a config watcher; interrupted Demos are settled.
pub fn start_studio(o: StudioOptions) -> Result<StudioHandle> {
    let log = o.log;
    if !o.repos.is_empty() {
        let mut reg = store::read_registry()?;
        for repo in &o.repos {
            let path = util::resolve(repo).to_string_lossy().into_owned();
            if !reg.contains(&path) {
                reg.push(path);
            }
        }
        store::write_registry(&reg)?;
    }

    let bus = Arc::new(Bus::default());
    let env = Arc::new(Env::new(o.engine.clone(), bus.clone()));
    let queue = Queue::new(bus.clone());
    let watch_env = env.clone();
    let watch_log = log.clone();
    let watcher = ConfigWatcher::start(move |repo| {
        if let Err(e) = config_changed(&watch_env, repo) {
            watch_log(&format!("✗ config {repo}: {}", first_line(&e.0)));
        }
    })
    .map_err(|e| err!("cannot watch the repository configs: {e}"))?;
    let live = LiveHub::new(o.engine.clone(), env.clone(), bus.clone(), queue.clone(), Clock::system());
    let studio = Arc::new(Studio {
        engine: o.engine,
        env: env.clone(),
        bus: bus.clone(),
        queue,
        live: live.clone(),
        watcher,
        logins: Mutex::new(HashMap::new()),
        teaching: Mutex::new(HashMap::new()),
    });
    for repo in store::read_registry()? {
        studio.watcher.watch(&repo);
    }
    let recovered = store::recover_interrupted()?;
    if recovered > 0 {
        log(&format!(
            "  {recovered} Demo(s) were mid-job when the Studio last stopped; their state was settled."
        ));
    }

    let router = routes::router(&studio);
    let fallback = |req: &Request| -> HttpResult {
        if req.path.starts_with("/api/") {
            return Err(HttpError::not_found(format!("No route {} {}", req.method, req.path)));
        }
        if let Some(rel) = req.path.strip_prefix("/media/") {
            return d2d_http::serve_file(&store::studio_dir(), rel);
        }
        ui::serve_ui(req)
    };
    let server = Server::start(o.port, d2d_http::handler(router, fallback))
        .map_err(|e| Error(format!("cannot listen on 127.0.0.1:{}: {e}", o.port)))?;
    let url = format!("http://127.0.0.1:{}/", server.port);

    // Idle Live Pages close on their own; the reaper checks about once a second and stops with the handle.
    let stop = Arc::new(AtomicBool::new(false));
    let (reaper_live, reaper_stop) = (live, stop.clone());
    thread::spawn(move || {
        while !reaper_stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_secs(1));
            reaper_live.sweep();
        }
    });

    Ok(StudioHandle { url, studio, server, stop })
}

impl StudioHandle {
    /// Stops the Studio: Live Pages and Target Apps end, the config watcher and event streams close, then the server.
    pub fn close(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.studio.live.close_all();
        self.studio.close_teaching();
        self.studio.watcher.close();
        self.studio.env.stop_apps();
        self.studio.bus.close();
        self.server.close();
    }
}
