//! Port of `LogoMark.tsx`: the brand square with a play glyph. Drawn inline so the header needs no image request.

use crate::dom::E;

pub fn logo_mark(size: u32) -> E {
    let px = size.to_string();
    E::svg("svg")
        .attr("width", &px)
        .attr("height", &px)
        .attr("viewBox", "0 0 24 24")
        .attr("aria-hidden", "true")
        .child(
            E::svg("rect")
                .attr("x", "1")
                .attr("y", "1")
                .attr("width", "22")
                .attr("height", "22")
                .attr("rx", "4")
                .attr("fill", "var(--brand)"),
        )
        .child(
            E::svg("path")
                .attr("d", "M5 8.5h5M7.5 6v5M5 15.5h5")
                .attr("fill", "none")
                .attr("stroke", "var(--on-brand)")
                .attr("stroke-width", "2.5")
                .attr("stroke-linecap", "square"),
        )
        .child(
            E::svg("path")
                .attr("d", "M13 6.5v11l7-5.5z")
                .attr("fill", "var(--on-brand)"),
        )
}
