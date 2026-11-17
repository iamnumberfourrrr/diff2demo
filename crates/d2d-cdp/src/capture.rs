//! Recording capture via the CDP screencast. Works for every browser source: the frames come from the page's own
//! compositor output, not from a window grab. Port of `packages/core/src/engine/capture.ts`.
//!
//! Frames arrive only on repaint, so the first one is pulled with a cursor nudge. Cuts (paused stretches of a
//! Step) leave frames out of the video: the frame painted during a cut is held and written when filming resumes, so
//! the video jumps straight to the current screen.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use d2d_types::util::base64_decode;
use d2d_types::{Result, err};
use serde_json::json;

use crate::actor::Cutter;
use crate::cdp::{Session, SubId};
use crate::page::Page;

/// Wall clock in seconds. Frames carry it so cut time can be subtracted from the video timeline.
fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

struct Frame {
    file: PathBuf,
    /// Seconds on the wall clock, minus the cut time before this frame.
    t: f64,
}

#[derive(Default)]
struct State {
    frames: Vec<Frame>,
    /// Seconds left out of the video by cuts so far.
    cut_total: f64,
    /// Wall clock when the current cut began, or `None` while filming.
    cut_since: Option<f64>,
    /// The newest frame painted during the current cut: what the screen shows when filming resumes.
    held: Option<Vec<u8>>,
    /// The frame handler, removed when capture stops. `None` once stopped.
    sub: Option<SubId>,
}

/// A running screencast of one page. Cheap to clone: the actor, the recorder and the cutter share it.
#[derive(Clone)]
pub struct Screencast {
    inner: Arc<Mutex<State>>,
    dir: Arc<PathBuf>,
    /// Wall clock of the first frame: the video starts there.
    t0: f64,
    /// The page's extra CDP session (a second flat session on the same target, as in Playwright's `newCDPSession`).
    session: Session,
}

impl Screencast {
    /// Starts the screencast of `page` into `dir` (created). Errors if the page paints no frame within ~3 s.
    pub fn start(page: &Page, dir: &Path) -> Result<Screencast> {
        fs::create_dir_all(dir).map_err(|e| err!("{}: {e}", dir.display()))?;
        let session = page.session.conn.attach(&page.target_id)?;
        let state = Arc::new(Mutex::new(State::default()));
        let dir = Arc::new(dir.to_path_buf());
        let sc = Screencast { inner: Arc::clone(&state), dir: Arc::clone(&dir), t0: 0.0, session: session.clone() };

        // The handler runs on the reader thread: it writes one small file and acks, nothing that waits on the wire.
        let handler_state = Arc::clone(&state);
        let handler_dir = Arc::clone(&dir);
        let sub = session.on("Page.screencastFrame", move |conn, ev| {
            let data = ev.params.get("data").and_then(|v| v.as_str()).and_then(base64_decode);
            if let Some(data) = data {
                let mut st = lock(&handler_state);
                if st.cut_since.is_some() {
                    st.held = Some(data);
                } else {
                    push(&mut st, &handler_dir, &data);
                }
            }
            if let Some(sid) = ev.params.get("sessionId") {
                conn.fire(ev.session_id.as_deref(), "Page.screencastFrameAck", json!({"sessionId": sid}));
            }
        });
        lock(&state).sub = Some(sub);

        let started = session.call("Page.startScreencast", json!({"format": "jpeg", "quality": 92, "everyNthFrame": 1}));
        let mut sc = sc;
        if let Err(e) = started {
            sc.close();
            return Err(e);
        }
        // Frames only arrive on repaint: nudge the cursor so the clock can start.
        for i in 0..60 {
            if !lock(&state).frames.is_empty() {
                break;
            }
            let nudge = format!(
                "(() => {{ const p = window.__d2d_pos || {{ x: {i}, y: {i} }}; \
                 if (window.__d2d) window.__d2d.cursor(p.x, p.y); }})()"
            );
            let _ = page.evaluate(&nudge);
            thread::sleep(Duration::from_millis(50));
        }
        let t0 = match lock(&state).frames.first() {
            Some(f) => f.t,
            None => {
                sc.close();
                return Err(err!("Screencast produced no frames"));
            }
        };
        sc.t0 = t0;
        Ok(sc)
    }

    /// Seconds of video so far (cut time excluded).
    pub fn now(&self) -> f64 {
        let st = lock(&self.inner);
        st.cut_since.unwrap_or_else(wall) - st.cut_total - self.t0
    }

