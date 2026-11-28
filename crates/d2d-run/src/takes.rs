//! Takes (ADR 0008): every Step of a Demo is filmed on its own into a Take, stored in `<base>.takes/takes.json` with
//! its video (and guide shot) beside it. This is the pure half of `takes.ts`: which Take shows each Step, the digests
//! that say whether it still does, pruning, joining and the guide shots. Names and semantics match
//! `d2d-studio`'s `takes.rs`, which keeps its own copy over the Studio's DTO types.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use d2d_media::{Clip, FfmpegPath, Recording, TimelineEntry};
use d2d_types::plan::{Action, Plan, Step};
use d2d_types::{Result, err};
use serde::{Deserialize, Serialize};

pub const TAKES_FILE: &str = "takes.json";
/// Concat list written beside the Takes while joining; removed afterwards.
const JOIN_LIST: &str = "join.ffconcat";

/// One Step filmed on its own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Take {
    /// The Step it was filmed for, when filmed (Steps can move later; `step` finds it again).
    pub index: usize,
    /// Video file name in the Takes directory.
    pub file: String,
    /// Guide screenshot file name in the Takes directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<String>,
    /// Seconds of video.
    pub length: f64,
    /// Where the Step begins and ends in the video, seconds; around it are a short lead-in and the pause after.
    pub start: f64,
    pub end: f64,
    /// Length of the Narration clip it was paced to, seconds.
    pub narration: f64,
    /// Digest of the Step it shows (Narration and Actions).
    pub step: String,
    /// Digest of what led up to it: start page, Setup and earlier Steps' Actions.
    pub before: String,
    /// ISO 8601.
    pub at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TakeSet {
    #[serde(default)]
    pub takes: Vec<Take>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeState {
    /// Never filmed.
    Missing,
    /// Filmed, but the Step or its Narration changed since.
    Stale,
    /// Shows the Step as it is.
    Fresh,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TakeStatus {
    pub take: Option<Take>,
    pub state: TakeState,
    pub reason: Option<String>,
    /// Fresh, but Setup or an earlier Step's Actions changed since: it may not follow on from the Take before it.
    pub drifted: bool,
}

/// What `JSON.stringify` would print for what serde wrote: an integral number prints without its `.0` (the digests
/// and `takes.json` must match the TypeScript's). Only number tokens are touched; string contents are copied as is.
pub(crate) fn js_json(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut in_str = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
        }
        let integral = c == b'.'
            && b.get(i + 1) == Some(&b'0')
            && !b.get(i + 2).is_some_and(u8::is_ascii_digit)
            && out.last().is_some_and(u8::is_ascii_digit);
        if integral {
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    // Only ASCII `.0` pairs were removed from valid UTF-8, so the rest is still valid.
    String::from_utf8(out).unwrap_or_default()
}

/// `digest` of takes.ts: SHA-256 of the JSON, cut to 16 hex characters. These types serialize without failing
/// (strings, numbers, options), so an empty fallback is unreachable.
fn digest<T: Serialize>(v: &T) -> String {
    let json = js_json(&serde_json::to_string(v).unwrap_or_default());
    d2d_media::digest(&json)[..16].to_string()
}

/// The Actions with their Fingerprints cleared: Fingerprints change how an element is found, never what is shown.
fn unfingerprinted(actions: &[Action]) -> Vec<Action> {
    actions
        .iter()
        .map(|a| {
            let mut a = a.clone();
            match &mut a {
                Action::Click { fingerprint, .. }
                | Action::Hover { fingerprint, .. }
                | Action::Highlight { fingerprint, .. }
                | Action::Fill { fingerprint, .. }
                | Action::Select { fingerprint, .. }
                | Action::Press { fingerprint, .. }
                | Action::Scroll { fingerprint, .. } => *fingerprint = None,
                Action::Drag { fingerprint, to_fingerprint, .. } => {
                    *fingerprint = None;
                    *to_fingerprint = None;
                }
                _ => {}
            }
            a
        })
        .collect()
}

/// `stepDigest`: the Step's Narration and Actions, without Fingerprints.
pub fn step_digest(step: &Step) -> String {
    digest(&Step { narration: step.narration.clone(), actions: unfingerprinted(&step.actions) })
}

/// `beforeDigest`: the start page, Setup and the Actions of the Steps before Step `i` (0-based).
pub fn before_digest(plan: &Plan, i: usize) -> String {
    let setup = unfingerprinted(plan.setup.as_deref().unwrap_or(&[]));
    let steps: Vec<Vec<Action>> = plan.steps.iter().take(i).map(|s| unfingerprinted(&s.actions)).collect();
    digest(&(&plan.start_path, setup, steps))
}

/// The stored Takes whose video files exist (`loadTakes`); a missing `takes.json` is no Takes. A Take that does not
/// parse is dropped like one whose file is gone.
pub fn load_takes(dir: &Path) -> Result<TakeSet> {
    let file = dir.join(TAKES_FILE);
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(TakeSet::default()),
        Err(e) => return Err(err!("{}: {e}", file.display())),
    };
    let raw: serde_json::Value = serde_json::from_str(&text).map_err(|e| err!("{}: {e}", file.display()))?;
    let takes = raw
        .get("takes")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|t| serde_json::from_value::<Take>(t.clone()).ok())
                .filter(|t| dir.join(&t.file).exists())
                .collect()
        })
        .unwrap_or_default();
    Ok(TakeSet { takes })
}

