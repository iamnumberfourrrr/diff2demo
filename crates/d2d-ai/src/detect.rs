//! `init`: guess how a repository's Target App starts, where it listens, and which paths are UI.
//!
//! Port of `packages/core/src/detect.ts`. Only file-existence checks and plain text matches: nothing is executed.

use std::path::Path;

use d2d_types::config::ProjectConfig;
use d2d_types::Result;
use serde_json::{Map, Value};

/// A guessed project config and the evidence for it, for the author to confirm.
#[derive(Debug, Clone, PartialEq)]
pub struct Detected {
    pub config: ProjectConfig,
    /// What the guess was based on, for the author to confirm.
    pub basis: String,
}

/// `(dependency, default port, display name)`. The first entry whose dependency is declared wins.
const JS_PORTS: [(&str, u32, &str); 10] = [
    ("next", 3000, "Next.js"),
    ("nuxt", 3000, "Nuxt"),
    ("@remix-run/dev", 3000, "Remix"),
    ("react-scripts", 3000, "Create React App"),
    ("@angular/core", 4200, "Angular"),
    ("astro", 4321, "Astro"),
    ("gatsby", 8000, "Gatsby"),
    ("@sveltejs/kit", 5173, "SvelteKit"),
    ("vite", 5173, "Vite"),
    ("webpack-dev-server", 8080, "webpack"),
];

const JS_UI_DIRS: [&str; 9] = ["src", "app", "pages", "components", "public", "static", "styles", "views", "layouts"];

/// Guesses the config of the project at `repo`. Errors only when a file it must read is unreadable or malformed
/// (a `package.json` that is not JSON), as the TS threw.
pub fn detect_project(repo: &Path) -> Result<Detected> {
    let has = |p: &str| repo.join(p).exists();
    let read = |p: &str| -> Result<String> { Ok(String::from_utf8_lossy(&std::fs::read(repo.join(p))?).into_owned()) };
    let dirs = |names: &[&str]| -> Vec<String> {
        names.iter().filter(|d| has(d)).map(|d| format!("{d}/**")).collect()
    };

    if has("package.json") {
        let root: Value = serde_json::from_str(&read("package.json")?)?;
        let pkg: Map<String, Value> = root.as_object().cloned().unwrap_or_default();
        let scripts = pkg.get("scripts").and_then(Value::as_object);
        let script_cmd = |name: &str| scripts.and_then(|s| s.get(name)).and_then(Value::as_str).filter(|c| !c.is_empty());
        let script = ["dev", "start", "serve", "preview"]
            .into_iter()
            .find_map(|name| script_cmd(name).map(|cmd| (name, cmd)));
        let declares = |dep: &str| {
            ["dependencies", "devDependencies"]
                .iter()
                .any(|k| pkg.get(*k).and_then(Value::as_object).is_some_and(|m| m.contains_key(dep)))
        };
        let pm = if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("yarn.lock") {
            "yarn"
        } else if has("bun.lockb") || has("bun.lock") {
            "bun"
        } else {
            "npm"
        };
        let fw = JS_PORTS.iter().find(|(dep, _, _)| declares(dep));
        // A port the dev script names beats the framework's default: the author's own command is the truth.
        let explicit = script.and_then(|(_, cmd)| port_flag(cmd));
        let port = explicit.or(fw.map(|f| f.1)).unwrap_or(3000);

        let mut config = ProjectConfig::new(format!("http://localhost:{port}"));
        config.start = script.map(|(name, _)| format!("{pm} run {name}"));
        let root_files: Vec<String> = names_in(repo)?
            .into_iter()
            .filter(|f| f.ends_with(".html") || f.ends_with(".css"))
            .collect();
        let mut ui: Vec<String> = dirs(&JS_UI_DIRS);
        ui.extend(root_files);
        config.ui_paths = Some(ui);

        let mut basis = String::from("package.json");
        match script {
            Some((name, _)) => basis.push_str(&format!(" script \"{name}\"")),
            None => basis.push_str(" (no dev script)"),
        }
        if let Some((_, _, name)) = fw {
            basis.push_str(&format!(", {name}"));
        }
        if explicit.is_some() {
            basis.push_str(", port from script");
        }
        return Ok(Detected { config, basis });
    }

    if has("Gemfile") && has_word(&read("Gemfile")?, "rails", true) {
        let mut config = ProjectConfig::new("http://localhost:3000");
        config.start = Some("bin/rails server".to_owned());
        config.ui_paths = Some(dirs(&["app/views", "app/javascript", "app/assets", "app/components", "app/helpers"]));
        return Ok(Detected { config, basis: "Gemfile (Rails)".to_owned() });
    }

    if has("manage.py") {
        let mut config = ProjectConfig::new("http://localhost:8000");
        config.start = Some("python manage.py runserver".to_owned());
        config.ui_paths = Some(vec!["**/templates/**".to_owned(), "**/static/**".to_owned()]);
        return Ok(Detected { config, basis: "manage.py (Django)".to_owned() });
    }

    if has("mix.exs") && has_word(&read("mix.exs")?, ":phoenix", false) {
        // Phoenix keeps its web layer in `lib/<app>_web`, one folder per app.
        let mut ui: Vec<String> = Vec::new();
        if has("lib") {
            ui.extend(
                names_in(&repo.join("lib"))?
                    .into_iter()
                    .filter(|d| d.ends_with("_web"))
                    .map(|d| format!("lib/{d}/**")),
            );
        }
        ui.extend(dirs(&["assets"]));
        let mut config = ProjectConfig::new("http://localhost:4000");
        config.start = Some("mix phx.server".to_owned());
        config.ui_paths = Some(ui);
        return Ok(Detected { config, basis: "mix.exs (Phoenix)".to_owned() });
    }

    if has("index.html") {
        let files: Vec<String> = names_in(repo)?
            .into_iter()
            .filter(|f| f.ends_with(".html") || f.ends_with(".css") || f.ends_with(".js"))
            .collect();
        let mut ui = files;
        ui.extend(dirs(&["css", "js", "assets"]));
        let mut config = ProjectConfig::new("http://localhost:8000");
        config.start = Some("python3 -m http.server 8000".to_owned());
        config.ui_paths = Some(ui);
        return Ok(Detected { config, basis: "static index.html".to_owned() });
    }

    let mut config = ProjectConfig::new("http://localhost:3000");
    config.ui_paths = Some(Vec::new());
    Ok(Detected { config, basis: "nothing recognised".to_owned() })
}

