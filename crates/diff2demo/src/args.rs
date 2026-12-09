//! Command line: hand-parsed (no clap: it costs ~300 KB for a dozen flags). Same flags, defaults and
//! overrides as the TypeScript CLI, plus `doctor` and `setup`.

use d2d_types::config::{BrowserConfig, BrowserSource, PlannerConfig, PlannerProviderId, ProjectConfig, VoiceConfig, VoiceProviderId};
use d2d_types::{Error, Result};

pub const HELP: &str = "diff2demo: turn a Change into a narrated Demo.

Usage
  diff2demo [render] [--range main...HEAD | --uncommitted | --brief TEXT | --plan file.plan.json] [--out demos/feature.mp4] [--retake 2,5] [options]
                                                                         films each Step without a fresh Take (kept in <out>.takes/), then writes the Demo
  diff2demo plan     [--range main...HEAD | --uncommitted | --brief TEXT] [--out demos/feature.mp4]   write <out>.plan.json only
                     --uncommitted: the work not yet committed; --brief: what to show, planned from the app as it is (no git needed)
  diff2demo teach    [--title TEXT] [--start-path /page] [--talk] [--out demos/feature.mp4] [--no-film]
                                                                         Teach in a browser window: you click through the Demo once, diff2demo writes the Steps and films them cleanly.
                                                                         --talk: say what you are showing as you click; your words become the Narration (a Talk-through)
  diff2demo import   <recording.json | test.spec.ts | test.cy.js> [--out demos/feature.mp4] [--title TEXT]
                                                                         write a Plan from a Chrome Recorder export, a Playwright test or a Cypress test
  diff2demo rewrite  --plan file.plan.json 'skip Step 3, and end on the report'
                                                                         a Rewrite: change the Plan by saying what to change; untouched Steps keep their Takes
  diff2demo init     [--yes] [--force]                                   write diff2demo.config.json
  diff2demo auth login <profile> [--url URL]                             save a signed-in Auth Profile
  diff2demo studio   [repo…] [--port 4545] [--no-open]                   open the Studio (registers the repos, or this one)
  diff2demo setup    [--yes] [--only voice|chromium|ffmpeg|adb]          download what is not in the binary (voice runtime and model, Chromium, ffmpeg, adb)
  diff2demo planner  [--planner P[:MODEL]] [--planner-url URL] [--yes] [--no-test]   guided setup: choose the planner, save its key, test it
  diff2demo voices   [list | get <voice…|all>]                           list Kokoro voices; download more (about 0.5 MB each)
  diff2demo doctor   [--json] [--fix] [--online] [options]               check every prerequisite of the configured Demo path
  diff2demo stats    [--json]                                            the north star and its parts, from the local run ledger (<userDir>/ledger.jsonl); nothing is sent anywhere
  diff2demo --version

Options (override diff2demo.config.json)
  --repo DIR            repository of the Change (default .)
  --hint TEXT           extra direction for the planner
  --url URL             base URL of the Target App
  --start CMD           command that starts the Target App
  --browser SOURCE      launch | attach | remote
  --endpoint URL        attach: CDP endpoint of your Chrome; remote: CDP endpoint of the browser service
  --headed              launch: show the browser
  --profile NAME        Auth Profile to record as (launch/remote)
  --device PHONE        show the web app as a phone: iphone-16, iphone-16-pro-max, iphone-se, pixel-8, galaxy-s24, ipad-mini
  --voice P[:VOICE]     kokoro | say | openai | elevenlabs, e.g. say:Samantha
  --planner P[:MODEL]   anthropic | openai | openrouter | claude-code, e.g. openrouter:meta/muse-spark-1.3-contributor
  --planner-url URL     OpenAI-compatible endpoint (e.g. http://localhost:11434/v1 for Ollama)
";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Flags {
    pub repo: Option<String>,
    pub range: Option<String>,
    pub uncommitted: bool,
    pub brief: Option<String>,
    pub plan: Option<String>,
    pub out: Option<String>,
    pub retake: Option<String>,
    pub hint: Option<String>,
    pub url: Option<String>,
    pub start: Option<String>,
    pub browser: Option<String>,
    pub endpoint: Option<String>,
    pub headed: bool,
    pub profile: Option<String>,
    pub voice: Option<String>,
    pub planner: Option<String>,
    pub planner_url: Option<String>,
    pub yes: bool,
    pub force: bool,
    pub port: Option<String>,
    pub no_open: bool,
    pub help: bool,
    pub version: bool,
    pub json: bool,
    pub fix: bool,
    pub online: bool,
    pub only: Option<String>,
    pub no_test: bool,
    pub device: Option<String>,
    pub title: Option<String>,
    pub start_path: Option<String>,
    pub talk: bool,
    pub no_film: bool,
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub flags: Flags,
    /// Command word then its arguments; empty means the default `render`.
    pub positionals: Vec<String>,
}

