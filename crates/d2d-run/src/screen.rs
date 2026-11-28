//! What a recording run films on (ADR 0013): a browser page or an app on a device. The run loop (replay, film,
//! Fingerprints, Repair, Takes) is the same for both; only these calls differ.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use d2d_android::{AndroidDriver, ScreenRecord};
use d2d_cdp::actor::{ActionError, Actor, Cutter, ErrorField};
use d2d_cdp::capture::Screencast;
use d2d_cdp::locate::{find_by_fingerprint, observe};
use d2d_cdp::page::Page;
use d2d_types::plan::{Action, Fingerprint};
use d2d_types::util::Cancel;
use d2d_types::{Result, err};

pub(crate) trait Screen {
    /// Performs one Action (paced when a Take is being filmed).
    fn perform(&mut self, a: &Action) -> std::result::Result<(), ActionError>;
    /// The Fingerprint captured for the last Action's target, once.
    fn take_found(&mut self) -> Option<(ErrorField, Fingerprint)>;
    /// A new selector for the target `fp` describes, if the screen shows it under another one.
    fn find_by_fingerprint(&mut self, original: &str, fp: &Fingerprint) -> Result<Option<String>>;
    /// Filming (true) or replaying unfilmed.
    fn paced(&self) -> bool;
    fn caption(&mut self, text: &str);
    /// Starts filming a Take named `id` into `dir`.
    fn start_take(&mut self, dir: &Path, id: &str) -> Result<()>;
    /// Seconds of the current Take's video so far.
    fn take_now(&self) -> f64;
    fn set_narration_ends(&mut self, epoch_ms: u64);
    /// Stops pacing; the video is then either saved or discarded.
    fn end_take(&mut self);
    fn discard_take(&mut self);
    fn save_take(&mut self, out: &Path, ffmpeg: &Path, out_width: u32) -> Result<()>;
    /// The Guide screenshot of the Step's end state, its last target ringed where the screen can show a ring.
    fn shot(&mut self, cancel: &Cancel) -> Result<Option<Vec<u8>>>;
    /// Where the screen is, for the report.
    fn location(&self) -> String;
    /// What the screen shows, for a Repair.
    fn observe(&self, selector: Option<&str>) -> String;
}

/// A browser page driven by the `Actor`, filmed by a CDP screencast.
pub(crate) struct WebScreen<'p> {
    pub page: &'p Page,
    pub actor: Actor<'p>,
    /// Filled by the Actor's target hook while an Action runs.
    pub found: Rc<RefCell<Option<(ErrorField, Fingerprint)>>>,
    /// Captured video size in device pixels.
    pub frame: (u32, u32),
    pub sc: Option<Screencast>,
}

impl Screen for WebScreen<'_> {
    fn perform(&mut self, a: &Action) -> std::result::Result<(), ActionError> {
        self.actor.perform(a)
    }

    fn take_found(&mut self) -> Option<(ErrorField, Fingerprint)> {
        self.found.borrow_mut().take()
    }

    fn find_by_fingerprint(&mut self, original: &str, fp: &Fingerprint) -> Result<Option<String>> {
        find_by_fingerprint(self.page, original, fp)
    }

    fn paced(&self) -> bool {
        self.actor.paced
    }

    fn caption(&mut self, text: &str) {
        self.actor.caption(text);
    }

    fn start_take(&mut self, dir: &Path, id: &str) -> Result<()> {
        let sc = Screencast::start(self.page, &dir.join(format!(".{id}-frames")))?;
        self.actor.paced = true;
        let cutter: Arc<dyn Cutter> = Arc::new(sc.clone());
        self.actor.cutter = Some(cutter);
        self.actor.last_box = None;
        self.sc = Some(sc);
        Ok(())
    }

    fn take_now(&self) -> f64 {
        self.sc.as_ref().map_or(0.0, Screencast::now)
    }

    fn set_narration_ends(&mut self, epoch_ms: u64) {
        self.actor.narration_ends = epoch_ms;
    }

    fn end_take(&mut self) {
        self.actor.paced = false;
        self.actor.cutter = None;
    }

    fn discard_take(&mut self) {
        if let Some(sc) = self.sc.take() {
            sc.discard();
        }
    }

    fn save_take(&mut self, out: &Path, ffmpeg: &Path, out_width: u32) -> Result<()> {
        let sc = self.sc.take().ok_or_else(|| err!("No Take is being filmed"))?;
        sc.stop(out, ffmpeg, self.frame.0, self.frame.1, Some(out_width))
    }

    fn shot(&mut self, cancel: &Cancel) -> Result<Option<Vec<u8>>> {
        self.actor.caption("");
        let last_box = self.actor.last_box;
        self.actor.ring(last_box);
        crate::record::sleep_secs(0.4, cancel)?; // the ring animates in
        let png = self.page.screenshot_css().ok();
        self.actor.ring(None);
        Ok(png)
    }

    fn location(&self) -> String {
        self.page.url().unwrap_or_default()
    }

    fn observe(&self, selector: Option<&str>) -> String {
        observe(self.page, selector)
    }
}

/// An Android app driven over adb, filmed by `screenrecord`.
pub(crate) struct AppScreen {
    pub driver: AndroidDriver,
}

impl Screen for AppScreen {
    fn perform(&mut self, a: &Action) -> std::result::Result<(), ActionError> {
        self.driver.perform(a)
    }

    fn take_found(&mut self) -> Option<(ErrorField, Fingerprint)> {
        self.driver.take_found()
    }

    fn find_by_fingerprint(&mut self, original: &str, fp: &Fingerprint) -> Result<Option<String>> {
        self.driver.find_by_fingerprint(original, fp)
    }

    fn paced(&self) -> bool {
        self.driver.paced
    }

    /// The Narration is in the captions file and spoken; nothing is drawn over an app.
    fn caption(&mut self, _text: &str) {}

    fn start_take(&mut self, _dir: &Path, id: &str) -> Result<()> {
        let rec = ScreenRecord::start(self.driver.shell(), id)?;
        self.driver.recording = Some(rec);
        self.driver.paced = true;
        self.driver.last_box = None;
        Ok(())
    }

    fn take_now(&self) -> f64 {
        self.driver.recording.as_ref().map_or(0.0, ScreenRecord::now)
    }

    fn set_narration_ends(&mut self, epoch_ms: u64) {
        self.driver.narration_ends = epoch_ms;
    }

    fn end_take(&mut self) {
        self.driver.paced = false;
    }

    fn discard_take(&mut self) {
        if let Some(rec) = self.driver.recording.take() {
            rec.discard(self.driver.shell());
        }
    }

    fn save_take(&mut self, out: &Path, ffmpeg: &Path, out_width: u32) -> Result<()> {
        let rec = self.driver.recording.take().ok_or_else(|| err!("No Take is being filmed"))?;
        let (w, h) = self.driver.screen;
        rec.stop(self.driver.shell(), out, ffmpeg, (w.round() as u32, h.round() as u32), Some(out_width))
    }

    fn shot(&mut self, _cancel: &Cancel) -> Result<Option<Vec<u8>>> {
        Ok(self.driver.screenshot().ok())
    }

    fn location(&self) -> String {
        "the app".to_string()
    }

    fn observe(&self, selector: Option<&str>) -> String {
        self.driver.observe(selector)
    }
}
