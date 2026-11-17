//! Outputs of a Demo: MP4 (narration + one chapter per Step), SRT, Preview, Guide.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use d2d_types::plan::Plan;
use d2d_types::{Result, err};

use crate::ffmpeg::FfmpegPath;
use crate::voice::Clip;

/// A Step's place in the Recording, in seconds from its start.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEntry {
    pub start: f64,
    pub end: f64,
    /// Narration clip length.
    pub duration: f64,
    pub narration: String,
}

/// The joined video of all Takes, without sound, and where each Step sits in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub video_path: PathBuf,
    pub timeline: Vec<TimelineEntry>,
}

/// Total Preview length cap, seconds.
pub const PREVIEW_MAX: f64 = 12.0;
/// Default Preview width, px.
pub const PREVIEW_WIDTH: u32 = 720;

/// JavaScript's `Math.round`: halves go up.
fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

fn os(s: impl Into<OsString>) -> OsString {
    s.into()
}

fn check_lengths(rec: &Recording, clips: &[Clip]) -> Result<()> {
    if rec.timeline.is_empty() {
        return Err(err!("The Recording has no Steps"));
    }
    if clips.len() != rec.timeline.len() {
        return Err(err!("{} Narration clips for {} Steps", clips.len(), rec.timeline.len()));
    }
    Ok(())
}

/// Narration clips laid at their Step's start, muxed with the (already final) video; chapters per Step.
pub fn write_demo(ffmpeg: &FfmpegPath, rec: &Recording, clips: &[Clip], out: &Path, work_dir: &Path) -> Result<()> {
    check_lengths(rec, clips)?;
    let meta = work_dir.join("chapters.ffmeta");
    std::fs::write(&meta, chapters(&rec.timeline))?;
    let mut args: Vec<OsString> = vec![os("-i"), rec.video_path.clone().into()];
    for c in clips {
        args.extend([os("-i"), c.file.clone().into()]);
    }
    args.extend([os("-f"), os("ffmetadata"), os("-i"), meta.into()]);
    let mut graph: Vec<String> = rec
        .timeline
        .iter()
        .enumerate()
        .map(|(i, t)| {
            format!("[{}:a]aresample=48000,adelay={}:all=1[a{i}]", i + 1, js_round(t.start * 1000.0).max(0))
        })
        .collect();
    // An explicit length, not -shortest with an endless apad: ffmpeg 7 never finishes that with a copied video stream.
    let length = format!("{:.3}", ffmpeg.probe_duration(&rec.video_path)?);
    let inputs: String = (0..rec.timeline.len()).map(|i| format!("[a{i}]")).collect();
    graph.push(format!("{inputs}amix=inputs={}:duration=longest:normalize=0,apad=whole_dur={length}[aout]", rec.timeline.len()));
    args.extend(
        [
            "-filter_complex", &graph.join(";"), "-map", "0:v", "-map", "[aout]", "-map_chapters", &(clips.len() + 1).to_string(),
            "-t", &length, "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart",
        ]
        .map(os),
    );
    args.push(out.into());
    ffmpeg.run(args, "demo")
}

/// ffmetadata with one chapter per Step: from its start to the next Step's start (the last: its end).
pub fn chapters(timeline: &[TimelineEntry]) -> String {
    let esc = |s: &str| -> String {
        s.chars()
            .map(|c| match c {
                '\n' => " ".to_string(),
                '=' | ';' | '#' | '\\' => format!("\\{c}"),
                c => c.to_string(),
            })
            .collect()
    };
    let title = |s: &str| {
        if s.chars().count() > 60 {
            let cut: String = s.chars().take(57).collect();
            esc(&format!("{}…", cut.trim_end()))
        } else {
            esc(s)
        }
    };
    let mut out = String::from(";FFMETADATA1\n");
    for (i, t) in timeline.iter().enumerate() {
        let end = timeline.get(i + 1).map_or(t.end, |n| n.start);
        out.push_str(&format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}. {}\n",
            js_round(t.start * 1000.0),
            js_round(end * 1000.0),
            i + 1,
            title(&t.narration)
        ));
    }
    out
}

