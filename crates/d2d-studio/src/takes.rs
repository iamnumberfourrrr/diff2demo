//! Takes (ADR 0008): every Step of a Demo is filmed on its own into a Take, stored in `<demo>/takes/takes.json` with
//! its video (and guide shot) beside it. This module is the pure logic of `takes.ts`: which Take shows each Step,
//! the digests that say whether it still does, pruning, and the guide shots. Filming and joining are the Engine's;
//! the Engine writes `takes.json` in the format defined here.

use std::fs;
use std::path::{Path, PathBuf};

use d2d_api::{Action, Plan, Step};
use d2d_types::{Error, Result};
use serde::{Deserialize, Serialize};

pub const TAKES_FILE: &str = "takes.json";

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

/// `JSON.stringify` of what serde wrote: an integral number prints without its `.0` (the digests must match the
/// TypeScript's). Only number tokens are touched; string contents are copied as they are.
fn js_json(s: &str) -> Vec<u8> {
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
    out
}

fn json<T: Serialize>(v: &T) -> Result<Vec<u8>> {
    Ok(js_json(&serde_json::to_string(v)?))
}

/// `digest` of takes.ts: SHA-256 of the JSON, cut to 16 hex characters.
fn digest(json: &[u8]) -> String {
    // Hex of SHA-256 is ASCII, so the cut is on a character boundary.
    d2d_media::digest(&String::from_utf8_lossy(json))[..16].to_string()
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
                | Action::Scroll { fingerprint, .. }
                | Action::Drag { fingerprint, .. } => *fingerprint = None,
                _ => {}
            }
            if let Action::Drag { to_fingerprint, .. } = &mut a {
                *to_fingerprint = None;
            }
            a
        })
        .collect()
}

/// `stepDigest`: the Step's Narration and Actions.
pub fn step_digest(step: &Step) -> Result<String> {
    let clean = Step { narration: step.narration.clone(), actions: unfingerprinted(&step.actions) };
    Ok(digest(&json(&clean)?))
}

/// `beforeDigest`: the start page, Setup and the Actions of the Steps before Step `i` (0-based).
pub fn before_digest(plan: &Plan, i: usize) -> Result<String> {
    let setup = unfingerprinted(plan.setup.as_deref().unwrap_or(&[]));
    let steps: Vec<Vec<Action>> = plan.steps.iter().take(i).map(|s| unfingerprinted(&s.actions)).collect();
    Ok(digest(&json(&(&plan.start_path, setup, steps))?))
}

/// The stored Takes whose video files exist (`loadTakes`); a missing `takes.json` is no Takes.
pub fn load_takes(dir: &Path) -> Result<TakeSet> {
    let file = dir.join(TAKES_FILE);
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(TakeSet::default()),
        Err(e) => return Err(Error(format!("{}: {e}", file.display()))),
    };
    let raw: serde_json::Value = serde_json::from_str(&text).map_err(|e| Error(format!("{}: {e}", file.display())))?;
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

/// Writes `takes.json` (pretty, through a temporary file).
pub fn save_takes(dir: &Path, set: &TakeSet) -> Result<()> {
    crate::util::write_json(&dir.join(TAKES_FILE), set)
}

/// How the Takes of a Plan's Steps link up: the Take filmed for the same Step (at its place, else wherever it
/// moved to); failing that, the Take last filmed at that place, which is stale; else nothing.
enum Link {
    Fresh(usize),
    Old(usize),
    Missing,
}

fn link(plan: &Plan, set: &TakeSet) -> Result<Vec<Link>> {
    let digests = plan.steps.iter().map(step_digest).collect::<Result<Vec<_>>>()?;
    let mut used = vec![false; set.takes.len()];
    let mut found: Vec<Option<usize>> = Vec::with_capacity(digests.len());
    // Same Step, same place first.
    for (i, d) in digests.iter().enumerate() {
        let k = set.takes.iter().position(|x| x.step == *d && x.index == i);
        if let Some(k) = k {
            used[k] = true;
        }
        found.push(k);
    }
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
    Ok((0..digests.len())
        .map(|i| match found[i] {
            Some(k) => Link::Fresh(k),
            None => match (0..set.takes.len()).find(|&k| set.takes[k].index == i && !used[k]) {
                Some(k) => Link::Old(k),
                None => Link::Missing,
            },
        })
        .collect())
}

