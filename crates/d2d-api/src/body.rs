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
    Blank {
        title: String,
    },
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