/// Writes `takes.json` the way `JSON.stringify(set, null, 2) + "\n"` would, through a temporary file so a reader
/// never sees half of it.
pub fn save_takes(dir: &Path, set: &TakeSet) -> Result<()> {
    fs::create_dir_all(dir)?;
    let file = dir.join(TAKES_FILE);
    let tmp = dir.join(format!("{TAKES_FILE}.tmp"));
    let mut text = js_json(&serde_json::to_string_pretty(set)?);
    text.push('\n');
    fs::write(&tmp, text).map_err(|e| err!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, &file).map_err(|e| err!("{}: {e}", file.display()))
}

/// How the Takes of a Plan's Steps link up: the Take filmed for the same Step (at its place, else wherever it
/// moved to); failing that, the Take last filmed at that place, which is stale; else nothing.
enum Link {
    Fresh(usize),
    Old(usize),
    Missing,
}

fn link(plan: &Plan, set: &TakeSet) -> Vec<Link> {
    let digests: Vec<String> = plan.steps.iter().map(step_digest).collect();
    let mut used = vec![false; set.takes.len()];
    // Same Step, same place first.
    let mut found: Vec<Option<usize>> = digests
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let k = set.takes.iter().position(|x| x.step == *d && x.index == i);
            if let Some(k) = k {
                used[k] = true;
            }
            k
        })
        .collect();
    // Then the same Step wherever it moved to.
    for (i, d) in digests.iter().enumerate() {
        if found[i].is_some() {
            continue;
        }
        if let Some(k) = (0..set.takes.len()).find(|&k| set.takes[k].step == *d && !used[k]) {
            used[k] = true;
            found[i] = Some(k);
        }
    }
    (0..digests.len())
        .map(|i| match found[i] {
            Some(k) => Link::Fresh(k),
            None => match (0..set.takes.len()).find(|&k| set.takes[k].index == i && !used[k]) {
                Some(k) => Link::Old(k),
                None => Link::Missing,
            },
        })
        .collect()
}

/// The Take of every Step. `clip_lengths` (per Step, when known) catches Narration that outgrew its Take.
pub fn take_statuses(plan: &Plan, set: &TakeSet, clip_lengths: &[Option<f64>]) -> Vec<TakeStatus> {
    link(plan, set)
        .into_iter()
        .enumerate()
        .map(|(i, l)| match l {
            Link::Missing => TakeStatus { take: None, state: TakeState::Missing, reason: None, drifted: false },
            Link::Old(k) => TakeStatus {
                take: Some(set.takes[k].clone()),
                state: TakeState::Stale,
                reason: Some("The Step changed since it was filmed".into()),
                drifted: false,
            },
            Link::Fresh(k) => {
                let t = &set.takes[k];
                match clip_lengths.get(i).copied().flatten() {
                    Some(c) if c > t.end - t.start + 0.15 => TakeStatus {
                        take: Some(t.clone()),
                        state: TakeState::Stale,
                        reason: Some(format!("Its Narration is now {c:.1} s, longer than the Take")),
                        drifted: false,
                    },
                    _ => TakeStatus {
                        take: Some(t.clone()),
                        state: TakeState::Fresh,
                        reason: None,
                        drifted: t.before != before_digest(plan, i),
                    },
                }
            }
        })
        .collect()
}