/// SubRip captions: each Narration shown from its Step's start for as long as it is spoken.
pub fn srt_text(timeline: &[TimelineEntry]) -> String {
    let ts = |s: f64| {
        let ms = js_round(s * 1000.0);
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    timeline
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{}\n{} --> {}\n{}\n", i + 1, ts(t.start), ts(t.start + t.duration), t.narration))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn write_srt(timeline: &[TimelineEntry], file: &Path) -> Result<()> {
    Ok(std::fs::write(file, srt_text(timeline))?)
}

/// The filter graph of the Preview: the opening moments of every Step, back to back, as a dithered palette GIF.
pub fn preview_graph(timeline: &[TimelineEntry], width: u32) -> String {
    let per = (PREVIEW_MAX / timeline.len() as f64).min(3.0).max(1.2);
    let parts: Vec<(f64, f64)> = timeline.iter().map(|t| (t.start, per.min(t.end - t.start))).collect();
    let mut graph: Vec<String> = parts
        .iter()
        .enumerate()
        .map(|(i, (s, d))| format!("[0:v]trim=start={s:.3}:duration={d:.3},setpts=PTS-STARTPTS[p{i}]"))
        .collect();
    let joined: String = (0..parts.len()).map(|i| format!("[p{i}]")).collect();
    graph.push(format!("{joined}concat=n={}:v=1:a=0,fps=10,scale={width}:-2:flags=lanczos,split[x][y]", parts.len()));
    graph.push("[x]palettegen=max_colors=128:stats_mode=diff[pal]".into());
    graph.push("[y][pal]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle".into());
    graph.join(";")
}

/// A short silent GIF: the opening moments of every Step (where its Actions happen), back to back,
/// small enough to play inline in a pull request.
pub fn write_preview(ffmpeg: &FfmpegPath, rec: &Recording, file: &Path, width: u32) -> Result<()> {
    if rec.timeline.is_empty() {
        return Err(err!("The Recording has no Steps"));
    }
    let args: Vec<OsString> = vec![
        os("-i"), rec.video_path.clone().into(), os("-filter_complex"), preview_graph(&rec.timeline, width).into(),
        os("-loop"), os("0"), file.into(),
    ];
    ffmpeg.run(args, "preview")
}

/// JavaScript's `encodeURI`: keeps letters, digits and `;,/?:@&=+$-_.!~*'()#`; everything else is %-escaped UTF-8.
fn encode_uri(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b";,/?:@&=+$-_.!~*'()#".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Markdown Guide: one screenshot per Step with its Narration as text. Images go in `<name>/` beside it
/// (`<name>.guide/` for a Demo's `<name>.guide.md`). A Step without a screenshot is text only.
pub fn write_guide(plan: &Plan, screenshots: &[Option<PathBuf>], file: &Path) -> Result<()> {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base = name.strip_suffix(".md").unwrap_or(&name).to_string();
    let dir = file.parent().unwrap_or(Path::new("")).join(&base);
    std::fs::create_dir_all(&dir)?;
    let mut lines = vec![format!("# {}", plan.title), String::new()];
    for (i, step) in plan.steps.iter().enumerate() {
        lines.push(format!("{}. {}", i + 1, step.narration));
        lines.push(String::new());
        if let Some(Some(shot)) = screenshots.get(i) {
            let shot_name = shot.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            std::fs::copy(shot, dir.join(&shot_name))?;
            lines.push(format!("   ![Step {}]({})", i + 1, encode_uri(&format!("{base}/{shot_name}"))));
            lines.push(String::new());
        }
    }
    Ok(std::fs::write(file, lines.join("\n"))?)
}

/// `.mp4` (any case) cut off the end of `out`.
fn without_mp4(out: &Path) -> String {
    let s = out.to_string_lossy().into_owned();
    if s.len() >= 4 && s.is_char_boundary(s.len() - 4) && s[s.len() - 4..].eq_ignore_ascii_case(".mp4") {
        s[..s.len() - 4].to_string()
    } else {
        s
    }
}

/// Demo, captions, Preview and Guide beside `out` (`.mp4`); returns the written paths in that order.
pub fn write_outputs(
    ffmpeg: &FfmpegPath,
    plan: &Plan,
    rec: &Recording,
    clips: &[Clip],
    screenshots: &[Option<PathBuf>],
    out: &Path,
    work_dir: &Path,
) -> Result<Vec<PathBuf>> {
    let base = without_mp4(out);
    let outputs = vec![
        out.to_path_buf(),
        PathBuf::from(format!("{base}.srt")),
        PathBuf::from(format!("{base}.preview.gif")),
        PathBuf::from(format!("{base}.guide.md")),
    ];
    write_demo(ffmpeg, rec, clips, out, work_dir)?;
    write_srt(&rec.timeline, &outputs[1])?;
    write_preview(ffmpeg, rec, &outputs[2], PREVIEW_WIDTH)?;
    write_guide(plan, screenshots, &outputs[3])?;
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(start: f64, end: f64, duration: f64, narration: &str) -> TimelineEntry {
        TimelineEntry { start, end, duration, narration: narration.into() }
    }

    #[test]
    fn srt_cues_follow_the_steps() {
        let t = [entry(0.25, 3.0, 2.0, "One."), entry(3.5, 6.0, 3725.5, "Two.")];
        assert_eq!(
            srt_text(&t),
            "1\n00:00:00,250 --> 00:00:02,250\nOne.\n\n2\n00:00:03,500 --> 01:02:09,000\nTwo.\n"
        );
    }

    #[test]
    fn chapters_run_to_the_next_step() {
        let t = [entry(0.25, 3.0, 2.0, "a=b; c#d \\ e\nf"), entry(3.5, 6.0, 1.0, &"x".repeat(80))];
        let m = chapters(&t);
        assert!(m.starts_with(";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=250\nEND=3500\ntitle=1. a\\=b\\; c\\#d \\\\ e f\n"));
        assert!(m.contains("START=3500\nEND=6000\ntitle=2. "));
        let title = m.lines().last().unwrap();
        assert_eq!(title.chars().count(), "title=2. ".len() + 58, "57 chars and an ellipsis");
        assert!(title.ends_with('…'));
    }

    #[test]
    fn preview_graph_caps_every_step() {
        let t: Vec<_> = (0..8).map(|i| entry(i as f64 * 5.0, i as f64 * 5.0 + 4.0, 3.0, "n")).collect();
        let g = preview_graph(&t, 720);
        assert!(g.starts_with("[0:v]trim=start=0.000:duration=1.500,setpts=PTS-STARTPTS[p0];"));
        assert!(g.contains("[p0][p1][p2][p3][p4][p5][p6][p7]concat=n=8:v=1:a=0,fps=10,scale=720:-2:flags=lanczos,split[x][y]"));
        // A Step shorter than its share contributes only what it has.
        let g = preview_graph(&[entry(1.0, 1.5, 1.0, "n")], 640);
        assert!(g.contains("trim=start=1.000:duration=0.500"));
        assert!(g.contains("scale=640:-2"));
    }

    #[test]
    fn uris_are_encoded_like_javascript() {
        assert_eq!(encode_uri("a b.guide/shot (1)é.png"), "a%20b.guide/shot%20(1)%C3%A9.png");
    }

    #[test]
    fn mp4_suffix_is_cut_in_any_case() {
        assert_eq!(without_mp4(Path::new("/o/demo.MP4")), "/o/demo");
        assert_eq!(without_mp4(Path::new("/o/demo")), "/o/demo");
    }
}
