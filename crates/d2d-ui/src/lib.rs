//! The Studio web UI (wasm32, hand-rolled on web-sys; see README.md, PORTING.md, SIZE.md).
//!
//! Modules are pure logic first (router, format, reactive core) so `cargo test -p d2d-ui` runs them on the host;
//! DOM code is in `dom`/`ui`/`components`/`screens` and only does anything in a browser.

pub mod api;
pub mod app;
pub mod components;
pub mod dom;
pub mod format;
pub mod router;
pub mod rt;
pub mod screens;
pub mod support;
pub mod ui;