/// Steps that still need filming before the Takes can be joined: (0-based Step, why).
pub fn missing_takes(plan: &Plan, set: &TakeSet, clip_lengths: &[Option<f64>]) -> Vec<(usize, String)> {
    take_statuses(plan, set, clip_lengths)
        .into_iter()
        .enumerate()
        .filter(|(_, s)| s.state != TakeState::Fresh)
        .map(|(i, s)| {
            let why = match s.state {
                TakeState::Missing => "not filmed yet".to_string(),
                _ => s.reason.unwrap_or_else(|| "changed".to_string()),
            };
            (i, why)
        })
        .collect()
}

/// The signature of a Demo's Takes: their video files joined with `|` when every Step is fresh, else empty.
pub fn takes_signature(statuses: &[TakeStatus]) -> String {
    if statuses.iter().any(|s| s.state != TakeState::Fresh) {
        return String::new();
    }
    statuses.iter().filter_map(|s| s.take.as_ref()).map(|t| t.file.as_str()).collect::<Vec<_>>().join("|")
}

/// Deletes a Take's video and shot; a file already gone is fine.
pub(crate) fn remove_take_files(dir: &Path, t: &Take) -> Result<()> {
    for f in std::iter::once(t.file.as_str()).chain(t.shot.as_deref()) {
        match fs::remove_file(dir.join(f)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(err!("{}: {e}", dir.join(f).display())),
        }
    }
    Ok(())
}

/// Drops Takes that match no Step of the Plan any more, and their files.
pub fn prune_takes(dir: &Path, plan: &Plan) -> Result<()> {
    let set = load_takes(dir)?;
    let links = link(plan, &set);
    let keep: Vec<bool> = (0..set.takes.len())
        .map(|k| links.iter().any(|l| matches!(l, Link::Fresh(x) | Link::Old(x) if *x == k)))
        .collect();
    if keep.iter().all(|&k| k) {
        return Ok(());
    }
    for (t, k) in set.takes.iter().zip(&keep) {
        if !k {
            remove_take_files(dir, t)?;
        }
    }
    let kept = TakeSet { takes: set.takes.into_iter().zip(keep).filter(|(_, k)| *k).map(|(t, _)| t).collect() };
    save_takes(dir, &kept)
}

/// The guide screenshot of each Step, from its Take (`None` when there is none), in Step order.
pub fn take_shots(plan: &Plan, dir: &Path) -> Result<Vec<Option<PathBuf>>> {
    let set = load_takes(dir)?;
    Ok(take_statuses(plan, &set, &[])
        .into_iter()
        .map(|s| s.take.and_then(|t| t.shot).map(|shot| dir.join(shot)))
        .collect())
}

