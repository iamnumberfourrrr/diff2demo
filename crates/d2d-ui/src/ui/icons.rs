//! Inline SVG icons. The bodies are Lucide paths kept in `icon_data.rs`, so the Studio ships no icon font or
//! sprite sheet, and the build never runs Node.

use crate::dom::E;
pub use super::icon_data::Icon;

/// An icon drawn at `size` px, inheriting colour from `currentColor`. Decorative: hidden from assistive tech,
/// so the owning control must carry the accessible name.
pub fn icon(which: Icon, size: u32) -> E {
    let px = size.to_string();
    let svg = E::svg("svg")
        .attr("width", &px)
        .attr("height", &px)
        .attr("viewBox", "0 0 24 24")
        .attr("fill", "none")
        .attr("stroke", "currentColor")
        .attr("stroke-width", "1.75")
        .attr("stroke-linecap", "round")
        .attr("stroke-linejoin", "round")
        .attr("aria-hidden", "true");
    svg.el().set_inner_html(which.body());
    svg
}
