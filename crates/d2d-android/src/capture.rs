//! Video of one Take: `screenrecord` writes an MP4 on the device, which is pulled when the Take ends. Taps and
//! highlight rings cannot be drawn inside an app, so they are logged with their time and drawn by ffmpeg; cut
//! waits are logged the same way and left out when encoding.

use std::path::Path;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use d2d_cdp::actor::Cutter;
use d2d_types::plan::Rect;
use d2d_types::{Result, err};

use crate::adb::Shell;

/// What ffmpeg draws over the recording. Times are seconds on the recording's own clock (cuts included).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// A tap at a point, device px.
    pub taps: Vec<(f64, f64, f64)>,
    /// A ring around a rectangle from `t0` to `t1`, device px.
    pub rings: Vec<(f64, f64, Rect)>,
    /// Spans left out of the video.
    pub cuts: Vec<(f64, f64)>,
}

/// How long a tap's mark stays, seconds.
const TAP_MARK: f64 = 0.35;
/// Radius of the tap mark, as a share of the screen width.
const TAP_RADIUS: f64 = 0.035;
/// The device writes its file a moment after it is told to stop.
const STOP_WAIT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    started: Option<Instant>,
    cut_since: Option<f64>,
    overlay: Overlay,
    child: Option<Child>,
    stopped: bool,
}