/// Joins the fresh Take of every Step, in order, into one Recording at `out`. Takes of one size are concatenated
/// without re-encoding; Takes filmed at different sizes (an attached window was resized) are each fitted into the
/// first one's frame.
pub fn join_takes(ffmpeg: &FfmpegPath, plan: &Plan, dir: &Path, clips: &[Clip], out: &Path) -> Result<Recording> {
    if clips.len() != plan.steps.len() {
        return Err(err!("join_takes needs one Narration clip per Step ({} for {})", clips.len(), plan.steps.len()));
    }
    let set = load_takes(dir)?;
    let lengths: Vec<Option<f64>> = clips.iter().map(|c| Some(c.duration)).collect();
    let problems = missing_takes(plan, &set, &lengths);
    if !problems.is_empty() {
        let list: Vec<String> = problems.iter().map(|(i, why)| format!("Step {} ({why})", i + 1)).collect();
        return Err(err!("Record these Steps first: {}", list.join("; ")));
    }
    let takes: Vec<Take> = take_statuses(plan, &set, &[]).into_iter().filter_map(|s| s.take).collect();
    if takes.is_empty() {
        return Err(err!("The Plan has no Steps to join"));
    }
    let files: Vec<PathBuf> = takes.iter().map(|t| dir.join(&t.file)).collect();
    let sizes = files.iter().map(|f| ffmpeg.probe_video(f)).collect::<Result<Vec<_>>>()?;
    let (width, height) = (sizes[0].width, sizes[0].height);
    if sizes.iter().all(|s| s.width == width && s.height == height) {
        // The concat demuxer resolves names against the list's own directory, so the list names bare Take files.
        let list = dir.join(JOIN_LIST);
        let mut text = String::from("ffconcat version 1.0\n");
        for t in &takes {
            text.push_str(&format!("file '{}'\n", t.file.replace('\'', r"'\''")));
        }
        fs::write(&list, text)?;
        let args: Vec<OsString> = vec![
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            list.as_os_str().into(),
            "-c".into(),
            "copy".into(),
            "-an".into(),
            out.as_os_str().into(),
        ];
        let run = ffmpeg.run(args, "join");
        let _ = fs::remove_file(&list);
        run?;
    } else {
        let mut graph: Vec<String> = (0..files.len())
            .map(|k| {
                format!(
                    "[{k}:v]scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=30[v{k}]"
                )
            })
            .collect();
        let inputs: String = (0..files.len()).map(|k| format!("[v{k}]")).collect();
        graph.push(format!("{inputs}concat=n={}:v=1:a=0[v]", files.len()));
        let mut args: Vec<OsString> = Vec::new();
        for f in &files {
            args.push("-i".into());
            args.push(f.as_os_str().into());
        }
        args.push("-filter_complex".into());
        args.push(graph.join(";").into());
        for a in [
            "-map", "[v]", "-c:v", "libx264", "-preset", "medium", "-crf", "16", "-tune", "stillimage", "-pix_fmt",
            "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-an",
        ] {
            args.push(a.into());
        }
        args.push(out.as_os_str().into());
        ffmpeg.run(args, "join")?;
    }
    let mut at = 0.0;
    let timeline = takes
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let entry = TimelineEntry {
                start: at + t.start,
                end: at + t.end,
                duration: clips[i].duration,
                narration: plan.steps[i].narration.clone(),
            };
            at += sizes[i].duration;
            entry
        })
        .collect();
    Ok(Recording { video_path: out.to_path_buf(), timeline })
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_types::plan::{Fingerprint, Rect};

    fn click(sel: &str) -> Action {
        Action::Click { selector: sel.into(), fingerprint: None, at: None, wait_for: None, modifiers: None, double: None }
    }

    fn plan() -> Plan {
        Plan {
            version: 2,
            title: "x".into(),
            platform: None,
            start_path: "/".into(),
            setup: None,
            steps: vec![
                Step { narration: "One.".into(), actions: vec![click("#a")] },
                Step { narration: "Two.".into(), actions: vec![click("#b")] },
                Step {
                    narration: "Three.".into(),
                    actions: vec![Action::Highlight {
                        selector: "#c".into(),
                        fingerprint: None,
                        at: None,
                        wait_for: None,
                    }],
                },
            ],
        }
    }

    /// Takes as if every Step of `p` had just been filmed, each 3 s long with its Step spanning 0.3-2.8 s.
    fn filmed(p: &Plan) -> Vec<Take> {
        p.steps
            .iter()
            .enumerate()
            .map(|(i, s)| Take {
                index: i,
                file: format!("step-{}.mp4", i + 1),
                shot: None,
                length: 3.0,
                start: 0.3,
                end: 2.8,
                narration: 2.0,
                step: step_digest(s),
                before: before_digest(p, i),
                at: "2026-01-01T00:00:00Z".into(),
            })
            .collect()
    }

    fn states(s: &[TakeStatus]) -> Vec<TakeState> {
        s.iter().map(|x| x.state).collect()
    }

    #[test]
    fn a_step_whose_narration_or_actions_changed_has_a_stale_take_the_others_stay_fresh() {
        let mut p = plan();
        let takes = filmed(&p);
        p.steps[1].narration = "Two, reworded.".into();
        let s = take_statuses(&p, &TakeSet { takes }, &[]);
        assert_eq!(states(&s), [TakeState::Fresh, TakeState::Stale, TakeState::Fresh]);
        assert_eq!(s[1].take.as_ref().map(|t| t.file.as_str()), Some("step-2.mp4"));
        assert_eq!(s[1].reason.as_deref(), Some("The Step changed since it was filmed"));
    }

    #[test]
    fn fingerprints_never_make_a_take_stale() {
        let mut p = plan();
        let takes = filmed(&p);
        if let Action::Click { fingerprint, .. } = &mut p.steps[0].actions[0] {
            *fingerprint = Some(Fingerprint {
                role: None,
                name: None,
                text: None,
                test_id: None,
                tag: "button".into(),
                rect: Rect { x: 1.0, y: 2.0, width: 3.0, height: 4.0 },
            });
        }
        assert_eq!(take_statuses(&p, &TakeSet { takes }, &[])[0].state, TakeState::Fresh);
    }

    #[test]
    fn takes_follow_their_steps_when_a_step_is_inserted_before_them() {
        let mut p = plan();
        let takes = filmed(&p);
        p.steps.insert(1, Step { narration: "New.".into(), actions: vec![] });
        let s = take_statuses(&p, &TakeSet { takes }, &[]);
        assert_eq!(states(&s), [TakeState::Fresh, TakeState::Missing, TakeState::Fresh, TakeState::Fresh]);
        let files: Vec<_> = s.iter().map(|x| x.take.as_ref().map(|t| t.file.as_str())).collect();
        assert_eq!(files, [Some("step-1.mp4"), None, Some("step-2.mp4"), Some("step-3.mp4")]);
        // The new Step changed what leads up to the later Takes: they may not follow on smoothly.
        let drifted: Vec<_> = s.iter().map(|x| x.drifted).collect();
        assert_eq!(drifted, [false, false, true, true]);
    }

    #[test]
    fn a_narration_clip_longer_than_its_take_makes_the_take_stale() {
        let p = plan();
        let s = take_statuses(&p, &TakeSet { takes: filmed(&p) }, &[None, Some(2.4), Some(2.7)]);
        assert_eq!(states(&s), [TakeState::Fresh, TakeState::Fresh, TakeState::Stale]);
        assert_eq!(s[2].reason.as_deref(), Some("Its Narration is now 2.7 s, longer than the Take"));
    }

    #[test]
    fn missing_takes_say_why() {
        let mut p = plan();
        let takes = filmed(&p);
        p.steps[0].narration = "Changed.".into();
        p.steps.push(Step { narration: "Four.".into(), actions: vec![] });
        let m = missing_takes(&p, &TakeSet { takes }, &[None, None, Some(9.0)]);
        assert_eq!(
            m,
            [
                (0, "The Step changed since it was filmed".to_string()),
                (2, "Its Narration is now 9.0 s, longer than the Take".to_string()),
                (3, "not filmed yet".to_string()),
            ]
        );
    }

    #[test]
    fn digests_ignore_fingerprints_and_see_everything_else() {
        let p = plan();
        let mut q = plan();
        assert_eq!(step_digest(&p.steps[0]), step_digest(&q.steps[0]));
        assert_eq!(before_digest(&p, 2), before_digest(&q, 2));
        q.steps[0].actions.push(click("#z"));
        assert_ne!(step_digest(&p.steps[0]), step_digest(&q.steps[0]));
        assert_ne!(before_digest(&p, 2), before_digest(&q, 2));
        // Only what leads up to a Step counts.
        assert_eq!(before_digest(&p, 0), before_digest(&q, 0));
        q.start_path = "/other".into();
        assert_ne!(before_digest(&p, 0), before_digest(&q, 0));
        assert_eq!(step_digest(&p.steps[0]).len(), 16);
    }

    #[test]
    fn a_digest_matches_the_typescript_one() {
        // Node: sha256(JSON.stringify(step, fingerprint-replacer)).slice(0, 16) for the Step below.
        assert_eq!(step_digest(&plan().steps[0]), "d98e2b3d09f22716");
        // An integral float prints as JavaScript prints it.
        let s = Step {
            narration: "S.".into(),
            actions: vec![Action::Scroll { by: Some(300.0), selector: None, fingerprint: None, at: None, wait_for: None }],
        };
        assert_eq!(step_digest(&s), "ef1e84c1f48709df");
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("d2d-run-{name}-{}", d2d_types::util::now_millis()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("temp dir");
        d
    }

    #[test]
    fn takes_json_is_written_like_json_stringify_and_read_back() {
        let dir = tmp("save");
        let p = plan();
        let mut takes = filmed(&p);
        takes[0].shot = Some("step-1.png".into());
        takes[0].length = 3.25;
        for t in &takes {
            fs::write(dir.join(&t.file), b"x").expect("write");
        }
        save_takes(&dir, &TakeSet { takes: takes.clone() }).expect("save");
        let text = fs::read_to_string(dir.join(TAKES_FILE)).expect("read");
        assert!(text.starts_with("{\n  \"takes\": [\n    {\n      \"index\": 0,\n      \"file\": \"step-1.mp4\",\n      \"shot\": \"step-1.png\",\n      \"length\": 3.25,\n      \"start\": 0.3,\n      \"end\": 2.8,\n      \"narration\": 2,\n"), "{text}");
        assert!(text.ends_with("  ]\n}\n"));
        assert!(!dir.join("takes.json.tmp").exists());
        assert_eq!(load_takes(&dir).expect("load").takes, takes);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_drops_takes_whose_video_is_gone_and_reads_typescript_files() {
        let dir = tmp("load");
        assert_eq!(load_takes(&dir).expect("none"), TakeSet::default());
        fs::write(dir.join("a.mp4"), b"x").expect("write");
        fs::write(
            dir.join(TAKES_FILE),
            r#"{"takes":[{"index":0,"file":"a.mp4","length":3,"start":0.3,"end":2.8,"narration":2,"step":"s","before":"b","at":"t"},
               {"index":1,"file":"gone.mp4","length":3,"start":0.3,"end":2.8,"narration":2,"step":"s","before":"b","at":"t"},
               {"nonsense":true}]}"#,
        )
        .expect("write");
        let set = load_takes(&dir).expect("load");
        assert_eq!(set.takes.len(), 1);
        assert_eq!(set.takes[0].file, "a.mp4");
        assert_eq!(set.takes[0].shot, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_removes_takes_of_steps_that_are_gone_with_their_files() {
        let dir = tmp("prune");
        let mut p = plan();
        let mut takes = filmed(&p);
        takes[2].shot = Some("step-3.png".into());
        for t in &takes {
            fs::write(dir.join(&t.file), b"x").expect("write");
            if let Some(s) = &t.shot {
                fs::write(dir.join(s), b"x").expect("write");
            }
        }
        save_takes(&dir, &TakeSet { takes }).expect("save");
        p.steps.pop();
        prune_takes(&dir, &p).expect("prune");
        let set = load_takes(&dir).expect("load");
        assert_eq!(set.takes.iter().map(|t| t.file.as_str()).collect::<Vec<_>>(), ["step-1.mp4", "step-2.mp4"]);
        assert!(!dir.join("step-3.mp4").exists());
        assert!(!dir.join("step-3.png").exists());
        // A stale Take (its Step edited) is kept: it is the one to film over.
        p.steps[1].narration = "Edited.".into();
        prune_takes(&dir, &p).expect("prune");
        assert_eq!(load_takes(&dir).expect("load").takes.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shots_follow_steps() {
        let dir = tmp("shots");
        let p = plan();
        let mut takes = filmed(&p);
        takes[1].shot = Some("step-2.png".into());
        for t in &takes {
            fs::write(dir.join(&t.file), b"x").expect("write");
        }
        save_takes(&dir, &TakeSet { takes }).expect("save");
        let shots = take_shots(&p, &dir).expect("shots");
        assert_eq!(shots, [None, Some(dir.join("step-2.png")), None]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signature_is_empty_unless_every_step_is_fresh() {
        let p = plan();
        let set = TakeSet { takes: filmed(&p) };
        assert_eq!(takes_signature(&take_statuses(&p, &set, &[])), "step-1.mp4|step-2.mp4|step-3.mp4");
        let mut q = p.clone();
        q.steps[0].narration = "Different.".into();
        assert_eq!(takes_signature(&take_statuses(&q, &set, &[])), "");
    }
}
