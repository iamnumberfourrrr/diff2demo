//! The Studio shell: top bar, Demo tabs, Jobs and Live Pages popovers, the projects sidebar, the theme toggle.

pub mod action_fields;
pub mod auth_profiles;
pub mod change_list;
pub mod config_editor;
pub mod demo_board;
pub mod demo_tabs;
pub mod fields;
pub mod frame_grid;
pub mod project_settings;
pub mod git_controls;
pub mod marks;
pub mod action_list;
pub mod guide_shot;
pub mod jobs;
pub mod live;
pub mod live_pages;
pub mod logo_mark;
pub mod new_demo;
pub mod outputs_tab;
pub mod project_sidebar;
pub mod project_workspace;
pub mod theme_toggle;
pub mod top_bar;
pub mod repair_card;
pub mod start_point;
pub mod step_detail;
pub mod step_pane;

/// Class list of a `.badge`, optionally with a tone class (`passed`, `failed`, `live`, `done`, `current`).
pub fn badge_class(extra: &str) -> String {
    if extra.is_empty() {
        "badge small".to_owned()
    } else {
        format!("badge small {extra}")
    }
}
