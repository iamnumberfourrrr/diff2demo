//! Read-only worktree tools shared by every tool-loop provider. Paths are confined to the repo root.
//! Failures come back as error results (never `Err` to the caller), so a bad call cannot abort the loop.

use std::cmp::Ordering;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use d2d_types::{Error, Result};
use serde_json::{Map, Value, json};

use crate::js::{clip, js_string, take_utf16, utf16_len};
use crate::regex::Regex;

/// One tool the model may call. `parameters` is the JSON schema for the arguments object.
pub(crate) struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

pub(crate) struct ToolOutput {
    pub content: String,
    pub is_error: bool,
}

const MAX_LIST: usize = 500;
const MAX_SEARCH: usize = 200;
const DEFAULT_READ_LIMIT: usize = 400;
const MAX_OUTPUT_CHARS: usize = 20_000;
const MAX_LINE_CHARS: usize = 1000;
const MAX_FILE_BYTES: u64 = 5_000_000;
/// Caps what `git` may print into memory for one call.
const MAX_GIT_STDOUT: usize = 64 * 1024 * 1024;
/// Directories never walked when git is not available: they are huge and never what the model needs.
const SKIP_DIRS: [&str; 2] = [".git", "node_modules"];

pub(crate) fn tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "list_files".into(),
            description: "List files in the repository (tracked and untracked, ignored files excluded), optionally under a directory and/or matching a glob like \"src/**/*.tsx\" or \"*.css\".".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Directory relative to the repo root (default: root)." },
                    "glob": { "type": "string", "description": "Glob filter. Without \"/\" it matches the file name only." },
                },
            }),
        },
        ToolSpec {
            name: "read_file".into(),
            description: "Read a text file. Output has 1-based line numbers and the total line count.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "File path relative to the repo root." },
                    "offset": { "type": "number", "description": "1-based first line to return (default 1)." },
                    "limit": { "type": "number", "description": format!("Max lines to return (default {DEFAULT_READ_LIMIT}).") },
                },
                "required": ["path"],
            }),
        },
        ToolSpec {
            name: "search".into(),
            description: "Search file contents with a regular expression. Returns matching lines as \"file:line: text\".".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "JavaScript regular expression." },
                    "path": { "type": "string", "description": "Directory or file relative to the repo root (default: root)." },
                    "glob": { "type": "string", "description": "Glob filter on files to search." },
                },
                "required": ["pattern"],
            }),
        },
    ]
}

/// Run one tool. Never fails: any error becomes `error: <msg>` with `is_error` set.
pub(crate) fn run_tool(cwd: &Path, name: &str, args: &Map<String, Value>) -> ToolOutput {
    match dispatch(cwd, name, args) {
        Ok(out) => ToolOutput { content: cap_output(out), is_error: false },
        Err(e) => ToolOutput { content: format!("error: {}", e.0), is_error: true },
    }
}

fn dispatch(cwd: &Path, name: &str, args: &Map<String, Value>) -> Result<String> {
    // Resolve the root first so every later path check compares against the real location.
    let root = fs::canonicalize(cwd).map_err(|e| Error(format!("{}: {e}", cwd.display())))?;
    match name {
        "list_files" => list_files(&root, args),
        "read_file" => read_file(&root, args),
        "search" => search(&root, args),
        other => Err(Error(format!("unknown tool \"{other}\" (available: list_files, read_file, search)"))),
    }
}

/// Truncate a successful result so one tool call cannot flood the model's context.
fn cap_output(out: String) -> String {
    if utf16_len(&out) <= MAX_OUTPUT_CHARS {
        out
    } else {
        format!("{}\n… [output truncated at {MAX_OUTPUT_CHARS} chars]", take_utf16(&out, MAX_OUTPUT_CHARS))
    }
}

/// One-line description of a call for logs, e.g. `read_file src/App.tsx`. Mirrors the TS quirks: a JSON
/// `null` is shown as the text `null`, and the search scope is shown when `path` is present even if null.
pub(crate) fn describe_call(name: &str, args: &Map<String, Value>) -> String {
    let target = if name == "search" {
        args.get("pattern")
    } else {
        match args.get("path") {
            Some(p) if !p.is_null() => Some(p),
            _ => args.get("glob"),
        }
    };
    let scope = match (name == "search", args.get("path")) {
        (true, Some(p)) => format!(" in {}", js_string(p)),
        _ => String::new(),
    };
    let head = match target {
        Some(t) => format!("{name} {}", js_string(t)),
        None => name.to_string(),
    };
    take_utf16(&format!("{head}{scope}"), 120).to_string()
}

