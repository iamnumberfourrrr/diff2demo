//! narrate + write_outputs with a real ffmpeg and a fake voice that makes sine tones.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use d2d_media::{
    Clip, FfmpegPath, Recording, TimelineEntry, VoiceProvider, narrate, narrate_clip, write_outputs,
};
use d2d_types::config::{VoiceConfig, VoiceProviderId};
use d2d_types::plan::{Plan, Step};
use d2d_types::util::{null_log, Cancel};
use d2d_types::Result;

/// A fake voice: a sine tone as long as the text is (0.1 s a character, at least 1 s), counting its calls.
struct SineVoice {
    ffmpeg: FfmpegPath,
    calls: std::sync::atomic::AtomicUsize,
}

impl SineVoice {
    fn new(ffmpeg: FfmpegPath) -> Self {
        SineVoice { ffmpeg, calls: Default::default() }
    }
    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl VoiceProvider for SineVoice {
    fn id(&self) -> VoiceProviderId {
        VoiceProviderId::Say
    }
    fn synthesize(&self, text: &str, base: &Path) -> Result<Clip> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let secs = (text.chars().count() as f64 * 0.1).max(1.0);
        let mut name = base.as_os_str().to_owned();
        name.push(".wav");
        let file = PathBuf::from(name);
        self.ffmpeg.run(
            ["-f", "lavfi", "-i", &format!("sine=frequency=440:duration={secs}"), &file.display().to_string()],
            "sine",
        )?;
        let duration = self.ffmpeg.probe_duration(&file)?;
        Ok(Clip { file, duration })
    }
}

fn cfg() -> VoiceConfig {
    VoiceConfig { provider: VoiceProviderId::Say, voice: Some("Fake".into()), model: None, speed: None }
}

fn plan(narrations: &[&str]) -> Plan {
    let mut p = Plan::new("Checkout flow", "/");
    p.steps = narrations.iter().map(|n| Step { narration: n.to_string(), actions: vec![] }).collect();
    p
}

#[test]
fn narrate_makes_one_clip_per_step_and_shares_repeats() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let dir = temp_dir("narrate");
    let voice = SineVoice::new(ff);
    let p = plan(&["Ten chars!", "A longer line of words.", "Ten chars!"]);
    let clips = narrate(&p, &voice, &cfg(), &dir, None, &null_log(), &Cancel::new()).expect("narrate");
    assert_eq!(clips.len(), 3);
    assert_eq!(voice.calls(), 2, "the repeated line is synthesized once");
    assert_eq!(clips[0], clips[2]);
    assert!((clips[0].duration - 1.0).abs() < 0.1 && (clips[1].duration - 2.3).abs() < 0.1, "{clips:?}");
    assert!(clips.iter().all(|c| c.file.starts_with(&dir)));
}

#[test]
fn narrate_stops_when_cancelled() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let cancel = Cancel::new();
    cancel.cancel();
    let voice = SineVoice::new(ff);
    let e = narrate(&plan(&["a"]), &voice, &cfg(), &temp_dir("cancel"), None, &null_log(), &cancel).unwrap_err();
    assert_eq!(e.0, "Cancelled");
    assert_eq!(voice.calls(), 0);
}

#[test]
fn the_cache_reuses_audio_for_identical_requests_only() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let (dir, cache) = (temp_dir("cache"), temp_dir("cache-store"));
    let voice = SineVoice::new(ff);
    let first = narrate_clip(&voice, &cfg(), "Hello cache", &dir.join("one"), Some(&cache)).unwrap();
    let again = narrate_clip(&voice, &cfg(), "Hello cache", &dir.join("two"), Some(&cache)).unwrap();
    assert_eq!(voice.calls(), 1, "second request is a cache hit");
    assert_eq!(again.file, dir.join("two.wav"));
    assert_eq!(again.duration, first.duration);
    assert_eq!(std::fs::read(&first.file).unwrap(), std::fs::read(&again.file).unwrap());

    let mut other = cfg();
    other.speed = Some(1.5);
    narrate_clip(&voice, &other, "Hello cache", &dir.join("three"), Some(&cache)).unwrap();
    narrate_clip(&voice, &cfg(), "Different text", &dir.join("four"), Some(&cache)).unwrap();
    assert_eq!(voice.calls(), 3, "speed and text are part of the key");

    // An entry whose audio vanished is a miss, not a failure.
    for e in std::fs::read_dir(&cache).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "wav") {
            std::fs::remove_file(e.path()).unwrap();
        }
    }
    narrate_clip(&voice, &cfg(), "Hello cache", &dir.join("five"), Some(&cache)).unwrap();
    assert_eq!(voice.calls(), 4);
}

