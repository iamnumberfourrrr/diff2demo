//! Request and response bodies of the routes that are not a plain DTO (see the route table in the server).

use d2d_types::plan::{Action, Plan};
use serde::{Deserialize, Serialize};

use crate::live::{LiveInput, PickVerb};

/// `POST /api/projects`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AddProject {
    pub path: String,
}

/// `POST /api/projects/:pid/demos`. The server tries the shapes in this order (`uncommitted`, `brief`, `shas`, `title`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum CreateDemo {
    Uncommitted {
        uncommitted: bool,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        hint: Option<String>,
    },
    Brief {
        brief: String,
    },
    Shas {
        shas: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        hint: Option<String>,
    },
    /// A Plan read from a Chrome Recorder export, a Playwright test or a Cypress test.
    Import {
        import: ImportFile,
    },
    Blank {
        title: String,
    },
}

/// A file to Import: `POST /api/projects/:pid/import` reads it and says what it found, without creating a Demo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ImportFile {
    /// The file's name; its extension helps tell a recording from a test.
    pub name: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    pub title: String,
    /// What the file was read as, e.g. "Playwright test".
    pub source: String,
    pub steps: u32,
    /// What was left out, and why.
    pub notes: Vec<String>,
}

/// `POST /api/projects/:pid/teach`: open a browser window for the author to show the Demo in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartTeach {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub start_path: Option<String>,
    /// A Talk-through: listen to the microphone, and make what is said the Narration.
    #[serde(default)]
    pub talk: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeachStarted {
    pub teach_id: String,
}

/// `GET /api/teach/:id`
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeachStatus {
    pub actions: u32,
    /// The Step the author is on, from 1.
    pub step: u32,
    /// The author pressed Done in the window, or closed it.
    pub done: bool,
}

/// `POST /api/teach/:id/finish`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TeachFinished {
    pub demo: crate::DemoSummary,
    pub notes: Vec<String>,
}

/// `POST /api/demos/:did/rewrite`: change the Plan the way `say` asks.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rewrite {
    pub plan: Plan,
    pub say: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rewritten {
    pub plan: Plan,
    /// One line per difference, in the author's Step numbers.
    pub changes: Vec<String>,
}

/// `POST /api/projects/:pid/git/switch`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GitSwitch {
    pub branch: String,
}

/// `POST /api/demos/:did/record`: film these Steps (0-based); absent: every Step without a fresh Take.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct Record {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub steps: Option<Vec<u32>>,
}

/// `POST /api/demos/:did/repair`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    pub accept: bool,
}

/// `PUT /api/demos/:did/auth-profile`: `name: null` selects the project's own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SetAuthProfile {
    pub name: Option<String>,
}

/// `PUT /api/demos/:did/start-point`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SetStartPoint {
    pub auth_profile: Option<String>,
}

/// `POST /api/demos/:did/narration`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DraftNarration {
    pub plan: Plan,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub steps: Option<Vec<u32>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct StepNarration {
    pub step: u32,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Narrations {
    pub narrations: Vec<StepNarration>,
}

/// `POST /api/live/:did/input`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LiveInputBody {
    pub events: Vec<LiveInput>,
}

/// `POST /api/live/:did/choose`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Choose {
    pub value: String,
}

/// `POST /api/live/:did/navigate`: path, URL, or "back" | "forward" | "reload".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Navigate {
    pub to: String,
}

/// `POST /api/live/:did/teach`
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Teach {
    pub on: bool,
}

/// `POST /api/live/:did/hover` and `/pick`
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// `POST /api/live/:did/copy`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CopyText {
    pub text: String,
}

/// `POST /api/live/:did/act`; `to` is the drop target of a drag.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Act {
    pub verb: PickVerb,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub to: Option<Point>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Acted {
    pub action: Action,
    pub url: String,
}

/// `POST /api/live/:did/replay`: `step` -1 = Setup; `action` may be the Step's length.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Replay {
    pub plan: Plan,
    pub step: i32,
    pub action: u32,
}

/// `POST /api/live/:did/auth-profile`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SaveLiveAuthProfile {
    pub name: String,
}

/// `POST /api/auth-profiles`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct StartLogin {
    pub name: String,
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LoginStarted {
    pub login_id: String,
}
