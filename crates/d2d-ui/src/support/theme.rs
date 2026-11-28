//! The theme choice: `system` follows the OS, `light` and `dark` pin the Studio. Port of
//! lib/theme.ts. The key is also read by the inline script in index.html, which applies the choice
//! before first paint so the page never flashes the wrong palette.

use crate::dom;
use crate::rt::Signal;

pub const KEY: &str = "d2d.theme";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    /// Anything that is not `light` or `dark` (including a missing key) means system.
    pub fn parse(value: Option<&str>) -> Theme {
        match value {
            Some("light") => Theme::Light,
            Some("dark") => Theme::Dark,
            _ => Theme::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    /// Order the top-bar toggle cycles through: System, Light, Dark, back to System.
    pub fn next(self) -> Theme {
        match self {
            Theme::System => Theme::Light,
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::System,
        }
    }
}

thread_local! {
    static THEME: Signal<Theme> = Signal::new(Theme::parse(dom::storage_get(KEY).as_deref()));
}

/// The current theme. Reading inside an effect subscribes to changes.
pub fn current() -> Theme {
    THEME.with(|theme| theme.get())
}

/// Stores the choice and mirrors it to `<html data-theme>`. `System` removes both, so the OS
/// preference applies again.
pub fn set(next: Theme) {
    THEME.with(|theme| theme.set(next));
    match next {
        Theme::System => {
            dom::storage_remove(KEY);
            dom::set_root_theme(None);
        }
        pinned => {
            dom::storage_set(KEY, pinned.as_str());
            dom::set_root_theme(Some(pinned.as_str()));
        }
    }
}
