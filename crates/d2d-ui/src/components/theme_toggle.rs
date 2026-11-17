//! Port of `ThemeToggle.tsx`: cycles System, Light, Dark. The glyph and the caption name the current choice.

use crate::dom::E;
use crate::support::theme::{self, Theme};
use crate::ui::icons::{icon, Icon};

fn label(t: Theme) -> &'static str {
    match t {
        Theme::System => "System",
        Theme::Light => "Light",
        Theme::Dark => "Dark",
    }
}

fn glyph(t: Theme) -> Icon {
    match t {
        Theme::System => Icon::Monitor,
        Theme::Light => Icon::Sun,
        Theme::Dark => Icon::Moon,
    }
}

/// Reads the theme signal, so the caption follows the choice when it changes.
fn caption() -> String {
    let now = theme::current();
    format!("Theme: {}. Switch to {}", label(now), label(now.next()))
}

pub fn theme_toggle() -> E {
    E::new("button")
        .class("btn small")
        .attr("type", "button")
        .bind_attr_with("aria-label", || Some(caption()))
        .bind_attr_with("title", || Some(caption()))
        .region(theme::current, |t| vec![icon(glyph(*t), 16)])
        .on_click(|| theme::set(theme::current().next()))
}
