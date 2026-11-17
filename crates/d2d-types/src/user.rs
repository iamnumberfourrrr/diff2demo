//! Per-user state that never goes into a repository: provider keys (from the nearest `.env` upward of the working
//! directory, else the environment) and Auth Profiles.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// `$DIFF2DEMO_HOME`, else `$XDG_CONFIG_HOME/diff2demo`, else `~/.config/diff2demo`. Created if missing.
pub fn user_dir() -> PathBuf {
    let dir = match std::env::var_os("DIFF2DEMO_HOME").filter(|v| !v.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => {
            let base = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
            base.join("diff2demo")
        }
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub anthropic: Option<String>,
    pub openai: Option<String>,
    pub openrouter: Option<String>,
    pub elevenlabs: Option<String>,
}

/// Provider keys: real environment first, then the nearest `.env` found walking up from the working directory,
/// e.g. `OPENROUTER_API_KEY=sk-or-…`. `<userDir>/keys.json` is grandfathered when nothing above answers.
pub fn load_keys() -> Keys {
    let cwd = std::env::current_dir().unwrap_or_default();
    keys_from(&|k| std::env::var(k).ok().filter(|v| !v.is_empty()), &load_dot_env(&cwd), &load_legacy_keys())
}

fn keys_from(env: &dyn Fn(&str) -> Option<String>, dot: &BTreeMap<String, String>, saved: &Keys) -> Keys {
    let pick = |name: &str, legacy: &Option<String>| env(name).or_else(|| dot.get(name).cloned()).or_else(|| legacy.clone());
    Keys {
        anthropic: pick("ANTHROPIC_API_KEY", &saved.anthropic),
        openai: pick("OPENAI_API_KEY", &saved.openai),
        openrouter: pick("OPENROUTER_API_KEY", &saved.openrouter),
        elevenlabs: pick("ELEVENLABS_API_KEY", &saved.elevenlabs),
    }
}

/// Nearest `.env` from `dir` upward (its own directory first).
pub fn load_dot_env(dir: &Path) -> BTreeMap<String, String> {
    let mut at = Some(dir);
    while let Some(d) = at {
        let file = d.join(".env");
        if file.is_file() {
            return std::fs::read_to_string(&file).map(|t| parse_dot_env(&t)).unwrap_or_default();
        }
        at = d.parent();
    }
    BTreeMap::new()
}

/// `KEY=value` lines, `#` comments, optional quotes, trailing ` # comment`.
pub fn parse_dot_env(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let body = line.trim();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let Some((key, value)) = body.split_once('=') else { continue };
        let key = key.trim();
        let valid = key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            continue;
        }
        let mut value = value.trim().to_string();
        let quoted = |q: char| value.len() >= 2 && value.starts_with(q) && value.ends_with(q);
        if quoted('"') || quoted('\'') {
            value = value[1..value.len() - 1].to_string();
        } else if let Some(i) = value.find(" #") {
            value.truncate(i);
            value = value.trim_end().to_string();
        }
        out.insert(key.to_string(), value);
    }
    out
}

fn load_legacy_keys() -> Keys {
    let file = user_dir().join("keys.json");
    let Ok(text) = std::fs::read_to_string(file) else { return Keys::default() };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let get = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    Keys { anthropic: get("anthropic"), openai: get("openai"), openrouter: get("openrouter"), elevenlabs: get("elevenlabs") }
}

/// `<userDir>/auth/<name>.json`; the `auth` directory is created. Names are letters, digits, `.`, `_`, `-`.
pub fn auth_profile_path(name: &str) -> Result<PathBuf> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        return Err(Error(format!("Invalid Auth Profile name \"{name}\" (letters, digits, . _ - only)")));
    }
    let dir = user_dir().join("auth");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{name}.json")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_env_parses_quotes_and_comments() {
        let m = parse_dot_env("# c\nOPENAI_API_KEY=\"sk-1\"\nX=a # note\nbad key=1\nY='z'\n");
        assert_eq!(m["OPENAI_API_KEY"], "sk-1");
        assert_eq!(m["X"], "a");
        assert_eq!(m["Y"], "z");
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn environment_beats_dot_env_beats_legacy() {
        let dot = parse_dot_env("OPENAI_API_KEY=dot\nANTHROPIC_API_KEY=dot");
        let saved = Keys { anthropic: Some("old".into()), openrouter: Some("old".into()), ..Keys::default() };
        let k = keys_from(&|n| (n == "OPENAI_API_KEY").then(|| "env".to_string()), &dot, &saved);
        assert_eq!((k.openai.as_deref(), k.anthropic.as_deref(), k.openrouter.as_deref()), (Some("env"), Some("dot"), Some("old")));
    }

    #[test]
    fn profile_names_cannot_escape() {
        assert!(auth_profile_path("../x").is_err());
    }
}
