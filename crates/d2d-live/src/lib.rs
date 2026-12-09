//! The Live Page: the interactive browser tab Studio drives, streams and teaches from. Port of `packages/core/src/live/`.
//!
//! Public API, one line per item:
//! - `open_live_page(&LiveOptions) -> Result<Arc<dyn LivePage>>`: opens a Live Page on a Target App. `RunEngine`'s
//!   `Engine::open_live_page` calls it.
//! - `LiveOptions`, `LivePage`: defined in `d2d_studio::engine`, not here. The trait stays there so `d2d-studio` never
//!   depends on this crate.
//! - `page`: the `LivePage` implementation (`Live`, private). Its only public item is `open_live_page`, re-exported above.
//! - `target::label_of`: the plain-words label of an element (role and name, or its tag).
//! - `target::pick_candidates`: the selector candidates for an element, in the order they are tried.
//! - `target::round_box`: rounds a box to whole CSS px, halves up, as JavaScript's `Math.round` does.
//! - `target::pick_target`: describes the element at a point as a `LiveTarget`, ignoring `skip` when given.
//! - `target::hover_target`: as `pick_target`, but `None` when nothing describable is under the point.
//! - `target::focused_target`: the focused element as a `LiveTarget`, or `None`.
//! - `target::drop_target`: the element under a drag's release point, skipping the dragged element.
//! - `target::field_value`: a field's value, waiting up to 1 s for its selector to match.
//! - `target::copy_text`: the text the author selected on the page.
//! - `target::has_selection`: whether the top page has a non-blank text selection.
//! - `teach::Clock`: a millisecond clock. Production uses `now_millis`; tests inject a fake.
//! - `teach::NetworkWatch`: counts in-flight requests, so a click that waits on the network is taught with a wait.
//!   `new`/`wall` build it; `request_started`/`request_ended` count a request; `slow_since` says whether requests
//!   outlasted the slow threshold after a time.
//! - `teach::Teacher`: turns the author's clicks, typing, keys, scrolls, drags and navigation into Plan Actions.
//!   `on`/`held`: the Teach switch and the modifiers held. `new`: a Teacher with Teach off. `take`: Actions taught
//!   since the last call. `reset`: clears pending input, the timer and taught Actions. `pending_target`: the field being
//!   typed into. `focus`: leaving a field teaches its pending fill. `flush`: teaches that fill when its value changed;
//!   call before the field is removed. `click`, `double_click`, `scroll`, `drag`, `select`, `goto`: teach that gesture.
//!   `key_down`/`key_up`: track modifiers and return the key combo to teach. `press`: teaches a key press in its field.
//! - `watch::Watch`: Teach in a browser window the author drives by hand (`diff2demo teach`, the Studio's *Show it in a
//!   browser*). `open` opens the window and starts watching; `counts`, `is_done`; `finish` returns what was taught.
//!
//! Synchronous by design: no async runtime. Each Live Page has one lock for its operations; event handlers never take it.

pub mod page;
pub mod target;
pub mod teach;
pub mod watch;

pub use page::open_live_page;
pub use watch::{Watch, WatchOptions};
