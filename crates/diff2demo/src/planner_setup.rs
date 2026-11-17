//! `diff2demo planner`: guided setup of the model that writes Plans and Narration. It shows what would be used
//! now, offers the providers, takes a key (hidden, saved once in `<user dir>/.env` with mode 0600, never in a
//! repository), optionally records the choice in the project config, and finishes with a real one-line request so
//! a wrong key or an unreachable server shows up here and not in the middle of a render.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use d2d_ai::planner::{PlannerRequest, create_planner, default_model, default_planner_config};
use d2d_types::config::{PlannerConfig, PlannerProviderId as P, config_path, load_config, write_config};
use d2d_types::user::{Keys, key_source, load_keys, save_env_var, user_env_path, user_key_source};
use d2d_types::util::{Cancel, display_path, null_log, which};
use d2d_types::{Error, Result};

use crate::args::{Flags, planner_from_flags};

const LOCAL_URL: &str = "http://localhost:11434/v1";

struct Choice {
    provider: P,
    name: &'static str,
    blurb: &'static str,
}

const CHOICES: [Choice; 5] = [
    Choice { provider: P::Openrouter, name: "OpenRouter", blurb: "one key, many models" },
    Choice { provider: P::Anthropic, name: "Anthropic", blurb: "Claude models through the API" },
    Choice { provider: P::Openai, name: "OpenAI", blurb: "GPT models through the API" },
    Choice { provider: P::ClaudeCode, name: "Claude Code", blurb: "your logged-in `claude` CLI, no key" },
    Choice { provider: P::Openai, name: "Local", blurb: "an OpenAI-compatible server such as Ollama, no key" },
];

fn key_var(p: P) -> Option<&'static str> {
    match p {
        P::Openrouter => Some("OPENROUTER_API_KEY"),
        P::Anthropic => Some("ANTHROPIC_API_KEY"),
        P::Openai => Some("OPENAI_API_KEY"),
        P::ClaudeCode => None,
    }
}

fn key_page(p: P) -> &'static str {
    match p {
        P::Openrouter => "https://openrouter.ai/keys",
        P::Anthropic => "https://console.anthropic.com/settings/keys",
        P::Openai => "https://platform.openai.com/api-keys",
        P::ClaudeCode => "",
    }
}

fn provider_name(p: P) -> &'static str {
    match p {
        P::Openrouter => "openrouter",
        P::Anthropic => "anthropic",
        P::Openai => "openai",
        P::ClaudeCode => "claude-code",
    }
}

/// Keys the providers issue start with these; a different start is worth a warning, never a refusal.
fn looks_like_key(p: P, key: &str) -> bool {
    let prefix = match p {
        P::Openrouter => "sk-or-",
        P::Anthropic => "sk-ant-",
        P::Openai => "sk-",
        P::ClaudeCode => return true,
    };
    key.starts_with(prefix) && !key.contains(char::is_whitespace)
}

/// `"3"` → index 2; empty input → the default; anything else → `None`.
fn parse_choice(input: &str, default: usize, max: usize) -> Option<usize> {
    let t = input.trim();
    if t.is_empty() {
        return Some(default);
    }
    t.parse::<usize>().ok().filter(|n| (1..=max).contains(n)).map(|n| n - 1)
}

fn read_line() -> String {
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim().to_string()
}

fn ask(question: &str, default: &str) -> String {
    if default.is_empty() {
        eprint!("{question}: ");
    } else {
        eprint!("{question} [{default}]: ");
    }
    let _ = std::io::stderr().flush();
    let t = read_line();
    if t.is_empty() { default.to_string() } else { t }
}

fn confirm(question: &str, default_yes: bool) -> bool {
    eprint!("{question} [{}] ", if default_yes { "Y/n" } else { "y/N" });
    let _ = std::io::stderr().flush();
    match read_line().to_lowercase().as_str() {
        "" => default_yes,
        "y" | "yes" => true,
        _ => false,
    }
}

fn stty(echo: bool) {
    let _ = Command::new("stty").arg(if echo { "echo" } else { "-echo" }).stdin(Stdio::inherit()).status();
}

/// A key typed without echo (on a terminal; piped input is read as is).
fn read_secret(prompt: &str) -> String {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let tty = std::io::stdin().is_terminal();
    if tty {
        stty(false);
    }
    let key = read_line();
    if tty {
        stty(true);
        eprintln!();
    }
    key
}

fn has_key(p: P, keys: &Keys) -> bool {
    match p {
        P::Openrouter => keys.openrouter.is_some(),
        P::Anthropic => keys.anthropic.is_some(),
        P::Openai => keys.openai.is_some(),
        P::ClaudeCode => which("claude").is_some(),
    }
}