/// A recording in progress. Clones share it: the driver logs taps into it while the run cuts and stops it.
#[derive(Clone)]
pub struct ScreenRecord {
    remote: Arc<String>,
    state: Arc<Mutex<State>>,
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ScreenRecord {
    /// Starts `screenrecord` into a file named for `id` on the device.
    pub fn start(shell: &dyn Shell, id: &str) -> Result<ScreenRecord> {
        let remote = format!("/sdcard/Download/d2d-{id}.mp4");
        let cmd = format!("screenrecord --time-limit 180 --bit-rate 12000000 {remote}");
        let child = shell.spawn_shell(&cmd)?;
        let st = State { started: Some(Instant::now()), child, ..State::default() };
        Ok(ScreenRecord { remote: Arc::new(remote), state: Arc::new(Mutex::new(st)) })
    }

    /// Seconds since the recording started.
    fn raw_now(st: &State) -> f64 {
        st.started.map_or(0.0, |s| s.elapsed().as_secs_f64())
    }

    /// Seconds of video so far: the time since the start, less what is cut.
    pub fn now(&self) -> f64 {
        let st = lock(&self.state);
        let raw = st.cut_since.unwrap_or_else(|| Self::raw_now(&st));
        raw - st.overlay.cuts.iter().map(|(a, b)| b - a).sum::<f64>()
    }

    /// Logs a tap at (`x`, `y`) device px, now.
    pub fn tap(&self, x: f64, y: f64) {
        let mut st = lock(&self.state);
        let t = Self::raw_now(&st);
        st.overlay.taps.push((t, x, y));
    }

    /// Logs a ring around `rect` from now for `secs`.
    pub fn ring(&self, rect: Rect, secs: f64) {
        let mut st = lock(&self.state);
        let t = Self::raw_now(&st);
        st.overlay.rings.push((t, t + secs, rect));
    }

    pub fn overlay(&self) -> Overlay {
        lock(&self.state).overlay.clone()
    }

    /// Stops recording on the device and waits for it to finish writing.
    fn halt(&self, shell: &dyn Shell) {
        let child = {
            let mut st = lock(&self.state);
            if st.stopped {
                return;
            }
            st.stopped = true;
            st.child.take()
        };
        let _ = shell.shell("pkill -INT screenrecord");
        if let Some(mut c) = child {
            let end = Instant::now() + STOP_WAIT;
            while Instant::now() < end {
                if matches!(c.try_wait(), Ok(Some(_))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
        // screenrecord closes the MP4 after the signal; give the file a moment to be complete.
        std::thread::sleep(Duration::from_millis(400));
    }

    /// Stops and throws the video away: a failed Step is never filmed.
    pub fn discard(&self, shell: &dyn Shell) {
        self.halt(shell);
        let _ = shell.shell(&format!("rm -f {}", self.remote));
    }

    /// Stops, pulls the video and encodes it to `out` with the overlay drawn and cuts left out.
    pub fn stop(&self, shell: &dyn Shell, out: &Path, ffmpeg: &Path, screen: (u32, u32), out_width: Option<u32>) -> Result<()> {
        self.halt(shell);
        let raw = out.with_extension("device.mp4");
        let raw_s = raw.to_string_lossy().into_owned();
        let pulled = shell.adb(&["pull", &self.remote, &raw_s]);
        let _ = shell.shell(&format!("rm -f {}", self.remote));
        pulled.map_err(|e| err!("Couldn't copy the recording off the device: {e}"))?;
        let vf = filter(&self.overlay(), screen, out_width);
        let output = Command::new(ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i", &raw_s, "-an", "-vf", &vf])
            .args(["-c:v", "libx264", "-preset", "medium", "-crf", "18"])
            .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"])
            .arg(out)
            .output()
            .map_err(|e| err!("ffmpeg (device video) failed to start: {e}"));
        let _ = std::fs::remove_file(&raw);
        let output = output?;
        if !output.status.success() {
            return Err(err!("ffmpeg (device video) failed: {}", String::from_utf8_lossy(&output.stderr)));
        }
        Ok(())
    }
}

impl Cutter for ScreenRecord {
    fn cut(&self) {
        let mut st = lock(&self.state);
        if st.cut_since.is_none() {
            st.cut_since = Some(Self::raw_now(&st));
        }
    }

    fn resume(&self) {
        let mut st = lock(&self.state);
        if let Some(a) = st.cut_since.take() {
            let b = Self::raw_now(&st);
            st.overlay.cuts.push((a, b));
        }
    }
}

/// The ffmpeg filter: constant 30 fps, the marks, the cuts, then the output size (never upscaled).
pub fn filter(o: &Overlay, screen: (u32, u32), out_width: Option<u32>) -> String {
    let mut f = vec!["fps=30".to_string()];
    let r = (f64::from(screen.0) * TAP_RADIUS).round().max(8.0);
    for (t, x, y) in &o.taps {
        f.push(format!(
            "drawbox=x={:.0}:y={:.0}:w={:.0}:h={:.0}:color=white@0.45:t=fill:enable='between(t,{t:.3},{:.3})'",
            x - r,
            y - r,
            2.0 * r,
            2.0 * r,
            t + TAP_MARK
        ));
    }
    let thick = (f64::from(screen.0) / 180.0).round().max(3.0);
    for (t0, t1, rect) in &o.rings {
        f.push(format!(
            "drawbox=x={:.0}:y={:.0}:w={:.0}:h={:.0}:color=0x3B82F6@0.95:t={thick:.0}:enable='between(t,{t0:.3},{t1:.3})'",
            rect.x - thick,
            rect.y - thick,
            rect.width + 2.0 * thick,
            rect.height + 2.0 * thick
        ));
    }
    if !o.cuts.is_empty() {
        let spans: Vec<String> = o.cuts.iter().map(|(a, b)| format!("between(t,{a:.3},{b:.3})")).collect();
        f.push(format!("select='not({})'", spans.join("+")));
        f.push("setpts=N/30/TB".into());
    }
    let ow = out_width.filter(|&w| w > 0).unwrap_or(screen.0).min(screen.0);
    f.push(format!("scale={}:-2:flags=lanczos", ow - ow % 2));
    f.push("setsar=1,format=yuv420p".into());
    f.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_draws_marks_and_drops_cuts() {
        let o = Overlay {
            taps: vec![(1.0, 540.0, 1200.0)],
            rings: vec![(2.0, 3.5, Rect { x: 10.0, y: 20.0, width: 100.0, height: 50.0 })],
            cuts: vec![(4.0, 6.0)],
        };
        let f = filter(&o, (1080, 2400), Some(720));
        assert!(f.starts_with("fps=30,"), "{f}");
        assert!(f.contains("drawbox=x=502:y=1162:w=76:h=76:color=white@0.45:t=fill:enable='between(t,1.000,1.350)'"), "{f}");
        assert!(f.contains("drawbox=x=4:y=14:w=112:h=62:color=0x3B82F6@0.95:t=6:enable='between(t,2.000,3.500)'"), "{f}");
        assert!(f.contains("select='not(between(t,4.000,6.000))',setpts=N/30/TB"), "{f}");
        assert!(f.ends_with("scale=720:-2:flags=lanczos,setsar=1,format=yuv420p"), "{f}");
    }

    #[test]
    fn output_is_never_upscaled() {
        assert!(filter(&Overlay::default(), (720, 1600), Some(1920)).contains("scale=720:-2"));
    }
}