/// A string argument. Absent, null and `""` all mean "not given", as in the TS.
fn opt_string<'a>(v: Option<&'a Value>, field: &str) -> Result<Option<&'a str>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(Error(format!("\"{field}\" must be a string"))),
    }
}

/// A positive integer argument. Numeric strings are accepted, but `""` is an error, not "absent"
/// (the TS `optInt` behaves the same way). Values are floored and raised to 1.
fn opt_int(v: Option<&Value>, field: &str) -> Result<Option<usize>> {
    let n = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().parse::<f64>().ok(),
        Some(Value::Number(n)) => n.as_f64(),
        Some(_) => None,
    };
    match n {
        Some(n) if n.is_finite() => Ok(Some(n.floor().max(1.0) as usize)),
        _ => Err(Error(format!("\"{field}\" must be a number"))),
    }
}

/// Resolve a model-supplied path inside `root`, following symlinks. Returns the real absolute path.
///
/// Lexical checks run first so a path like `../x` is refused even when it does not exist; the real-path
/// check then stops a symlink inside the repo from pointing outside it.
fn confine(root: &Path, p: Option<&str>) -> Result<PathBuf> {
    let Some(p) = p else { return Ok(root.to_path_buf()) };
    if p == "." || p == "./" {
        return Ok(root.to_path_buf());
    }
    if Path::new(p).is_absolute() || has_drive_prefix(p) {
        return Err(Error(format!("absolute paths are not allowed: {p}")));
    }
    let joined = lexical_normalize(&root.join(p));
    if joined.strip_prefix(root).is_err() {
        return Err(Error(format!("path escapes the repository: {p}")));
    }
    let real = fs::canonicalize(&joined).map_err(|_| Error(format!("no such file or directory: {p}")))?;
    if real.strip_prefix(root).is_err() {
        return Err(Error(format!("path escapes the repository: {p}")));
    }
    Ok(real)
}

/// `C:\` or `C:/` style prefixes. Checked even on Unix so a planner's Windows-style path is refused the same way.
fn has_drive_prefix(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// Remove `.` and fold `..` without touching the filesystem (the path path.resolve computes in the TS).
fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Root-relative posix path, or `.` for the root itself (git pathspecs use this form).
fn rel_posix(root: &Path, p: &Path) -> String {
    let rel = p.strip_prefix(root).unwrap_or(Path::new(""));
    let s = rel.to_string_lossy();
    if s.is_empty() { ".".into() } else { s.into_owned() }
}

/// A glob filter. Without `/` the glob matches the file name only, so `*.css` finds nested CSS files.
struct GlobFilter {
    re: Regex,
    full_path: bool,
}

impl GlobFilter {
    fn matches(&self, file: &str) -> bool {
        if self.full_path {
            self.re.is_match(file)
        } else {
            self.re.is_match(file.rsplit('/').next().unwrap_or(file))
        }
    }
}

fn make_glob_filter(glob: Option<&str>) -> Result<Option<GlobFilter>> {
    let Some(glob) = glob else { return Ok(None) };
    // The TS strips one leading "./" before translating, but keeps it when deciding full-path matching.
    let pattern = glob.strip_prefix("./").unwrap_or(glob);
    let re = Regex::new(&glob_to_regex(pattern)).map_err(|m| Error(format!("invalid glob: {m}")))?;
    Ok(Some(GlobFilter { re, full_path: glob.contains('/') }))
}

/// Translate a glob to an anchored regex string, as `globToRegExp` in the TS does.
/// `**/` matches zero or more directories, `**` any text, `*` one name segment, `?` one non-slash char,
/// `{a,b}` alternation. Inside braces, `?` is passed through (so it is a regex quantifier), as in the TS.
fn glob_to_regex(glob: &str) -> String {
    let chars: Vec<char> = glob.chars().collect();
    let mut re = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => {
                if chars.get(i + 1) == Some(&'*') {
                    i += 1;
                    if chars.get(i + 1) == Some(&'/') {
                        i += 1;
                        re.push_str("(?:.*/)?");
                    } else {
                        re.push_str(".*");
                    }
                } else {
                    re.push_str("[^/]*");
                }
            }
            '?' => re.push_str("[^/]"),
            '{' => match chars[i + 1..].iter().position(|&c| c == '}') {
                None => re.push_str("\\{"),
                Some(off) => {
                    let end = i + 1 + off;
                    let inner: String = chars[i + 1..end].iter().collect();
                    let alts: Vec<String> = inner.split(',').map(escape_alternative).collect();
                    re.push_str(&format!("(?:{})", alts.join("|")));
                    i = end;
                }
            },
            c => {
                if ".+^$()|[]\\}".contains(c) {
                    re.push('\\');
                }
                re.push(c);
            }
        }
        i += 1;
    }
    format!("^{re}$")
}