    /// Stops capture and throws the frames away: a failed Step is never filmed.
    pub fn discard(&self) {
        self.close();
        let _ = fs::remove_dir_all(&*self.dir);
    }

    /// Stops capture and encodes the frames (each held until the next) into a silent H.264 MP4 at `out`.
    /// `out_width` downscales the video (never upscales); `width`/`height` is the viewport, which is the top-left of
    /// the tab surface an attached browser delivers.
    pub fn stop(&self, out: &Path, ffmpeg: &Path, width: u32, height: u32, out_width: Option<u32>) -> Result<()> {
        self.close();
        let result = self.encode(out, ffmpeg, width, height, out_width);
        let _ = fs::remove_dir_all(&*self.dir);
        result
    }

    fn encode(&self, out: &Path, ffmpeg: &Path, width: u32, height: u32, out_width: Option<u32>) -> Result<()> {
        let (frames, end) = {
            let st = lock(&self.inner);
            let end = st.cut_since.unwrap_or_else(wall) - st.cut_total;
            let frames: Vec<(PathBuf, f64)> = st.frames.iter().map(|f| (f.file.clone(), f.t)).collect();
            (frames, end)
        };
        let Some(last) = frames.last() else { return Err(err!("Screencast has no frames to encode")) };
        // ffconcat: each frame is shown for the time until the next one; the last frame is repeated so it counts.
        let list = self.dir.join("frames.ffconcat");
        let esc = |f: &Path| format!("file '{}'", f.display().to_string().replace('\'', "'\\''"));
        let mut lines = vec!["ffconcat version 1.0".to_string()];
        for (i, (file, t)) in frames.iter().enumerate() {
            let next = frames.get(i + 1).map_or(end, |f| f.1);
            lines.push(esc(file));
            lines.push(format!("duration {:.4}", (next - t).max(0.001)));
        }
        lines.push(esc(&last.0));
        fs::write(&list, lines.join("\n")).map_err(|e| err!("{}: {e}", list.display()))?;

        // Attached tabs deliver the whole tab surface: keep the viewport (top-left), then downscale (never up).
        let ow = out_width.filter(|&w| w > 0).unwrap_or(width).min(width);
        let ow = ow - (ow % 2);
        let vf = format!(
            "crop='min(iw,{width})':'min(ih,{height})':0:0,fps=30,scale={ow}:-2:flags=lanczos,setsar=1,format=yuv420p"
        );
        let output = Command::new(ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i"])
            .arg(&list)
            .args(["-vf", &vf, "-c:v", "libx264", "-preset", "medium", "-crf", "16", "-tune", "stillimage"])
            .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"])
            .arg(out)
            .output()
            .map_err(|e| err!("ffmpeg (frames) failed to start: {e}"))?;
        if !output.status.success() {
            return Err(err!("ffmpeg (frames) failed: {}", String::from_utf8_lossy(&output.stderr)));
        }
        Ok(())
    }

    /// Stops the screencast and removes the frame handler and the extra session. Idempotent.
    fn close(&self) {
        let sub = lock(&self.inner).sub.take();
        let Some(sub) = sub else { return };
        self.session.conn.off(sub);
        let _ = self.session.call("Page.stopScreencast", json!({}));
        if let Some(id) = &self.session.id {
            let _ = self.session.conn.browser().call("Target.detachFromTarget", json!({"sessionId": id}));
        }
    }
}

impl Cutter for Screencast {
    /// Leaves what follows out of the video until `resume`.
    fn cut(&self) {
        let mut st = lock(&self.inner);
        if st.cut_since.is_none() {
            st.cut_since = Some(wall());
        }
    }

    /// Films again. The video jumps straight to the current screen.
    fn resume(&self) {
        let mut st = lock(&self.inner);
        let Some(since) = st.cut_since.take() else { return };
        st.cut_total += wall() - since;
        if let Some(held) = st.held.take() {
            push(&mut st, &self.dir, &held);
        }
    }
}

/// Writes one frame as `f00000.jpg`, `f00001.jpg`, … and stamps it on the cut-adjusted wall clock.
fn push(st: &mut State, dir: &Path, data: &[u8]) {
    let file = dir.join(format!("f{:05}.jpg", st.frames.len()));
    if fs::write(&file, data).is_ok() {
        st.frames.push(Frame { file, t: wall() - st.cut_total });
    }
}

/// Locks, recovering from poisoning: a panicked handler must not hide the frames captured so far.
fn lock(m: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
