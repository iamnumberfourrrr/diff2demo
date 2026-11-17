//! Browser-persisted state the shell shares: theme, open Demo tabs, stored flags, and the top-bar
//! popover. Port of the TS `src/lib/` folder; renamed because `lib` clashes with the crate root.

pub mod live_sync;
pub mod open_demos;
pub mod plan;
pub mod popover;
pub mod run;
pub mod stored;
pub mod theme;