/// One `{...}` alternative: regex metacharacters are escaped, `*` becomes a within-segment wildcard.
fn escape_alternative(alt: &str) -> String {
    let mut out = String::new();
    for c in alt.chars() {
        if ".+^$()|[]\\".contains(c) {
            out.push('\\');
            out.push(c);
        } else if c == '*' {
            out.push_str("[^/]*");
        } else {
            out.push(c);
        }
    }
    out
}

/// Output of one git run. A signal-killed git is an error, not a code, as in the TS.
struct GitRun {
    code: i32,
    stdout: String,
}

fn git(root: &Path, args: &[&str]) -> Result<GitRun> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| Error(format!("failed to run git: {e}")))?;
    if out.stdout.len() > MAX_GIT_STDOUT {
        return Err(Error("stdout maxBuffer length exceeded".into()));
    }
    let Some(code) = out.status.code() else {
        return Err(Error(format!("git {} was terminated by a signal", args.first().copied().unwrap_or(""))));
    };
    Ok(GitRun { code, stdout: String::from_utf8_lossy(&out.stdout).into_owned() })
}

/// True when `root` is the top of a git worktree, so git's paths equal root-relative ones.
/// Any failure (git missing, not a repo, nested in another repo) means "no", and the caller walks files itself.
fn is_git_root(root: &Path) -> bool {
    let Ok(run) = git(root, &["rev-parse", "--show-toplevel"]) else { return false };
    run.code == 0 && fs::canonicalize(run.stdout.trim()).is_ok_and(|top| top == root)
}

fn is_file(abs: &Path) -> bool {
    fs::symlink_metadata(abs).is_ok_and(|m| m.is_file())
}

/// A file list in the order the TS produces: git's (tracked + untracked, minus ignored), or a sorted walk.
fn project_files(root: &Path, dir: &Path) -> Result<Vec<String>> {
    if is_git_root(root) {
        let run = git(root, &["ls-files", "-co", "--exclude-standard", "-z", "--", &rel_posix(root, dir)])?;
        if run.code == 0 {
            return Ok(run
                .stdout
                .split('\0')
                .filter(|f| !f.is_empty() && is_file(&root.join(f)))
                .map(str::to_string)
                .collect());
        }
    }
    let mut out = Vec::new();
    walk(root, dir, &mut out);
    Ok(out)
}

/// Depth-first walk, skipping `SKIP_DIRS`. Symlinks are never followed (`file_type` does not follow them).
fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    let mut entries: Vec<(String, fs::FileType)> = read
        .filter_map(|e| e.ok())
        .filter_map(|e| Some((e.file_name().to_string_lossy().into_owned(), e.file_type().ok()?)))
        .collect();
    entries.sort_by(|a, b| collate(&a.0, &b.0));
    for (name, kind) in entries {
        let abs = dir.join(&name);
        if kind.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(root, &abs, out);
            }
        } else if kind.is_file() {
            out.push(rel_posix(root, &abs));
        }
    }
}

/// Approximates the ICU `localeCompare` the TS sorts with: case-insensitive first, and for ties lowercase
/// before uppercase. Full ICU collation (punctuation and digit ordering) is not reproduced.
fn collate(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| b.cmp(a))
}

fn list_files(root: &Path, args: &Map<String, Value>) -> Result<String> {
    let path = opt_string(args.get("path"), "path")?;
    let dir = confine(root, path)?;
    if !dir.is_dir() {
        return Err(Error(format!("not a directory: {}", path.unwrap_or_default())));
    }
    let filter = make_glob_filter(opt_string(args.get("glob"), "glob")?)?;
    let files: Vec<String> = project_files(root, &dir)?
        .into_iter()
        .filter(|f| filter.as_ref().is_none_or(|g| g.matches(f)))
        .collect();
    if files.is_empty() {
        return Ok("(no files)".into());
    }
    let shown = files[..files.len().min(MAX_LIST)].join("\n");
    Ok(if files.len() > MAX_LIST {
        format!("{shown}\n… truncated: showing {MAX_LIST} of {} files; narrow with path or glob", files.len())
    } else {
        shown
    })
}