const VALUE_FLAGS: [&str; 20] = [
    "repo", "range", "brief", "plan", "out", "retake", "hint", "url", "start", "browser", "endpoint", "profile", "voice", "planner",
    "planner-url", "port", "only", "device", "title", "start-path",
];
const BOOL_FLAGS: [&str; 13] =
    ["uncommitted", "headed", "yes", "force", "no-open", "help", "version", "json", "fix", "online", "no-test", "talk", "no-film"];

pub fn parse(args: Vec<String>) -> Result<Parsed> {
    let mut f = Flags::default();
    let mut positionals = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let Some(body) = a.strip_prefix("--").map(str::to_string).or_else(|| short(&a)) else {
            positionals.push(a);
            continue;
        };
        let (name, inline) = match body.split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (body, None),
        };
        if BOOL_FLAGS.contains(&name.as_str()) {
            set_bool(&mut f, &name);
        } else if VALUE_FLAGS.contains(&name.as_str()) {
            let v = inline.or_else(|| it.next()).ok_or_else(|| Error(format!("--{name} needs a value")))?;
            set_value(&mut f, &name, v);
        } else {
            return Err(Error(format!("Unknown option --{name}")));
        }
    }
    Ok(Parsed { flags: f, positionals })
}

fn short(a: &str) -> Option<String> {
    match a {
        "-h" => Some("help".into()),
        "-y" => Some("yes".into()),
        "-v" => Some("version".into()),
        _ => None,
    }
}

fn set_bool(f: &mut Flags, n: &str) {
    match n {
        "uncommitted" => f.uncommitted = true,
        "headed" => f.headed = true,
        "yes" => f.yes = true,
        "force" => f.force = true,
        "no-open" => f.no_open = true,
        "help" => f.help = true,
        "version" => f.version = true,
        "json" => f.json = true,
        "fix" => f.fix = true,
        "online" => f.online = true,
        "no-test" => f.no_test = true,
        "talk" => f.talk = true,
        "no-film" => f.no_film = true,
        _ => {}
    }
}

fn set_value(f: &mut Flags, n: &str, v: String) {
    let v = Some(v);
    match n {
        "repo" => f.repo = v,
        "title" => f.title = v,
        "start-path" => f.start_path = v,
        "range" => f.range = v,
        "brief" => f.brief = v,
        "plan" => f.plan = v,
        "out" => f.out = v,
        "retake" => f.retake = v,
        "hint" => f.hint = v,
        "url" => f.url = v,
        "start" => f.start = v,
        "browser" => f.browser = v,
        "endpoint" => f.endpoint = v,
        "profile" => f.profile = v,
        "voice" => f.voice = v,
        "planner" => f.planner = v,
        "planner-url" => f.planner_url = v,
        "port" => f.port = v,
        "only" => f.only = v,
        "device" => f.device = v,
        _ => {}
    }
}

/// `1,3` → `[0, 2]` (Step numbers are 1-based on the command line).
pub fn parse_retake(s: &str) -> Result<Vec<usize>> {
    s.split(',')
        .map(|p| match p.trim().parse::<usize>() {
            Ok(n) if n >= 1 => Ok(n - 1),
            _ => Err(Error(format!("--retake takes Step numbers, e.g. 2,5 (not \"{p}\")"))),
        })
        .collect()
}

fn browser_source(s: &str) -> Result<BrowserSource> {
    match s {
        "launch" => Ok(BrowserSource::Launch),
        "attach" => Ok(BrowserSource::Attach),
        "remote" => Ok(BrowserSource::Remote),
        _ => Err(Error(format!("--browser must be launch, attach or remote (not \"{s}\")"))),
    }
}

fn voice_provider(s: &str) -> Result<VoiceProviderId> {
    match s {
        "kokoro" => Ok(VoiceProviderId::Kokoro),
        "say" => Ok(VoiceProviderId::Say),
        "openai" => Ok(VoiceProviderId::Openai),
        "elevenlabs" => Ok(VoiceProviderId::Elevenlabs),
        _ => Err(Error(format!("--voice must be kokoro, say, openai or elevenlabs (not \"{s}\")"))),
    }
}

fn planner_provider(s: &str) -> Result<PlannerProviderId> {
    match s {
        "anthropic" => Ok(PlannerProviderId::Anthropic),
        "openai" => Ok(PlannerProviderId::Openai),
        "openrouter" => Ok(PlannerProviderId::Openrouter),
        "claude-code" => Ok(PlannerProviderId::ClaudeCode),
        _ => Err(Error(format!("--planner must be anthropic, openai, openrouter or claude-code (not \"{s}\")"))),
    }
}