/// The Take of every Step. `clip_lengths` (per Step, when known) catches Narration that outgrew its Take.
pub fn take_statuses(plan: &Plan, set: &TakeSet, clip_lengths: &[Option<f64>]) -> Result<Vec<TakeStatus>> {
    let mut out = Vec::with_capacity(plan.steps.len());
    for (i, l) in link(plan, set)?.into_iter().enumerate() {
        let status = match l {
            Link::Missing => TakeStatus { take: None, state: TakeState::Missing, reason: None, drifted: false },
            Link::Old(k) => TakeStatus {
                take: Some(set.takes[k].clone()),
                state: TakeState::Stale,
                reason: Some("The Step changed since it was filmed".into()),
                drifted: false,
            },
            Link::Fresh(k) => {
                let t = &set.takes[k];
                let clip = clip_lengths.get(i).copied().flatten();
                match clip {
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
                        drifted: t.before != before_digest(plan, i)?,
                    },
                }
            }
        };
        out.push(status);
    }
    Ok(out)
}

/// Steps that still need filming before the Takes can be joined: (0-based Step, why).
pub fn missing_takes(plan: &Plan, set: &TakeSet, clip_lengths: &[Option<f64>]) -> Result<Vec<(usize, String)>> {
    Ok(take_statuses(plan, set, clip_lengths)?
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
        .collect())
}

/// The signature of a Demo's Takes: their video files joined with `|` when every Step is fresh, else empty.
pub fn takes_signature(statuses: &[TakeStatus]) -> String {
    if statuses.iter().any(|s| s.state != TakeState::Fresh) {
        return String::new();
    }
    statuses.iter().filter_map(|s| s.take.as_ref()).map(|t| t.file.as_str()).collect::<Vec<_>>().join("|")
}

fn remove_take_files(dir: &Path, t: &Take) -> Result<()> {
    let files = std::iter::once(Some(t.file.as_str())).chain(std::iter::once(t.shot.as_deref()));
    for f in files.flatten() {
        match fs::remove_file(dir.join(f)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error(format!("{}: {e}", dir.join(f).display()))),
        }
    }
    Ok(())
}

