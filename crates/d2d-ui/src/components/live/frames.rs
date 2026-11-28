//! Port of `packages/studio/src/components/live/useLiveFrames.ts`: the newest frame of a Live Page stream, shown in
//! the `<img>`. The stream is read with fetch rather than given to `<img>` directly: a browser draws a multipart
//! part only once the next one starts, and the Live Page sends a frame only when the page changes, so the last change
//! would stay hidden until the one after it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use js_sys::{Array, Promise, Reflect, Uint8Array};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{
    AbortController, Blob, BlobPropertyBag, ReadableStreamDefaultReader, RequestCache, RequestInit, Response, Url,
};

use crate::dom;
use crate::rt::{effect, on_cleanup, Signal};

/// The blank line that ends each part's headers.
const HEAD_END: &[u8] = b"\r\n\r\n";
/// Object URLs kept alive: the frame on screen and the one before it (the `<img>` may still be swapping).
const KEPT_URLS: usize = 2;

/// Splits the multipart stream into frames. Each part is a boundary line and headers with `Content-Length`, a blank
/// line, then exactly that many JPEG bytes. A part without a length is skipped.
#[derive(Default)]
pub struct Parts {
    buf: Vec<u8>,
}

impl Parts {
    /// Feeds one network chunk and returns the newest frame it completed, if any. Older frames in the same chunk are
    /// dropped unseen, as the display would drop them.
    pub fn push(&mut self, chunk: &[u8]) -> Option<Vec<u8>> {
        self.buf.extend_from_slice(chunk);
        let mut newest = None;
        while let Some(head_end) = find(&self.buf, HEAD_END) {
            let start = head_end + HEAD_END.len();
            match content_length(&self.buf[..head_end]) {
                None => {
                    self.buf.drain(..start);
                }
                Some(len) => {
                    if self.buf.len() < start + len {
                        break;
                    }
                    newest = Some(self.buf[start..start + len].to_vec());
                    self.buf.drain(..start + len);
                }
            }
        }
        newest
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The `Content-Length` value in a part's header text, matched case-insensitively (`/content-length:\s*(\d+)/i`).
fn content_length(head: &[u8]) -> Option<usize> {
    const KEY: &[u8] = b"content-length:";
    let lower = head.to_ascii_lowercase();
    let at = find(&lower, KEY)? + KEY.len();
    let digits: Vec<u8> = lower[at..]
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take_while(|b| b.is_ascii_digit())
        .copied()
        .collect();
    std::str::from_utf8(&digits).ok()?.parse().ok()
}

/// Shows the newest frame of the stream at `url` in `src`. A new `url` restarts the stream; `None` stops it and clears
/// `src`; the stream stops too when the owning scope is disposed.
pub fn follow_frames(url: Signal<Option<String>>, src: Signal<Option<String>>) {
    effect(move || match url.get() {
        Some(url) => {
            if let Some(pump) = Pump::start(&url, src.clone()) {
                on_cleanup(move || pump.stop());
            }
        }
        None => src.set_if_changed(None),
    });
}

/// Frame state shared by the network loop and the animation-frame callback.
#[derive(Default)]
struct Shared {
    /// Newest frame not yet shown. Frames that arrive faster than the display refreshes are dropped unseen.
    pending: Option<Vec<u8>>,
    raf: Option<i32>,
    urls: VecDeque<String>,
    stopped: bool,
}

struct Pump {
    ctl: AbortController,
    shared: Rc<RefCell<Shared>>,
    src: Signal<Option<String>>,
}

impl Pump {
    fn start(url: &str, src: Signal<Option<String>>) -> Option<Pump> {
        let ctl = AbortController::new().ok()?;
        let init = RequestInit::new();
        init.set_signal(Some(&ctl.signal()));
        init.set_cache(RequestCache::NoStore);
        let fetched = dom::window()?.fetch_with_str_and_init(url, &init);
        let pump = Pump { ctl, shared: Rc::default(), src };
        pump.read(fetched);
        Some(pump)
    }

    fn read(&self, fetched: Promise) {
        let shared = self.shared.clone();
        let src = self.src.clone();
        spawn_local(async move {
            let Ok(answer) = JsFuture::from(fetched).await else { return };
            let Ok(res) = answer.dyn_into::<Response>() else { return };
            if !res.ok() {
                return;
            }
            let Some(body) = res.body() else { return };
            let reader: ReadableStreamDefaultReader = body.get_reader().unchecked_into();
            let mut parts = Parts::default();
            loop {
                let Ok(next) = JsFuture::from(reader.read()).await else { return };
                let done = Reflect::get(&next, &"done".into()).ok().and_then(|d| d.as_bool()).unwrap_or(true);
                if done {
                    return;
                }
                let Ok(value) = Reflect::get(&next, &"value".into()) else { return };
                let chunk = Uint8Array::new(&value).to_vec();
                if let Some(frame) = parts.push(&chunk) {
                    offer(&shared, &src, frame);
                }
            }
        });
    }

    /// Aborts the stream, cancels a pending frame and frees every object URL.
    fn stop(self) {
        self.ctl.abort();
        let (raf, urls) = {
            let mut s = self.shared.borrow_mut();
            s.stopped = true;
            s.pending = None;
            (s.raf.take(), std::mem::take(&mut s.urls))
        };
        if let (Some(id), Some(window)) = (raf, dom::window()) {
            let _ = window.cancel_animation_frame(id);
        }
        for url in urls {
            let _ = Url::revoke_object_url(&url);
        }
        self.src.set(None);
    }
}

/// Keeps `frame` as the next one to show and schedules the display for the next animation frame.
fn offer(shared: &Rc<RefCell<Shared>>, src: &Signal<Option<String>>, frame: Vec<u8>) {
    let schedule = {
        let mut s = shared.borrow_mut();
        if s.stopped {
            return;
        }
        s.pending = Some(frame);
        s.raf.is_none()
    };
    if !schedule {
        return;
    }
    let (show_shared, show_src) = (shared.clone(), src.clone());
    let callback = Closure::once_into_js(move |_: f64| show(&show_shared, &show_src));
    let id = dom::window().and_then(|w| w.request_animation_frame(callback.unchecked_ref()).ok());
    shared.borrow_mut().raf = id;
}

/// Turns the pending frame into an object URL, shows it, and frees the URLs that fell out of `KEPT_URLS`.
fn show(shared: &Rc<RefCell<Shared>>, src: &Signal<Option<String>>) {
    let url = {
        let mut s = shared.borrow_mut();
        s.raf = None;
        let Some(bytes) = s.pending.take() else { return };
        let Some(url) = object_url(&bytes) else { return };
        s.urls.push_back(url.clone());
        while s.urls.len() > KEPT_URLS {
            if let Some(old) = s.urls.pop_front() {
                let _ = Url::revoke_object_url(&old);
            }
        }
        url
    };
    src.set(Some(url));
}

fn object_url(bytes: &[u8]) -> Option<String> {
    let parts = Array::new();
    parts.push(&Uint8Array::from(bytes));
    let options = BlobPropertyBag::new();
    options.set_type("image/jpeg");
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
    Url::create_object_url_with_blob(&blob).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(body: &str) -> String {
        format!("--d2dlivepage\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n{body}\r\n", body.len())
    }

    #[test]
    fn content_length_is_case_insensitive_and_needs_digits() {
        assert_eq!(content_length(b"--b\r\nContent-Length: 12"), Some(12));
        assert_eq!(content_length(b"content-length:7"), Some(7));
        assert_eq!(content_length(b"Content-Length:   \r\nX"), None);
        assert_eq!(content_length(b"Content-Length: x"), None);
        assert_eq!(content_length(b"Content-Type: image/jpeg"), None);
    }

    #[test]
    fn parts_yield_each_frame_even_when_split_byte_by_byte() {
        let stream = [part("abc"), part("xy")].concat();
        let mut parts = Parts::default();
        let frames: Vec<Vec<u8>> = stream.as_bytes().chunks(1).filter_map(|c| parts.push(c)).collect();
        assert_eq!(frames, vec![b"abc".to_vec(), b"xy".to_vec()]);
    }

    #[test]
    fn a_chunk_with_several_frames_keeps_the_newest() {
        let stream = [part("abc"), part("xy")].concat();
        let mut parts = Parts::default();
        assert_eq!(parts.push(stream.as_bytes()), Some(b"xy".to_vec()));
    }

    #[test]
    fn a_part_without_a_length_is_skipped() {
        let mut parts = Parts::default();
        let stream = "--b\r\nX: 1\r\n\r\nzzz--b\r\nContent-Length: 2\r\n\r\nok";
        assert_eq!(parts.push(stream.as_bytes()), Some(b"ok".to_vec()));
    }
}