fn describe_now(keys: &Keys) {
    match default_planner_config(keys) {
        Ok(c) => {
            let model = c.model.clone().or_else(|| default_model(c.provider).map(str::to_string));
            println!("Right now diff2demo would plan with {}{}.\n", provider_name(c.provider), model.map(|m| format!(" ({m})")).unwrap_or_default());
        }
        Err(_) => println!("No planner is set up yet: no API key in the environment or a .env file, and no `claude` CLI.\n"),
    }
}

fn choose(keys: &Keys, yes: bool) -> Result<PlannerConfig> {
    // The default is what `diff2demo` would pick on its own: OpenRouter, Anthropic, OpenAI, then Claude Code.
    let default = [0, 1, 2, 3].into_iter().find(|&i| has_key(CHOICES[i].provider, keys)).unwrap_or(0);
    if yes {
        return Ok(PlannerConfig { provider: CHOICES[default].provider, model: None, base_url: None });
    }
    println!("Which planner should write Plans and Narration?");
    for (i, c) in CHOICES.iter().enumerate() {
        let state = match (i, has_key(c.provider, keys)) {
            (4, _) => String::new(),
            (3, true) => "  [found on PATH]".to_string(),
            (3, false) => "  [not installed]".to_string(),
            (_, true) => "  [key found]".to_string(),
            (_, false) => "  [no key yet]".to_string(),
        };
        let model = if i < 3 { default_model(c.provider).map(|m| format!(", default {m}")).unwrap_or_default() } else { String::new() };
        println!("  {}) {:<12} {}{model}{state}", i + 1, c.name, c.blurb);
    }
    let pick = loop {
        let input = ask(&format!("Choose 1-{}", CHOICES.len()), &(default + 1).to_string());
        match parse_choice(&input, default, CHOICES.len()) {
            Some(i) => break i,
            None => eprintln!("  Type a number from 1 to {}.", CHOICES.len()),
        }
    };
    if pick == 4 {
        let url = ask("Server URL", LOCAL_URL);
        let model = loop {
            let m = ask("Model name on that server (for Ollama: `ollama list`)", "");
            if !m.is_empty() {
                break m;
            }
            eprintln!("  A local server needs a model name.");
        };
        return Ok(PlannerConfig { provider: P::Openai, model: Some(model), base_url: Some(url) });
    }
    Ok(PlannerConfig { provider: CHOICES[pick].provider, model: None, base_url: None })
}

/// Makes sure the provider's key exists. A key the author types is returned, not saved: it is saved once the
/// test accepts it (or the author keeps it anyway), so a mistyped key never replaces a working one.
fn ensure_key(p: P, yes: bool) -> Result<Option<(&'static str, String)>> {
    let Some(var) = key_var(p) else { return Ok(None) };
    let source = key_source(var).or_else(|| user_key_source(var));
    if let Some(src) = &source {
        println!("A key is already set ({var}, from {src}).");
        if yes || confirm("Use it?", true) {
            return Ok(None);
        }
    } else if yes {
        return Err(Error(format!("No {} key: set {var} in the environment or a .env file, or run `diff2demo planner` without --yes", provider_name(p))));
    }
    println!("Create a key at {}", key_page(p));
    let key = loop {
        let k = read_secret("Paste the key (it is not shown): ");
        if k.is_empty() {
            return Err(Error::new("No key entered; nothing was changed"));
        }
        if k.contains(char::is_whitespace) {
            eprintln!("  A key has no spaces; paste it again.");
            continue;
        }
        break k;
    };
    if !looks_like_key(p, &key) {
        println!("! That does not look like a {} key (they start differently); saving it anyway.", provider_name(p));
    }
    Ok(Some((var, key)))
}

/// Saves a typed key in the user directory's `.env`.
fn save_key(var: &str, key: &str) -> Result<()> {
    let file = save_env_var(var, key)?;
    println!("✓ Saved {var} in {} (private to you; not in any repository).", display_path(&file));
    if std::env::var(var).is_ok_and(|v| !v.is_empty()) {
        println!("! {var} is also set in your environment and takes precedence over the saved key.");
    }
    Ok(())
}

fn ask_model(cfg: &mut PlannerConfig) {
    let Some(default) = default_model(cfg.provider) else { return };
    if cfg.base_url.is_some() || cfg.model.is_some() {
        return;
    }
    let m = ask("Model (Enter keeps the default)", default);
    if m != default {
        cfg.model = Some(m);
    }
}

