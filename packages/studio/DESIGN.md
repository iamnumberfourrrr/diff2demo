---
name: diff2demo Studio
description: A storyboard pad for turning a Change into a narrated Demo; white sheets, graphite ink, three pencil colors.
colors:
  pad: "#e9edf2"
  paper: "#f8f9fb"
  paper-2: "#eef1f5"
  sheet: "#ffffff"
  ink: "#1d2128"
  ink-2: "#444c5a"
  ink-3: "#596273"
  rule: "#c9d0da"
  rule-strong: "#8f99a9"
  red-pencil: "#bd2a20"
  red-ink: "#a8231a"
  red-wash: "#fbe8e5"
  blue-pencil: "#1d4fa8"
  blue-wash: "#e1eaf8"
  green-pencil: "#2f6e49"
  green-wash: "#e1f0e6"
typography:
  frame-number:
    fontFamily: "Archivo Variable, Archivo, system-ui, sans-serif"
    fontSize: "30px"
    fontWeight: 800
    lineHeight: 1
    fontVariation: "'wdth' 66"
  brand:
    fontFamily: "Archivo Variable, Archivo, system-ui, sans-serif"
    fontSize: "22px"
    fontWeight: 800
    letterSpacing: "0.01em"
    fontVariation: "'wdth' 62"
  heading:
    fontFamily: "Archivo Variable, Archivo, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 800
    fontVariation: "'wdth' 66"
  title:
    fontFamily: "Archivo Variable, Archivo, system-ui, sans-serif"
    fontSize: "15px"
    fontWeight: 700
    fontVariation: "'wdth' 85"
  body:
    fontFamily: "Archivo Variable, Archivo, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
  label:
    fontFamily: "Archivo Variable, Archivo, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 600
    fontVariation: "'wdth' 85"
  code:
    fontFamily: "Fragment Mono, ui-monospace, monospace"
    fontSize: "12px"
    letterSpacing: "0"
rounded:
  xs: "3px"
  sm: "4px"
  md: "6px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "20px"
components:
  button:
    backgroundColor: "{colors.sheet}"
    textColor: "{colors.ink}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    height: "34px"
    padding: "0 14px"
  button-hover:
    backgroundColor: "{colors.paper-2}"
  button-primary:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.sheet}"
    rounded: "{rounded.sm}"
    height: "34px"
  button-danger:
    backgroundColor: "{colors.sheet}"
    textColor: "{colors.red-ink}"
    rounded: "{rounded.sm}"
  input:
    backgroundColor: "{colors.sheet}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "7px 10px"
  badge-passed:
    backgroundColor: "{colors.green-wash}"
    textColor: "{colors.green-pencil}"
    rounded: "{rounded.xs}"
    padding: "2px 9px"
  badge-failed:
    backgroundColor: "{colors.red-wash}"
    textColor: "{colors.red-ink}"
    rounded: "{rounded.xs}"
    padding: "2px 9px"
  badge-live:
    backgroundColor: "{colors.blue-wash}"
    textColor: "{colors.blue-pencil}"
    rounded: "{rounded.xs}"
    padding: "2px 9px"
  banner-failure:
    backgroundColor: "{colors.red-wash}"
    textColor: "{colors.ink}"
    rounded: "{rounded.md}"
    padding: "12px 14px"
  frame:
    backgroundColor: "{colors.sheet}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "12px"
  inspector:
    backgroundColor: "{colors.sheet}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "16px"
  top-bar:
    backgroundColor: "{colors.sheet}"
    textColor: "{colors.ink}"
    height: "56px"
    padding: "0 20px"
---

# Design System: diff2demo Studio

## Overview

**Creative North Star: "The Storyboard"**

