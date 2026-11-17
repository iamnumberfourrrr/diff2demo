//! ffmpeg is a prerequisite, never bundled: the binary is found at run time and everything the program learns
//! about media (length, frame size, encoders) is read from ffmpeg's own banner, so no `ffprobe` is needed.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use d2d_types::user::user_dir;
use d2d_types::util::{display_path, is_executable, which};
use d2d_types::{Error, Result, err};

/// Where ffmpeg lives. A small value: other crates take it as a parameter instead of looking it up themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FfmpegPath(PathBuf);

/// Size and length of a video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    /// Seconds.
    pub duration: f64,
}

/// What `diff2demo doctor` needs to know about the encoders of this ffmpeg build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoders {
    pub libx264: bool,
    pub aac: bool,
}

const NOT_FOUND: &str = "ffmpeg was not found. Run `diff2demo setup` to fetch it, or install ffmpeg \
(for example `brew install ffmpeg`) so that it is on PATH, or point DIFF2DEMO_FFMPEG at the binary.";

impl FfmpegPath {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        FfmpegPath(path.into())
    }

    /// `$DIFF2DEMO_FFMPEG`, else `<user dir>/bin/ffmpeg` (what `diff2demo setup` fetches), else `ffmpeg` on PATH.
    pub fn resolve() -> Result<Self> {
        if let Some(p) = std::env::var_os("DIFF2DEMO_FFMPEG").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(p);
            return if is_executable(&p) {
                Ok(FfmpegPath(p))
            } else {
                Err(err!("DIFF2DEMO_FFMPEG is set to {} but that is not an executable file", display_path(&p)))
            };
        }
        let fetched = user_dir().join("bin").join("ffmpeg");
        if is_executable(&fetched) {
            return Ok(FfmpegPath(fetched));
        }
        which("ffmpeg").map(FfmpegPath).ok_or_else(|| Error::new(NOT_FOUND))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Runs ffmpeg quietly (`-y -hide_banner -loglevel error`); the error carries its stderr. `what` names the job.
    pub fn run<I, S>(&self, args: I, what: &str) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let out = Command::new(&self.0)
            .args(["-y", "-hide_banner", "-loglevel", "error"])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| err!("ffmpeg ({what}) could not start {}: {e}", display_path(&self.0)))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(err!("ffmpeg ({what}) failed: {}", String::from_utf8_lossy(&out.stderr)))
        }
    }

    /// ffmpeg's banner for `file` (its stderr: ffmpeg exits non-zero without an output, which is fine here).
    pub fn banner(&self, file: &Path) -> Result<String> {
        let out = Command::new(&self.0)
            .args(["-hide_banner", "-i"])
            .arg(file)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| err!("could not start ffmpeg {}: {e}", display_path(&self.0)))?;
        Ok(String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// Audio (or video) length in seconds, from the `Duration:` banner.
    pub fn probe_duration(&self, file: &Path) -> Result<f64> {
        parse_duration(&self.banner(file)?).ok_or_else(|| err!("Could not read duration of {}", file.display()))
    }

    /// Size and length of a video, read from ffmpeg's banner.
    pub fn probe_video(&self, file: &Path) -> Result<VideoInfo> {
        let banner = self.banner(file)?;
        match (parse_duration(&banner), parse_size(&banner)) {
            (Some(duration), Some((width, height))) => Ok(VideoInfo { width, height, duration }),
            _ => Err(err!("Could not read the video {}", file.display())),
        }
    }

    /// Which encoders this ffmpeg has that the Demo needs: H.264 for recordings, AAC for the narration.
    pub fn encoders(&self) -> Result<Encoders> {
        let out = Command::new(&self.0)
            .args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| err!("could not start ffmpeg {}: {e}", display_path(&self.0)))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let has = |name: &str| text.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
        Ok(Encoders { libx264: has("libx264"), aac: has("aac") })
    }
}

/// [`FfmpegPath::run`] on a path.
pub fn ffmpeg<I, S>(bin: &FfmpegPath, args: I, what: &str) -> Result<()>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    bin.run(args, what)
}

/// [`FfmpegPath::probe_video`] on a path.
pub fn probe_video(bin: &FfmpegPath, file: &Path) -> Result<VideoInfo> {
    bin.probe_video(file)
}

/// [`FfmpegPath::probe_duration`] on a path.
pub fn probe_duration(bin: &FfmpegPath, file: &Path) -> Result<f64> {
    bin.probe_duration(file)
}

/// [`FfmpegPath::encoders`] on a path.
pub fn ffmpeg_encoders(bin: &FfmpegPath) -> Result<Encoders> {
    bin.encoders()
}

/// `Duration: 00:00:03.50` anywhere in a banner, as seconds.
pub fn parse_duration(banner: &str) -> Option<f64> {
    let rest = banner[banner.find("Duration:")? + "Duration:".len()..].trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.')).unwrap_or(rest.len());
    let mut parts = rest[..end].split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || h.is_empty() || m.is_empty() || s.is_empty() {
        return None;
    }
    Some(h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?)
}

/// The first `WxH` (2 to 5 digits each) after a `Video:` marker, as a whole word, so hex codec tags like
/// `0x31637661` and sample aspect ratios are skipped.
pub fn parse_size(banner: &str) -> Option<(u32, u32)> {
    let rest = &banner[banner.find("Video:")? + "Video:".len()..];
    rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).find_map(|word| {
        let (w, h) = word.split_once('x')?;
        let ok = |s: &str| (2..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        if !(ok(w) && ok(h)) {
            return None;
        }
        Some((w.parse().ok()?, h.parse().ok()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BANNER: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':\n  Duration: 01:02:03.50, start: 0.000000, bitrate: 52 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 1280x720 [SAR 1:1 DAR 16:9], 50 kb/s, 25 fps\n";

    #[test]
    fn reads_duration_and_size() {
        assert_eq!(parse_duration(BANNER), Some(3723.5));
        assert_eq!(parse_size(BANNER), Some((1280, 720)));
    }

    #[test]
    fn rejects_banners_without_them() {
        assert_eq!(parse_duration("Duration: N/A, bitrate: N/A"), None);
        assert_eq!(parse_duration("nothing"), None);
        assert_eq!(parse_size("Audio: aac, 44100 Hz"), None);
        // A 6-digit run is not a size.
        assert_eq!(parse_size("Video: x, 123456x789"), None);
    }
}
