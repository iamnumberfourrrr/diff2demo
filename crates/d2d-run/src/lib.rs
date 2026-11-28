//! Filming a Plan (ADR 0008 Takes, ADR 0012 Target App): the Rust port of `packages/core/src/{takes,produce,server}.ts`.
//! Each Step is filmed on its own into a Take; the Takes are joined into the Demo.

pub mod app;
pub mod produce;
pub mod record;
mod screen;
pub mod server;
pub mod takes;

pub use produce::{ProduceError, ProduceOptions, ProduceResult, display_path, produce, save_plan};
pub use server::{TargetApp, is_local, start_target_app};
pub use takes::{
    Take, TakeSet, TakeState, TakeStatus, before_digest, join_takes, load_takes, missing_takes, prune_takes,
    save_takes, step_digest, take_shots, take_statuses, takes_signature,
};
pub use record::{RecordOptions, RecordProgress, RepairDecision, SetupState, TakeRunState, record_takes};