fn check_claude() -> Result<()> {
    match which("claude") {
        Some(p) => {
            println!("Found `claude` at {}. If it asks you to sign in, run `claude` once and use /login.", display_path(&p));
            Ok(())
        }
        None => Err(Error::new("The `claude` CLI is not installed. Install Claude Code, run `claude` once and /login, then run this again. Or choose another planner.")),
    }
}

fn label(cfg: &PlannerConfig) -> String {
    let model = cfg.model.clone().or_else(|| default_model(cfg.provider).map(str::to_string));
    format!("{}{}{}", provider_name(cfg.provider), model.map(|m| format!(" ({m})")).unwrap_or_default(), cfg.base_url.as_deref().map(|u| format!(" at {u}")).unwrap_or_default())
}

/// One tiny real request: proves the key, the model name and the network at once.
fn test(cfg: &PlannerConfig, repo: &Path, pending: Option<&(&'static str, String)>) -> Result<()> {
    let mut keys = load_keys();
    if let Some((var, key)) = pending {
        match *var {
            "OPENROUTER_API_KEY" => keys.openrouter = Some(key.clone()),
            "ANTHROPIC_API_KEY" => keys.anthropic = Some(key.clone()),
            _ => keys.openai = Some(key.clone()),
        }
    }
    let planner = create_planner(cfg, &keys)?;
    println!("Testing {} with a one-line request …", label(cfg));
    let start = Instant::now();
    let log = null_log();
    let cancel = Cancel::new();
    let answer = planner.run(&PlannerRequest {
        system: "Reply with exactly the word OK and nothing else.",
        prompt: "ping",
        cwd: repo,
        log: &log,
        cancel: &cancel,
    })?;
    let shown: String = answer.trim().chars().take(60).collect();
    println!("✓ It answered in {:.1} s: {shown}", start.elapsed().as_secs_f64());
    Ok(())
}

pub fn run(repo: &Path, f: &Flags) -> Result<()> {
    let keys = load_keys();
    describe_now(&keys);
    let mut cfg = match planner_from_flags(f)? {
        Some(c) => c,
        None => choose(&keys, f.yes)?,
    };
    let mut pending = None;
    if cfg.provider == P::ClaudeCode {
        check_claude()?;
    } else if cfg.base_url.is_none() {
        pending = ensure_key(cfg.provider, f.yes)?;
    } else if cfg.model.is_none() {
        return Err(Error::new("A local server needs a model name: --planner openai:<model> --planner-url <url>"));
    }
    if !f.yes {
        ask_model(&mut cfg);
    }
    if !f.no_test {
        if let Err(e) = test(&cfg, repo, pending.as_ref()) {
            let msg = e.0.lines().next().unwrap_or("").to_string();
            println!("✗ The planner did not answer: {msg}");
            if f.yes || !confirm("Keep these settings anyway?", false) {
                return Err(Error::new(if pending.is_some() {
                    "Planner setup stopped; the new key was not saved. Fix the problem above and run `diff2demo planner` again"
                } else {
                    "Planner setup stopped: fix the problem above and run `diff2demo planner` again"
                }));
            }
        }
    }
    if let Some((var, key)) = &pending {
        save_key(var, key)?;
    }
    if config_path(repo).exists() {
        if f.yes || confirm(&format!("Record this planner in {} (committed; it holds no key)?", d2d_types::config::CONFIG_FILE), false) {
            if let Some(mut c) = load_config(repo)? {
                c.planner = Some(cfg.clone());
                write_config(repo, &c)?;
                println!("✓ Planner recorded in {}.", d2d_types::config::CONFIG_FILE);
            }
        }
    }
    println!("\n✓ Planner: {}. Keys live in {}. Check everything with: diff2demo doctor", label(&cfg), display_path(&user_env_path()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_parse_with_a_default() {
        assert_eq!(parse_choice("", 1, 5), Some(1));
        assert_eq!(parse_choice(" 3 ", 0, 5), Some(2));
        assert_eq!(parse_choice("0", 0, 5), None);
        assert_eq!(parse_choice("6", 0, 5), None);
        assert_eq!(parse_choice("x", 0, 5), None);
    }

    #[test]
    fn key_shapes_are_checked_loosely() {
        assert!(looks_like_key(P::Openrouter, "sk-or-v1-abc"));
        assert!(!looks_like_key(P::Openrouter, "sk-abc"));
        assert!(looks_like_key(P::Anthropic, "sk-ant-api03-x"));
        assert!(!looks_like_key(P::Anthropic, "sk-ant x"));
        assert!(looks_like_key(P::Openai, "sk-proj-1"));
    }
}