The Demo is a storyboard: a cool grey pad (#e9edf2) with white sheets laid on it, one sheet per Step, each holding the real Guide screenshot from its Take with its Narration beneath. The Studio is a working surface for review, not a dashboard. Filming marks the board in place, the way a director annotates frames with pencil, and the marks are the only color on the page.

Density is moderate and desktop-first: a three-column frame grid on the left, an inspector sheet on the right. Ink is graphite, rules are crisp 1px lines, corners are barely softened. Three pencil colors carry all state meaning (red for failure and correction, blue for selection, focus and notes, green for passed). Everything else is neutral, so a failed Step is the loudest thing on screen.

**Key Characteristics:**
- Cool pad ground, white sheets, 1px rules; no decorative fills.
- Archivo at variable width: condensed for frame numbers, headings and labels, normal width for reading text.
- Fragment Mono only for selectors, SHAs, diffs and logs.
- Red, blue and green pencil are semantic and never decorative.
- Marks are drawn vector strokes (check, X, ring, brackets), not filled icons or stickers.

## Colors

A cool-neutral palette with exactly three semantic accents. Each accent has a strong stroke value and a pale wash for fills.

### Primary
- **Blue Pencil** (#1d4fa8): selection, focus rings, the current nav tab underline, SHA chips, Fingerprint-box selection, links, text selection, running state. Marks "where you are" and "what you may edit".

### Secondary
- **Red Pencil** (#bd2a20): failed Steps, the failure banner border, the ring around a failed sheet, the brand mark glyph, errors. **Red Ink** (#a8231a) is the text-weight variant for small type on white or wash. **Red Wash** (#fbe8e5) fills failure surfaces and the "before" row of a Repair.
- **Green Pencil** (#2f6e49): passed only: check marks, passed badge, done jobs. **Green Wash** (#e1f0e6) backs passed badges and ok banners.

### Neutral
- **Cool Pad** (#e9edf2): the page ground under every screen.
- **Sheet White** (#ffffff): frames, inspector, top bar, inputs, menus.
- **Paper** (#f8f9fb) and **Paper Grey** (#eef1f5): image wells, hover fills, disabled fields, skeleton base.
- **Graphite Ink** (#1d2128): primary text and the primary button fill.
- **Ink Soft** (#444c5a) and **Ink Quiet** (#596273): secondary and tertiary text; both hold AA on sheet and pad.
- **Hairline Rule** (#c9d0da): resting borders between and inside sheets. **Strong Rule** (#8f99a9): control borders, image wells, popover edges.

### Named Rules
**The Pencil Rule.** Red marks only failures and corrections, blue only selection, focus and notes, green only passed. A pencil color never decorates.
**The Silent Ground Rule.** Everything that is not a state is neutral. If nothing failed, nothing is red.

## Typography

**Display Font:** Archivo Variable (with Archivo, system-ui, sans-serif)
**Body Font:** Archivo Variable at normal width
**Label/Mono Font:** Fragment Mono (with ui-monospace)

**Character:** Archivo squeezed along its width axis reads like stenciled storyboard lettering; at normal width it is a plain, legible reading face. Numbers are tabular throughout.

### Hierarchy
- **Frame number / inspector title** (800, 30px, 1.0, width 66%): the numeral of a Step, the inspector heading.
- **Brand** (800, 22px, width 62%, +0.01em): the diff2demo wordmark only.
- **Heading** (800, 18px, width 66%): Repair heading and similar sheet titles.
- **Title** (700, 15px, width 85%): banner lead line.
- **Body** (400, 14px, 1.45): base text; secondary copy drops to 13px, helper text to 12.5px.
- **Label** (600, 13px, width 85-90%): buttons, field labels, badges, tabs, frame status.
- **Code** (Fragment Mono, 12-12.5px, no tracking): selectors, SHAs, diffs, logs.

### Named Rules
**The Width Axis Rule.** Condense (width 62-90%) for numerals, headings and labels; keep normal width for Narration and prose.
**The Mono Is Code Rule.** Fragment Mono appears only where the text is a selector, SHA, diff line, path or log.

## Layout

Desktop-only, built for 1440 and down to about 1180. The screen is a fixed-height column: a 56px top bar, then the screen body that scrolls inside its own panes. The Demo workspace is a two-column grid: frame grid left (fluid), inspector right at `clamp(360px, 42vw, 600px)`, 20px gap and a hairline divider. Frames sit in three columns (gap 18px by 22px) and drop to two at 1180px and below. Page padding is 20px; sheet padding is 12px (frames) and 16px (inspector). Rhythm steps are 4, 8, 12, 20px, with 10, 14 and 18px for control and section gaps. The failure banner sits between the top bar and the grid, and the Repair proposal leads the inspector.

Known limit: mobile (390px) is not a product target; the top bar overflows there and a 760px query only adjusts the Demo screen.

## Elevation & Depth

Flat by default. Depth is conveyed by sheets on the pad, 1px rules and tonal steps (pad, paper, sheet), not by shadows. Shadow appears only on floating layers.

### Shadow Vocabulary
- **Popover** (`box-shadow: 0 12px 28px -10px rgba(29, 33, 40, 0.35)`): jobs popover and the Demo menu.
- **Dialog** (`box-shadow: 0 16px 40px -12px rgba(29, 33, 40, 0.45)`): the element Picker.
- **Selection halo** (`box-shadow: 0 0 0 3px rgba(29, 79, 168, 0.25)`): a selected Fingerprint box.

### Named Rules
**The Sheet Rule.** Resting sheets have a border and no shadow. A shadow means the layer floats above the board.

## Shapes

Small, crisp, rectilinear. Controls, frames and the inspector use 4px radius; badges, stamps and image wells 3px; the failure banner, popovers and the picker 6px. Borders are 1px (1.5px on the failure banner and the repair tab, 2px on selection outlines). The count pill is the only full round. Failed sheets get a red-pencil ring drawn outside the border; missing screenshots are dashed with diagonal hatching. Marks (check, X, ring, brackets) are square-capped vector strokes at 2.5px.

## Components

### Buttons
- **Shape:** 4px radius, 34px tall (28px small), 1px Strong Rule border.
- **Default:** white sheet, graphite label (600, width 90%); hover Paper Grey with Ink Soft border; active Hairline Rule fill.
- **Primary:** Graphite Ink fill, white label; hover #333a46.
- **Danger:** Red Ink label and Red Pencil border; hover Red Wash.
- **Disabled:** Paper Grey, Ink Quiet label, Hairline border.
- **Icon button:** same border, hover shifts border to Ink Soft.

### Chips and Badges
- **Style:** 3px radius, 1px border, 13px condensed label. Neutral is Paper with Strong Rule. Passed, failed and live use the matching pencil text, border and wash. SHA chips are mono on Blue Wash.

### Frame (signature)
A white 4px sheet with 12px padding: frame number, status and duration on top, a 16:9 screenshot well, Narration, then Action lines in mono. Hover darkens the border to Ink Quiet; selected is Blue Pencil border; focus is a 2px blue outline offset 3px. A 30px stamp in the corner holds a drawn green check or red X. A failed frame gets the red ring and a red "Repair ready" tab straddling its top edge.

### Inspector
A white sheet at 4px radius, 16px padding, 14px gap. Order: Repair proposal, Narration, voice, Guide shot with Fingerprint boxes. The Repair shows before (Red Wash) and after (Blue Wash) rows with struck-through old values.

### Inputs / Fields
- **Style:** white, 1px Strong Rule, 4px radius, 7px 10px padding. Labels are condensed 600 13px above.
- **Focus:** 2px Blue Pencil outline, border turns blue.
- **Error:** Red Pencil border and a faint red-white fill. **Disabled:** Paper Grey, dashed border.

### Navigation
White 56px top bar, hairline-strong bottom border. Wordmark at left, Projects and Demo tabs (condensed 600; active has Ink text and a 3px Blue Pencil underline), Change identity crumb, then Film and Render at the right. Below 1180px the gaps tighten and the render note hides.

### Banners
Grid of icon, text, action. Failure is Red Wash with 1.5px Red Pencil border; ok is green; running is blue; quiet is Paper with Strong Rule.

## Do's and Don'ts

### Do:
- **Do** keep every state in a pencil color and every non-state surface neutral.
- **Do** put the failure first: banner, red ring, then Repair at the top of the inspector.
- **Do** show the real screenshot before describing it.
- **Do** draw marks as square-capped 2.5px vector strokes and animate them in with a draw or clip reveal.
- **Do** use a 2px Blue Pencil focus outline on every interactive element.
- **Do** honor `prefers-reduced-motion`; animations collapse to 1ms.
- **Do** use tabular numerals and the width axis for numerals and labels.

### Don't:
- **Don't** use red, blue or green for decoration, hover flourish or branding beyond the red brand glyph.
- **Don't** put a resting shadow on a sheet; shadows are for floating layers.
- **Don't** exceed 4px radius on sheets and controls, or add pill shapes beyond the count badge.
- **Don't** set prose in Fragment Mono or selectors in Archivo.
- **Don't** build a grey sidebar-and-cards dashboard or a JSON editor beside a preview; the frame grid is the document.
