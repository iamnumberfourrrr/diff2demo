//! Notices `diff2demo.config.json` edits made outside the Studio (an editor, a git checkout), so open Demos never show
//! or use a stale config. A port of `config-watch.ts`.
//!
//! The TypeScript uses OS file events. This polls each watched folder's config file for a changed modification time
//! or size instead: no dependency, and editors that replace the file (write a temp file, then rename) still change
//! the fingerprint. A change fires once the file has been stable for 200 ms, as the TypeScript settle timer does.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use d2d_types::config::CONFIG_FILE;

use crate::util::lock;

const POLL: Duration = Duration::from_millis(100);
const SETTLE: Duration = Duration::from_millis(200);

/// `None` when the file is missing; otherwise its modification time (when the platform gives one) and size.
type Print = Option<(Option<SystemTime>, u64)>;

fn fingerprint(repo: &str) -> Print {
    let meta = fs::metadata(Path::new(repo).join(CONFIG_FILE)).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

struct Watched {
    print: Print,
    /// When the file last changed and has not yet settled; `None` once it has fired.
    changed_at: Option<Instant>,
}

struct Shared {
    watched: std::sync::Mutex<HashMap<String, Watched>>,
    stop: AtomicBool,
}

pub struct ConfigWatcher {
    shared: Arc<Shared>,
}

impl ConfigWatcher {
    /// Starts the polling thread. `on_change` runs on that thread with the repo's path.
    pub fn start(on_change: impl Fn(&str) + Send + Sync + 'static) -> io::Result<ConfigWatcher> {
        let shared = Arc::new(Shared { watched: std::sync::Mutex::new(HashMap::new()), stop: AtomicBool::new(false) });
        let loop_shared = Arc::clone(&shared);
        thread::Builder::new().name("config-watch".into()).spawn(move || {
            while !loop_shared.stop.load(Ordering::SeqCst) {
                thread::sleep(POLL);
                let fire = {
                    let mut watched = lock(&loop_shared.watched);
                    let now = Instant::now();
                    let mut fire = Vec::new();
                    for (repo, entry) in watched.iter_mut() {
                        let print = fingerprint(repo);
                        if print != entry.print {
                            entry.print = print;
                            entry.changed_at = Some(now);
                        }
                        if entry.changed_at.is_some_and(|at| now.duration_since(at) >= SETTLE) {
                            entry.changed_at = None;
                            fire.push(repo.clone());
                        }
                    }
                    fire
                };
                for repo in fire {
                    on_change(&repo);
                }
            }
        })?;
        Ok(ConfigWatcher { shared })
    }

    /// Watches a repo's folder. A folder that is missing is skipped: it still works, just not live-updated.
    pub fn watch(&self, repo: &str) {
        if !Path::new(repo).is_dir() {
            return;
        }
        lock(&self.shared.watched)
            .entry(repo.to_string())
            .or_insert_with(|| Watched { print: fingerprint(repo), changed_at: None });
    }

    pub fn unwatch(&self, repo: &str) {
        lock(&self.shared.watched).remove(repo);
    }

    /// Stops the polling thread at its next tick.
    pub fn close(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        lock(&self.shared.watched).clear();
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_settled_config_edit_fires_once_and_quiet_folders_do_not() {
        let dir = std::env::temp_dir().join(format!("d2d-cfgwatch-{}", crate::util::random_hex(6).expect("name")));
        fs::create_dir_all(&dir).expect("temp folder");
        let repo = dir.to_string_lossy().to_string();
        let (tx, rx) = mpsc::channel::<String>();
        let watcher = ConfigWatcher::start(move |r| {
            let _ = tx.send(r.to_string());
        })
        .expect("watcher starts");
        watcher.watch(&repo);

        // Nothing changes: nothing fires.
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err());

        fs::write(dir.join(CONFIG_FILE), "{}\n").expect("write config");
        let fired = rx.recv_timeout(Duration::from_secs(5)).expect("the edit fires");
        assert_eq!(fired, repo);
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "fires once per edit");

        watcher.unwatch(&repo);
        fs::write(dir.join(CONFIG_FILE), "{\"x\":1}\n").expect("edit");
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "unwatched folders are silent");
        let _ = fs::remove_dir_all(&dir);
    }
}
