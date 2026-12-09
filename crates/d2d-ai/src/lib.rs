//! The AI half of diff2demo: reads a git Change, detects a project, and asks a planner
//! (Anthropic, OpenAI-compatible, OpenRouter, or the `claude` CLI) to write a Plan,
//! Narration lines, or a Repair.
//!
//! - [`change`]: `read_change`, `read_uncommitted`, `uncommitted_files`, `ordered_commits`.
//! - [`detect`]: `detect_project`.
//! - [`planner`]: the `Planner` trait, `PlannerRequest`, `create_planner`, `default_planner_config`.
//! - [`author`]: `plan_demo`, `draft_narration`, `Repairer`, `Failure`, `Repair`, `planner_repairer`.
//!
//! Everything is synchronous: calls block the calling thread, and cancellation is
//! `d2d_types::util::Cancel`, checked between steps and while waiting on child processes.

pub mod author;
pub mod change;
pub mod detect;
pub mod import;
pub mod planner;

mod js;
mod regex;