fn read_file(root: &Path, args: &Map<String, Value>) -> Result<String> {
    let p = opt_string(args.get("path"), "path")?.ok_or_else(|| Error("\"path\" is required".into()))?;
    let file = confine(root, Some(p))?;
    let meta = fs::metadata(&file)?;
    if meta.is_dir() {
        return Err(Error(format!("{p} is a directory; use list_files")));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(Error(format!("{p} is too large ({} bytes)", meta.len())));
    }
    let buf = fs::read(&file)?;
    if has_nul_header(&buf) {
        return Err(Error(format!("{p} looks like a binary file")));
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.split('\n').collect();
    // A trailing newline does not start an extra line; only one is dropped, as in the TS.
    if lines.last() == Some(&"") {
        lines.pop();
    }
    if lines.is_empty() {
        return Ok(format!("{p}: empty file (0 lines)"));
    }
    let offset = opt_int(args.get("offset"), "offset")?.unwrap_or(1);
    let limit = opt_int(args.get("limit"), "limit")?.unwrap_or(DEFAULT_READ_LIMIT);
    let total = lines.len();
    if offset > total {
        return Err(Error(format!("offset {offset} is past the end ({total} lines)")));
    }
    let end = (offset - 1).saturating_add(limit).min(total);
    let body = lines[offset - 1..end]
        .iter()
        .enumerate()
        .map(|(i, l)| format!("{}\t{}", offset + i, clip(l, MAX_LINE_CHARS)))
        .collect::<Vec<_>>()
        .join("\n");
    let more = if end < total { format!("; use offset={} to continue", end + 1) } else { String::new() };
    Ok(format!("{p} (lines {offset}-{end} of {total}{more})\n{body}"))
}

/// Binary check: a NUL byte in the first 8000 bytes, as in the TS.
fn has_nul_header(buf: &[u8]) -> bool {
    buf[..buf.len().min(8000)].contains(&0)
}

#[derive(Default)]
struct Hits {
    lines: Vec<String>,
    truncated: bool,
}

impl Hits {
    fn add(&mut self, file: &str, line: usize, text: &str) {
        if self.lines.len() >= MAX_SEARCH {
            self.truncated = true;
            return;
        }
        self.lines.push(format!("{file}:{line}: {}", clip(text, MAX_LINE_CHARS)));
    }
}

fn search(root: &Path, args: &Map<String, Value>) -> Result<String> {
    let pattern = opt_string(args.get("pattern"), "pattern")?.ok_or_else(|| Error("\"pattern\" is required".into()))?;
    let re = Regex::new(pattern).map_err(|m| Error(format!("invalid regex: {m}")))?;
    let target = confine(root, opt_string(args.get("path"), "path")?)?;
    let rel = rel_posix(root, &target);
    let filter = make_glob_filter(opt_string(args.get("glob"), "glob")?)?;
    let keep = |f: &str| filter.as_ref().is_none_or(|g| g.matches(f));

    let mut hits = Hits::default();
    // git grep runs only where its ERE and our regex agree; everything else is scanned here.
    let mut via_git = false;
    if is_portable(pattern) && is_git_root(root) {
        let run = git(root, &["grep", "-nE", "-I", "-z", "--untracked", "-e", pattern, "--", &rel])?;
        if run.code == 0 || run.code == 1 {
            via_git = true;
            for (file, line, text) in run.stdout.split('\n').filter_map(parse_grep_line) {
                if keep(file) {
                    hits.add(file, line, text);
                }
            }
        }
    }

    if !via_git {
        let files: Vec<String> = if is_file(&target) { vec![rel] } else { project_files(root, &target)? };
        for f in files.iter().filter(|f| keep(f)) {
            let abs = root.join(f);
            let Ok(meta) = fs::metadata(&abs) else { continue };
            if meta.len() > MAX_FILE_BYTES {
                continue;
            }
            let Ok(buf) = fs::read(&abs) else { continue };
            if has_nul_header(&buf) {
                continue;
            }
            for (i, line) in String::from_utf8_lossy(&buf).split('\n').enumerate() {
                if re.is_match(line) {
                    hits.add(f, i + 1, line);
                }
            }
            if hits.truncated {
                break;
            }
        }
    }

    if hits.lines.is_empty() {
        return Ok("(no matches)".into());
    }
    let body = hits.lines.join("\n");
    Ok(if hits.truncated {
        format!("{body}\n… truncated at {MAX_SEARCH} matches; refine pattern, path or glob")
    } else {
        body
    })
}

/// `git grep -z -n` prints `file\0line\0text` per match. Lines that do not fit that shape are skipped.
fn parse_grep_line(line: &str) -> Option<(&str, usize, &str)> {
    let mut parts = line.splitn(3, '\0');
    let file = parts.next()?;
    let num = parts.next()?;
    let text = parts.next()?;
    if file.is_empty() || num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((file, num.parse().ok()?, text))
}

/// True when git's grep and our regex mean the same thing. Backslash escapes, `(?` groups, and lazy
/// quantifiers (`*?`, `+?`, `??`, `}?`) differ between POSIX ERE and JS.
fn is_portable(pattern: &str) -> bool {
    if pattern.contains('\\') || pattern.contains("(?") {
        return false;
    }
    !pattern
        .as_bytes()
        .windows(2)
        .any(|w| matches!(w[0], b'*' | b'+' | b'?' | b'}') && w[1] == b'?')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::fs;

    /// A repo with `src/App.tsx`, `README.md`, a file outside the repo, and a symlink inside the
    /// repo that points at that outside file. Each tag gets its own directory so tests can run in parallel.
    fn fixture(tag: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("d2d-ai-tools-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let repo = base.join("repo");
        fs::create_dir_all(repo.join("src")).expect("mkdir src");
        fs::write(repo.join("src/App.tsx"), "export const a = 1;\nconst needle = 2;\nexport default a;\n").expect("write App");
        fs::write(repo.join("README.md"), "# readme\n").expect("write README");
        let outside = base.join("outside.txt");
        fs::write(&outside, "secret\n").expect("write outside");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, repo.join("link.txt")).expect("symlink");
        (repo, outside)
    }

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn read_file_returns_numbered_lines_and_honours_offset_and_limit() {
        let (repo, _) = fixture("read");
        let all = run_tool(&repo, "read_file", &args(json!({ "path": "src/App.tsx" })));
        assert!(!all.is_error, "{}", all.content);
        assert!(all.content.contains("needle") && all.content.contains("export default"));

        let one = run_tool(&repo, "read_file", &args(json!({ "path": "src/App.tsx", "offset": 3, "limit": 1 })));
        assert!(!one.is_error, "{}", one.content);
        assert!(one.content.contains("export default") && !one.content.contains("needle"), "{}", one.content);
    }

    #[test]
    fn paths_that_leave_the_repository_are_refused() {
        let (repo, _) = fixture("escape");
        let up = run_tool(&repo, "read_file", &args(json!({ "path": "../outside.txt" })));
        assert!(up.is_error);
        assert_eq!(up.content, "error: path escapes the repository: ../outside.txt");

        let abs = run_tool(&repo, "read_file", &args(json!({ "path": "/etc/hosts" })));
        assert!(abs.is_error);
        assert_eq!(abs.content, "error: absolute paths are not allowed: /etc/hosts");

        let win = run_tool(&repo, "read_file", &args(json!({ "path": "C:\\x.txt" })));
        assert!(win.is_error && win.content.contains("absolute paths are not allowed"), "{}", win.content);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_inside_the_repo_cannot_point_outside_it() {
        let (repo, _) = fixture("symlink");
        let out = run_tool(&repo, "read_file", &args(json!({ "path": "link.txt" })));
        assert!(out.is_error, "{}", out.content);
        assert!(out.content.contains("path escapes the repository"), "{}", out.content);
    }

    #[test]
    fn search_reports_file_line_and_text() {
        let (repo, _) = fixture("search");
        let hit = run_tool(&repo, "search", &args(json!({ "pattern": "needle" })));
        assert!(!hit.is_error, "{}", hit.content);
        assert!(hit.content.contains("App.tsx:2: const needle = 2;"), "{}", hit.content);
    }

    #[test]
    fn list_files_shows_repo_files() {
        let (repo, _) = fixture("list");
        let out = run_tool(&repo, "list_files", &args(json!({})));
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("src/App.tsx") && out.content.contains("README.md"), "{}", out.content);
    }

    #[test]
    fn unknown_tools_and_directories_read_as_files_are_errors() {
        let (repo, _) = fixture("misc");
        let nope = run_tool(&repo, "nope", &args(json!({})));
        assert!(nope.is_error);
        assert!(nope.content.starts_with("error: unknown tool \"nope\" (available: list_files, read_file, search)"));

        let dir = run_tool(&repo, "read_file", &args(json!({ "path": "src" })));
        assert!(dir.is_error);
        assert_eq!(dir.content, "error: src is a directory; use list_files");
    }

    #[test]
    fn describe_call_names_the_target() {
        assert_eq!(describe_call("read_file", &args(json!({ "path": "src/App.tsx" }))), "read_file src/App.tsx");
        assert_eq!(describe_call("list_files", &args(json!({ "glob": "*.css" }))), "list_files *.css");
        assert_eq!(describe_call("list_files", &args(json!({}))), "list_files");
    }
}
