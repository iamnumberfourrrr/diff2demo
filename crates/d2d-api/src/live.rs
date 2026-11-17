//! The Live Page's wire types (ADR 0009); port of `packages/core/src/live/types.ts`.

use d2d_types::plan::{Action, Fingerprint, Rect};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum KeyPhase {
    Down,
    Up,
}

/// Input the author gives the Live Page, in viewport CSS px. `key` is a DOM `KeyboardEvent.key` ("a", "Enter", "Shift").
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum LiveInput {
    Move { x: f64, y: f64 },
    #[serde(rename_all = "camelCase")]
    Down { x: f64, y: f64, button: MouseButton, click_count: u32 },
    #[serde(rename_all = "camelCase")]
    Up { x: f64, y: f64, button: MouseButton, click_count: u32 },
    Wheel { x: f64, y: f64, dx: f64, dy: f64 },
    Key { phase: KeyPhase, key: String },
    /// Pasted text or a finished IME composition, inserted at the caret.
    Text { text: String },
}

/// What a Pick turns into: the Action written into the Step.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PickVerb {
    Click,
    Fill,
    Select,
    Hover,
    Highlight,
    Drag,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LiveOption {
    pub value: String,
    pub label: String,
}

/// text: input/textarea/contenteditable (Type into); select: a native `<select>`; other: anything else.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    Text,
    Select,
    Other,
}

/// An element on the Live Page, resolved to selectors that match it alone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LiveTarget {
    /// In viewport CSS px.
    #[serde(rename = "box")]
    pub rect: Rect,
    /// Best selector (unique when picked); `frame >>> inner` for elements in iframes.
    pub selector: String,
    /// Other unique selectors, best first.
    pub alternatives: Vec<String>,
    pub fingerprint: Fingerprint,
    /// Plain words for the author, e.g. `button "Save"`.
    pub label: String,
    pub kind: TargetKind,
    /// kind `select`: its options.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub options: Option<Vec<LiveOption>>,
}

/// A native `<select>` was pressed: its popup cannot be streamed, so the Studio shows these options.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LiveChoose {
    #[serde(rename = "box")]
    pub rect: Rect,
    pub options: Vec<LiveOption>,
}

/// What the Live Page did with a request, beyond the page itself changing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LiveResult {
    /// URL after the request.
    pub url: String,
    /// Teach: Actions to append to the Step being taught, in order (may be empty).
    pub taught: Vec<Action>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub choose: Option<LiveChoose>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LiveState {
    Opening,
    Live,
    Frozen,
    Replaying,
    Closed,
    Error,
}