/// The planner `--planner P[:MODEL]` / `--planner-url URL` name, if either was given.
pub fn planner_from_flags(f: &Flags) -> Result<Option<PlannerConfig>> {
    if f.planner.is_none() && f.planner_url.is_none() {
        return Ok(None);
    }
    let spec = f.planner.clone().unwrap_or_else(|| if f.planner_url.is_some() { "openai".into() } else { "openrouter".into() });
    let (provider, model) = spec.split_once(':').map_or((spec.as_str(), None), |(p, m)| (p, Some(m)));
    Ok(Some(PlannerConfig {
        provider: planner_provider(provider)?,
        model: model.filter(|m| !m.is_empty()).map(str::to_string),
        base_url: f.planner_url.clone(),
    }))
}

/// The repo's config with the command-line overrides applied. `file` is the loaded config, if any.
pub fn settings(f: &Flags, file: Option<ProjectConfig>, repo: &std::path::Path) -> Result<ProjectConfig> {
    let url = f.url.clone().or_else(|| file.as_ref().map(|c| c.url.clone())).ok_or_else(|| {
        Error(format!("No {} in {} and no --url. Run: diff2demo init", d2d_types::config::CONFIG_FILE, repo.display()))
    })?;
    let mut c = file.unwrap_or_else(|| ProjectConfig::new(url.clone()));
    c.url = url;
    if let Some(s) = &f.start {
        c.start = Some(s.clone());
    }
    if f.browser.is_some() || f.endpoint.is_some() || f.headed {
        let mut b = c.browser.take().unwrap_or(BrowserConfig::default());
        if let Some(s) = &f.browser {
            b.source = browser_source(s)?;
        }
        if let Some(e) = &f.endpoint {
            b.endpoint = Some(e.clone());
        }
        if f.headed {
            b.headed = Some(true);
        }
        c.browser = Some(b);
    }
    if let Some(p) = &f.profile {
        c.auth_profile = Some(p.clone());
    }
    if let Some(d) = &f.device {
        if d2d_types::device::device_preset(d).is_none() {
            return Err(Error(format!("--device: unknown phone \"{d}\" (known: {})", d2d_types::device::device_names())));
        }
        c.device = Some(d.clone());
    }
    if let Some(v) = &f.voice {
        let (provider, voice) = v.split_once(':').map_or((v.as_str(), None), |(p, n)| (p, Some(n)));
        let provider = voice_provider(provider)?;
        let mut vc = match c.voice.take() {
            Some(old) if old.provider == provider => old,
            _ => VoiceConfig { provider, voice: None, model: None, speed: None },
        };
        if let Some(n) = voice.filter(|n| !n.is_empty()) {
            vc.voice = Some(n.to_string());
        }
        c.voice = Some(vc);
    }
    if let Some(p) = planner_from_flags(f)? {
        c.planner = Some(p);
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Parsed {
        parse(s.split_whitespace().map(String::from).collect()).unwrap()
    }

    #[test]
    fn flags_and_positionals() {
        let x = p("plan --range main...HEAD --out=demos/x.mp4 --headed -y");
        assert_eq!(x.positionals, ["plan"]);
        assert_eq!(x.flags.range.as_deref(), Some("main...HEAD"));
        assert_eq!(x.flags.out.as_deref(), Some("demos/x.mp4"));
        assert!(x.flags.headed && x.flags.yes);
        assert!(parse(vec!["--nope".into()]).is_err());
        assert!(parse(vec!["--url".into()]).is_err());
    }

    #[test]
    fn retake_is_one_based() {
        assert_eq!(parse_retake("2, 5").unwrap(), [1, 4]);
        assert!(parse_retake("0").is_err());
    }

    #[test]
    fn overrides_follow_the_ts_cli() {
        let x = p("--voice say:Samantha --planner openrouter:meta/muse --browser attach --endpoint auto");
        let file = ProjectConfig { voice: Some(VoiceConfig { provider: VoiceProviderId::Say, voice: None, model: None, speed: Some(1.2) }), ..ProjectConfig::new("http://a") };
        let c = settings(&x.flags, Some(file), std::path::Path::new(".")).unwrap();
        let v = c.voice.unwrap();
        assert_eq!((v.voice.as_deref(), v.speed), (Some("Samantha"), Some(1.2)));
        assert_eq!(c.planner.unwrap().model.as_deref(), Some("meta/muse"));
        assert_eq!(c.browser.unwrap().source, BrowserSource::Attach);
        assert!(settings(&Flags::default(), None, std::path::Path::new(".")).is_err());
    }
}