/// Entry names of a directory, sorted. Node's `readdirSync` returns them sorted (libuv scans with alphasort), and
/// the detected uiPaths list must not depend on the filesystem's own order.
fn names_in(dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// `/\bword\b/` with ASCII word characters, as JS's non-unicode `\b`. With `lead` false only the trailing boundary
/// is checked, which is what `/:phoenix\b/` needs (its first character is not a word character).
fn has_word(text: &str, needle: &str, lead: bool) -> bool {
    let b = text.as_bytes();
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    text.match_indices(needle).any(|(i, _)| {
        let end = i + needle.len();
        let before_ok = !lead || i == 0 || !is_word(b[i - 1]);
        let after_ok = end == b.len() || !is_word(b[end]);
        before_ok && after_ok
    })
}

/// `/(?:--port|-p)[ =](\d{2,5})/` by hand. JS takes at most five digits and does not require the number to end
/// there, so `--port 123456` reads as 12345; the same falls out of `take(5)` here.
fn port_flag(cmd: &str) -> Option<u32> {
    let b = cmd.as_bytes();
    for i in 0..b.len() {
        let rest = &b[i..];
        let after = if rest.starts_with(b"--port") {
            &rest[6..]
        } else if rest.starts_with(b"-p") {
            &rest[2..]
        } else {
            continue;
        };
        let Some((&sep, digits)) = after.split_first() else {
            continue;
        };
        if sep != b' ' && sep != b'=' {
            continue;
        }
        let n = digits.iter().take(5).take_while(|c| c.is_ascii_digit()).count();
        if n >= 2 {
            return Some(digits[..n].iter().fold(0, |acc, d| acc * 10 + u32::from(d - b'0')));
        }
    }
    None
}
