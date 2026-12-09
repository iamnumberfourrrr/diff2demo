//! Shared vocabulary of diff2demo: the Plan v2 contract, the committed config, per-user state, errors, and the
//! small blocking helpers every other crate uses (HTTP through `curl`, cancellation, logging, base64, time).
//!
//! The whole program is synchronous: work that waits (a browser, ffmpeg, a model) runs on its own thread and is
//! cancelled through [`Cancel`]. There is no async runtime, which is a large part of why the binary is small.

pub mod config;
pub mod device;
pub mod error;
pub mod http;
pub mod ledger;
pub mod plan;
pub mod taught;
pub mod user;
pub mod util;

pub use error::{Error, Result};
pub use util::{Cancel, Log};
