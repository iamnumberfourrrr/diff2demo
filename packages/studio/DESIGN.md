---
name: diff2demo Studio
description: A storyboard pad for turning a Change into a narrated Demo; sheets on a cool pad, graphite ink, DataXight green for "where you are", three state pencils; light and dark.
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
  green-pencil: "#1d6b5a"
  green-wash: "#dff0ea"
  brand: "#80c149"
  on-brand: "#14180f"
  accent: "#4a8a1f"
  accent-ink: "#3d7019"
  accent-wash: "#ebf5e0"
typography:
  display:
    fontFamily: "Archivo Variable, Archivo, system-ui, sans-serif"
    fontSize: "40px"
    fontWeight: 800
    letterSpacing: "-0.01em"
    fontVariation: "'wdth' 66"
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
  pill: "9px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
  2xl: "24px"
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

The Demo is a storyboard: a cool grey pad (#e9edf2) with sheets laid on it, one sheet per Step, each holding the real Guide screenshot from its Take with its Narration beneath. The Studio is a working surface for review, not a dashboard. Filming marks the board in place, the way a director annotates frames with pencil.

Density is moderate and desktop-first: a three-column frame grid on the left, an inspector sheet on the right. Ink is graphite, rules are crisp 1px lines, corners are barely softened. DataXight green marks "where you are" and the one primary action; three pencils carry state (red for failure and correction, blue for running, teal-green for passed). Everything else is neutral, so a failed Step is the loudest thing on screen.

**Key Characteristics:**
- Cool pad ground, sheets, 1px rules; no decorative fills. Light and dark are the same board, day and night.
- Archivo at variable width: condensed for frame numbers, headings and labels, normal width for reading text.
- Fragment Mono only for selectors, SHAs, diffs and logs.
- DataXight green and the red, blue and green pencils are semantic and never decorative.
- Marks are drawn vector strokes (check, X, ring, brackets), not filled icons or stickers.

## Colors

A cool-neutral palette, one brand accent, three state pencils. Each has a stroke value and a pale wash for fills. Every token is defined once in `base.css` as `light-dark(light, dark)`; the hex values below are the light ones.

### Primary: DataXight Green
- **Brand Green** (#80c149): DataXight's primary color. Fills only, always with **On Brand** (#14180f) text: the logo tile, the primary button, text selection, count badges, the Pick label. Too light for strokes or text on a light sheet.
- **Accent** (#4a8a1f; dark #8fd15a): the stroke weight (3:1 on sheet): focus rings, the current nav and tab underline, selected frame, Action and Fingerprint box, the Pick hover box, Live Page click marks.
- **Accent Ink** (#3d7019; dark #9bd76a): the text weight (4.5:1): links, SHA chips, the open Demo's title, the "after" label of a Repair, the wordmark's "2".
- **Accent Wash** (#ebf5e0; dark #1c2a12): the open Demo in the sidebar, the selected Change, SHA chips, the "after" row of a Repair, a just-added Action.

### State pencils
- **Red Pencil** (#bd2a20): failed Steps, the failure banner border, the ring around a failed sheet, errors, the picked element. **Red Ink** (#a8231a) is the text-weight variant for small type on white or wash. **Red Wash** (#fbe8e5) fills failure surfaces and the "before" row of a Repair.
- **Blue Pencil** (#1d4fa8): running only: the live badge, running jobs and progress, the running banner. **Blue Wash** (#e1eaf8) backs them.
- **Green Pencil** (#1d6b5a): passed only: check marks, passed badge, done jobs, Rendered. It leans teal so it never reads as the yellow-green accent. **Green Wash** (#dff0ea) backs passed badges and ok banners.

### Neutral
- **Cool Pad** (#e9edf2): the page ground under every screen.
- **Sheet** (#ffffff; dark #161a20): frames, inspector, top bar, inputs, menus.
- **Paper** (#f8f9fb) and **Paper Grey** (#eef1f5): image wells, hover fills, disabled fields, skeleton base.
- **Graphite Ink** (#1d2128; dark #e6e9ee): primary text and inverted fills (current rail Step, pressed toggle, Action number, Current badge) whose label is Sheet.
- **Ink Soft** (#444c5a) and **Ink Quiet** (#596273): secondary and tertiary text; both hold AA on sheet and pad in both themes.
- **Hairline Rule** (#c9d0da): resting borders between and inside sheets. **Strong Rule** (#8f99a9): control borders, image wells, popover edges.

### Dark
The same board at night: pad #0d1014, sheets lifted to #161a20, Paper #1b2027 and Paper Grey #222831 above them, Ink #e6e9ee. Pencils brighten to keep contrast (red #f2766c, blue #7aa7f5, green #5cc8b0, accent #8fd15a); washes turn to deep tints. Floating layers keep their shadow, darker. The Studio follows the OS until the top-bar Theme button (System → Light → Dark) pins a choice; index.html applies a pinned choice before first paint.

### Named Rules
**The Pencil Rule.** Green accent marks only where you are and the primary action; red only failures and corrections; blue only running; teal-green only passed. No color ever decorates.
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

Desktop-only, built for 1440 and down to about 1100. The screen is a fixed-height column: a 56px top bar, then the screen body that scrolls inside its own panes. The Demo workspace is a two-column grid: frame grid left (fluid), inspector right at `clamp(340px, 34vw, 520px)`, 24px gap and a hairline divider. Frames sit in three columns 16px apart and drop to two at 1180px and below.

Spacing runs on a 4px scale: 4, 8, 12, 16, 20, 24 (2px and 6px only inside a control or a title-plus-meta pair). Page gutters and the top bar's side padding are 24px; sheets pad 20px (project, panel), 16px (Start Point, inspector panels) and 12px (frames, Steps, Actions); sheets stack 16px apart. Inside a sheet the rhythm is tight-then-generous: 8px from a heading to its content and between a field and its button, 20px between groups, with each rule-separated group opening 20px above its rule and 16 to 20px below it, so headings sit closer to what they label than to what came before. Small tools share a row with the label they belong to rather than taking a row of their own (the Step's move and remove buttons sit on the Narration label's row). Rows that grow sideways are size containers and shed words by their own width, never by viewport: the top bar drops the Change crumb below 1000px, then the Film, Render, Live Pages and Jobs labels below 900px; the Live Page toolbar drops the Pick, Teach, Next Step and Replay labels below 600px and wraps rather than running under the Step pane. Collapsed labels stay as screen-reader text. The failure banner sits between the top bar and the grid, and the Repair proposal leads the inspector. A "Skip to content" button is the first tab stop and focuses the screen's `<main>`.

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
- **Default:** Sheet fill, graphite label (600, width 90%); hover Paper Grey with Ink Soft border; active Hairline Rule fill.
- **Primary:** Brand Green fill, On Brand label; hover a step deeper. One per view: Render, Plan, Film.
- **Danger:** Red Ink label and Red Pencil border; hover Red Wash.
- **Disabled:** Paper Grey, Ink Quiet label, Hairline border.
- **Icon button:** same border, hover shifts border to Ink Soft.

### Chips and Badges
- **Style:** 3px radius, 1px border, 13px condensed label. Neutral is Paper with Strong Rule. Passed, failed and live use the matching pencil text, border and wash. SHA chips are mono Accent Ink on Accent Wash.

### Frame (signature)
A 4px sheet with 12px padding: frame number, status and duration on top, a 16:9 screenshot well, Narration, then Action lines in mono. Hover darkens the border to Ink Quiet; selected is an Accent border; focus is a 2px Accent outline offset 3px. A 30px stamp in the corner holds a drawn green check or red X. A failed frame gets the red ring and a red "Repair ready" tab straddling its top edge.

### Inspector
A sheet at 4px radius, 16px padding, 14px gap. Order: Repair proposal, Narration, voice, Guide shot with Fingerprint boxes. The Repair shows before (Red Wash) and after (Accent Wash) rows with struck-through old values.

### Inputs / Fields
- **Style:** Sheet fill, 1px Strong Rule, 4px radius, 7px 10px padding. Labels are condensed 600 13px above.
- **Focus:** 2px Accent outline, border turns Accent.
- **Error:** Red Pencil border and a faint red-white fill. **Disabled:** Paper Grey, dashed border.

### Navigation
Sheet-colored 56px top bar, hairline-strong bottom border. Logo at left (the mark, a diff's plus and minus turning into a play button on a Brand Green tile, plus the wordmark), Projects and Demo tabs (condensed 600; active has Ink text and a 3px Accent underline), Change identity crumb, then Film and Render, Live Pages, Jobs and Theme at the right. Below 1180px the gaps tighten and the render note hides.

### Banners
Grid of icon, text, action. Failure is Red Wash with 1.5px Red Pencil border; ok is green; running is blue; quiet is Paper with Strong Rule.

### Projects screen
One Project at a time (`#/project/<id>`, else the first), picked from the sidebar. The Project opens with its name at 40px condensed and its path in mono, the git button and Settings at the right. If the config is missing or unreadable, a failure banner comes next with "Open settings". Then **Demos**: a board of sheets (`auto-fill`, 220px minimum), each with the first Guide shot at 16:9 on top and, below it, the title, state badge, where it came from (SHA chip, `uncommitted`, or `Brief`) and Steps · age. Demos that need a decision come first and wear the red ring; work in flight comes next. Then **New Demo**: one sheet whose tabs pick the source (From commits, From a Brief, Blank, and Pull request off until M3). The Changes list is a bordered, scrolling box with picked rows in Accent Wash, and the primary button sits at the foot. Settings (config and Remove) opens as a 640px sheet from the right edge over a dimmed page. The side column is one sheet split by a rule: **Add a Project** (path field and Add button on one line, a one-line hint below), then **Auth Profiles** (one row per profile: name, then origins · saved age with the exact time on hover; the sign-in form folds behind "New" unless there are none yet). It sticks while the Project scrolls and moves under it below 1180px.

**Many Projects.** The sidebar is the only Project switcher. It lists every Project as one row with its Demo count and expands only the Project on screen (the one shown, or the open Demo's), so it grows by one row per Project, not by every Demo.

## Do's and Don'ts

### Do:
- **Do** keep every state in a pencil color and every non-state surface neutral.
- **Do** put the failure first: banner, red ring, then Repair at the top of the inspector.
- **Do** show the real screenshot before describing it.
- **Do** draw marks as square-capped 2.5px vector strokes and animate them in with a draw or clip reveal.
- **Do** use a 2px Accent focus outline on every interactive element.
- **Do** define every new color as a `light-dark()` token in `base.css`; never a raw hex or `#fff` in a component rule.
- **Do** honor `prefers-reduced-motion`: every animation and transition finishes at once and loops play a single pass, so end states stay and nothing spins. Sidebar and Step pane open instantly (no width animation); their content arrives on transform and opacity.
- **Do** use tabular numerals and the width axis for numerals and labels.

### Don't:
- **Don't** use green, red or blue for decoration or hover flourish, or put Brand Green behind light text.
- **Don't** put a resting shadow on a sheet; shadows are for floating layers.
- **Don't** exceed 4px radius on sheets and controls, or add pill shapes beyond the count badge.
- **Don't** set prose in Fragment Mono or selectors in Archivo.
- **Don't** build a grey sidebar-and-cards dashboard or a JSON editor beside a preview; the frame grid is the document.