fn probe(ff: &FfmpegPath, f: &Path) -> String {
    ff.banner(f).unwrap()
}

#[test]
fn write_outputs_produces_demo_captions_preview_and_guide() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let dir = temp_dir("outputs");
    let video = dir.join("recording.mp4");
    make_video(&ff, &video, 9.0, "640x360");
    let enc = ff.encoders().unwrap();
    assert!(enc.libx264 && enc.aac, "{enc:?}");

    let p = plan(&["First, open the page.", "Then click the big button now.", "Finally, see it work."]);
    let voice = SineVoice::new(ff.clone());
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let clips = narrate(&p, &voice, &cfg(), &work, None, &null_log(), &Cancel::new()).unwrap();

    let starts = [0.5, 3.5, 6.5];
    let timeline: Vec<TimelineEntry> = (0..3)
        .map(|i| TimelineEntry {
            start: starts[i],
            end: if i < 2 { starts[i + 1] - 0.5 } else { 9.0 },
            duration: clips[i].duration,
            narration: p.steps[i].narration.clone(),
        })
        .collect();
    let rec = Recording { video_path: video.clone(), timeline };

    let shots: Vec<Option<PathBuf>> = (0..3)
        .map(|i| {
            let f = dir.join(format!("shot-{i}.png"));
            ff.run(["-i".into(), video.display().to_string(), "-ss".into(), format!("{}", starts[i]), "-frames:v".into(), "1".into(), f.display().to_string()], "shot").unwrap();
            Some(f)
        })
        .collect();

    let out = dir.join("out").join("demo.mp4");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    let written = write_outputs(&ff, &p, &rec, &clips, &shots, &out, &work).expect("write_outputs");
    assert_eq!(written, ["demo.mp4", "demo.srt", "demo.preview.gif", "demo.guide.md"].map(|n| dir.join("out").join(n)));
    assert!(written.iter().all(|f| f.is_file()), "{written:?}");

    // MP4: video length, AAC narration, one chapter per Step.
    let info = ff.probe_video(&out).unwrap();
    assert!((info.duration - 9.0).abs() < 0.2, "mp4 is {}s", info.duration);
    assert_eq!((info.width, info.height), (640, 360));
    let banner = probe(&ff, &out);
    assert!(banner.contains("Audio: aac"), "{banner}");
    assert_eq!(banner.matches("Chapter #").count(), 3, "{banner}");
    assert!(banner.contains("1. First, open the page."), "{banner}");

    // SRT: cues start at the Steps and last as long as the clips.
    let srt = std::fs::read_to_string(&written[1]).unwrap();
    let cues: Vec<&str> = srt.split("\n\n").collect();
    assert_eq!(cues.len(), 3);
    assert!(cues[0].starts_with("1\n00:00:00,500 --> "), "{srt}");
    assert!(cues[1].starts_with("2\n00:00:03,500 --> "), "{srt}");
    assert!(cues[2].starts_with("3\n00:00:06,500 --> "), "{srt}");
    assert!(cues[1].ends_with("Then click the big button now."), "{srt}");
    let end0 = 0.5 + clips[0].duration;
    assert!(cues[0].contains(&format!("--> 00:00:0{},", end0.floor() as u32)), "{srt}");

    // GIF: silent, at most 12 s, 720 wide.
    let gif = ff.banner(&written[2]).unwrap();
    let gif_len = d2d_media::ffmpeg::parse_duration(&gif).unwrap_or(0.0);
    assert!(gif_len > 0.0 && gif_len <= 12.0, "gif is {gif_len}s\n{gif}");
    assert!(gif.contains("720x"), "{gif}");

    // Guide: a title, one numbered line and one image per Step.
    let guide = std::fs::read_to_string(&written[3]).unwrap();
    assert!(guide.starts_with("# Checkout flow\n\n1. First, open the page.\n\n   ![Step 1](demo.guide/shot-0.png)\n\n2. "), "{guide}");
    assert_eq!(guide.matches("![Step ").count(), 3);
    let images: Vec<_> = std::fs::read_dir(dir.join("out").join("demo.guide")).unwrap().flatten().collect();
    assert_eq!(images.len(), 3);
}

#[test]
fn a_clip_count_that_does_not_match_the_steps_is_an_error() {
    let Some(ff) = ffmpeg_or_skip() else { return };
    let dir = temp_dir("mismatch");
    let rec = Recording {
        video_path: dir.join("v.mp4"),
        timeline: vec![TimelineEntry { start: 0.0, end: 1.0, duration: 1.0, narration: "n".into() }],
    };
    let e = d2d_media::write_demo(&ff, &rec, &[], &dir.join("o.mp4"), &dir).unwrap_err();
    assert_eq!(e.0, "0 Narration clips for 1 Steps");
}
