//! The Live Page of a Demo. Port of `packages/studio/src/components/live/`.

pub mod frames;
pub mod input;
pub mod off_plan_banner;
pub mod pick_menus;
pub mod stage;
pub mod surface;
pub mod toolbar;

pub use stage::{live_stage, Retarget};