/// Drops Takes that match no Step of the Plan any more, and their files.
pub fn prune_takes(dir: &Path, plan: &Plan) -> Result<()> {
    let set = load_takes(dir)?;
    let links = link(plan, &set)?;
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
    Ok(take_statuses(plan, &set, &[])?
        .into_iter()
        .map(|s| s.take.and_then(|t| t.shot).map(|shot| dir.join(shot)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2d_api::Fingerprint;
    use d2d_api::Rect;

    fn plan(steps: Vec<Step>) -> Plan {
        Plan { version: 2, title: "t".into(), platform: None, start_path: "/".into(), setup: None, steps }
    }

    fn step(text: &str, selector: &str) -> Step {
        Step {
            narration: text.into(),
            actions: vec![Action::Click { selector: selector.into(), fingerprint: None, at: None, wait_for: None, modifiers: None, double: None }],
        }
    }

    fn take_for(plan: &Plan, i: usize, file: &str) -> Take {
        Take {
            index: i,
            file: file.into(),
            shot: None,
            length: 4.0,
            start: 0.25,
            end: 3.0,
            narration: 2.0,
            step: step_digest(&plan.steps[i]).unwrap(),
            before: before_digest(plan, i).unwrap(),
            at: "2026-01-01T00:00:00.000Z".into(),
        }
    }

    #[test]
    fn js_json_drops_only_integral_fraction_tokens() {
        assert_eq!(js_json(r#"[1.0,2.5,"a.0",10.0,0.05,1.0]"#), br#"[1,2.5,"a.0",10,0.05,1]"#.to_vec());
        assert_eq!(js_json(r#"{"s":"x\".0"}"#), br#"{"s":"x\".0"}"#.to_vec());
    }

    #[test]
    fn fingerprints_do_not_change_digests() {
        let a = step("hi", "#go");
        let mut b = a.clone();
        if let Action::Click { fingerprint, .. } = &mut b.actions[0] {
            *fingerprint = Some(Fingerprint { role: None, name: None, text: None, test_id: None, tag: "button".into(), rect: Rect::default() });
        }
        assert_eq!(step_digest(&a).unwrap(), step_digest(&b).unwrap());
        assert_eq!(step_digest(&a).unwrap().len(), 16);
    }

    #[test]
    fn statuses_fresh_stale_missing_and_drift() {
        let p = plan(vec![step("one", "#a"), step("two", "#b")]);
        let set = TakeSet { takes: vec![take_for(&p, 0, "a.mp4")] };
        let st = take_statuses(&p, &set, &[]).unwrap();
        assert_eq!(st[0].state, TakeState::Fresh);
        assert!(!st[0].drifted);
        assert_eq!(st[1].state, TakeState::Missing);
        assert_eq!(takes_signature(&st), "");

        // The Step changed: its old Take is stale at the same place.
        let p2 = plan(vec![step("one!", "#a"), step("two", "#b")]);
        let st = take_statuses(&p2, &set, &[]).unwrap();
        assert_eq!(st[0].state, TakeState::Stale);
        assert_eq!(st[0].reason.as_deref(), Some("The Step changed since it was filmed"));

        // Narration longer than the Take: stale.
        let st = take_statuses(&p, &set, &[Some(5.0)]).unwrap();
        assert_eq!(st[0].state, TakeState::Stale);
        assert_eq!(st[0].reason.as_deref(), Some("Its Narration is now 5.0 s, longer than the Take"));

        // An earlier Step was inserted before a filmed Step: the Take still matches it, but it drifted.
        let p3 = plan(vec![step("zero", "#z"), step("one", "#a")]);
        let st = take_statuses(&p3, &set, &[]).unwrap();
        assert_eq!(st[0].state, TakeState::Missing);
        assert_eq!(st[1].state, TakeState::Fresh);
        assert!(st[1].drifted);
    }

    #[test]
    fn a_moved_step_keeps_its_take() {
        let p = plan(vec![step("one", "#a"), step("two", "#b")]);
        let set = TakeSet { takes: vec![take_for(&p, 1, "b.mp4")] };
        let swapped = plan(vec![step("two", "#b"), step("one", "#a")]);
        let st = take_statuses(&swapped, &set, &[]).unwrap();
        assert_eq!(st[0].take.as_ref().map(|t| t.file.as_str()), Some("b.mp4"));
        assert_eq!(st[0].state, TakeState::Fresh);
        assert!(st[0].drifted, "the Actions before it changed");
    }

    #[test]
    fn missing_takes_lists_why() {
        let p = plan(vec![step("one", "#a"), step("two", "#b")]);
        let set = TakeSet { takes: vec![take_for(&p, 0, "a.mp4")] };
        let m = missing_takes(&p, &set, &[]).unwrap();
        assert_eq!(m, vec![(1, "not filmed yet".to_string())]);
    }

    #[test]
    fn prune_drops_unmatched_takes_and_files() {
        let dir = std::env::temp_dir().join(format!("d2d-takes-{}", crate::util::random_hex(6).expect("random name")));
        fs::create_dir_all(&dir).unwrap();
        let p = plan(vec![step("one", "#a")]);
        let keep = take_for(&p, 0, "keep.mp4");
        let mut gone = take_for(&plan(vec![step("gone", "#g")]), 0, "gone.mp4");
        gone.shot = Some("gone.png".into());
        for f in ["keep.mp4", "gone.mp4", "gone.png"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        save_takes(&dir, &TakeSet { takes: vec![keep.clone(), gone] }).unwrap();
        prune_takes(&dir, &p).unwrap();
        assert_eq!(load_takes(&dir).unwrap().takes, vec![keep]);
        assert!(!dir.join("gone.mp4").exists());
        assert!(!dir.join("gone.png").exists());
        assert!(dir.join("keep.mp4").exists());
        let shots = take_shots(&p, &dir).unwrap();
        assert_eq!(shots, vec![None]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
