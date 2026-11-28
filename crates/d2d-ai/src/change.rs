//! A Change: the code differences that introduced a feature (a local git range, or a group of commits).
//!
//! Port of `packages/core/src/change.ts`. Git is driven through the `git` CLI, one process per call, as the TS did.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use d2d_types::{Result, err};

/// Tests, lockfiles and build output are noise for a planner; they never make it into a Change.
const EXCLUDES: [&str; 9] = [
    ":(exclude,glob)**/*.test.*",
    ":(exclude,glob)**/*.spec.*",
    ":(exclude,glob)**/__tests__/**",
    ":(exclude,glob)**/node_modules/**",
    ":(exclude,glob)**/*.lock",
    ":(exclude,glob)**/package-lock.json",
    ":(exclude,glob)**/pnpm-lock.yaml",
    ":(exclude,glob)**/*.min.*",
    ":(exclude,glob)**/*.map",
];

/// Prompts stay bounded; the planner can read files for anything cut off. Counted in UTF-16 units, as the TS did.
const MAX_DIFF: usize = 120_000;

/// The tree every root commit is diffed against.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Label of the Change made of the work not yet committed.
pub const UNCOMMITTED: &str = "uncommitted changes";

/// `range` is a readable label: the git range, or the commit list when the commits are not contiguous.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub range: String,
    pub diff: String,
    pub files: Vec<String>,
}

/// A git revision range ("a..b", "HEAD~1") or commits (shas, any order) that together make one Change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeSpec {
    Range(String),
    Commits(Vec<String>),
}

/// One file of uncommitted work, with lines added and removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub added: usize,
    pub removed: usize,
}

/// `git -C <repo>`. Each call is a fresh process, as the TS `execFileSync` was.
struct Git<'a>(&'a Path);

impl Git<'_> {
    fn output(&self, args: &[&str]) -> Result<Output> {
        Command::new("git")
            .arg("-C")
            .arg(self.0)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| err!("failed to run git: {e}"))
    }

    /// Stdout of a run that must succeed; a failure carries git's own message.
    fn run(&self, args: &[&str]) -> Result<String> {
        let out = self.output(args)?;
        if out.status.success() {
            return Ok(text(&out.stdout));
        }
        Err(err!("git {} failed: {}", args.join(" "), text(&out.stderr).trim()))
    }

    fn succeeds(&self, args: &[&str]) -> bool {
        self.run(args).is_ok()
    }

    /// Stdout whatever the exit status. `git diff --no-index` exits 1 when the files differ, which is the normal
    /// case for a new file against /dev/null. A spawn failure reads as empty, as the TS `catch` did.
    fn stdout_any(&self, args: &[&str]) -> String {
        self.output(args).map(|o| text(&o.stdout)).unwrap_or_default()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Non-empty lines, as the TS `split('\n').filter(Boolean)`.
fn lines(s: &str) -> impl Iterator<Item = &str> {
    s.split('\n').filter(|l| !l.is_empty())
}

/// Short sha for labels, as the TS `sha.slice(0, 7)`.
fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// Pathspecs of the files a Change covers: `ui_paths`, or everything, minus tests, lockfiles and build output.
fn pathspecs(ui_paths: &[String]) -> Vec<String> {
    let mut specs: Vec<String> = if ui_paths.is_empty() {
        vec![".".to_owned()]
    } else {
        ui_paths.iter().map(|p| format!(":(glob){p}")).collect()
    };
    specs.extend(EXCLUDES.iter().map(|s| (*s).to_owned()));
    specs
}

/// The argv shape of every diff and listing here: `head`, the revisions, then `--` and the pathspecs.
fn argv<'a>(head: &[&'a str], revs: &[&'a str], specs: &'a [String]) -> Vec<&'a str> {
    let mut v: Vec<&str> = head.to_vec();
    v.extend_from_slice(revs);
    v.push("--");
    v.extend(specs.iter().map(String::as_str));
    v
}

fn where_clause(ui_paths: &[String]) -> String {
    if ui_paths.is_empty() {
        String::new()
    } else {
        format!(" under uiPaths ({})", ui_paths.join(", "))
    }
}

fn require_git(git: &Git, repo: &Path) -> Result<()> {
    git.run(&["rev-parse", "--git-dir"])
        .map(|_| ())
        .map_err(|_| err!("{} is not a git repository", repo.display()))
}

struct Diffed {
    diff: String,
    files: Vec<String>,
}

/// `git diff` of `revs` with its file list. `--relative`: paths relative to the project folder and only files under
/// it, so a project in a subfolder of its repository reads the same paths its planner opens.
fn diff_of(git: &Git, revs: &[&str], specs: &[String]) -> Result<Diffed> {
    let diff = git.run(&argv(&["diff", "--relative", "--no-color", "-U5"], revs, specs))?;
    let files = git.run(&argv(&["diff", "--relative", "--name-only"], revs, specs))?;
    Ok(Diffed {
        diff,
        files: lines(&files).map(str::to_owned).collect(),
    })
}

/// Keeps the first occurrence of each item, as the TS `new Set([...])` did, so file order stays the diff's order.
fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for s in items {
        if seen.insert(s.clone()) {
            out.push(s);
        }
    }
    out
}

/// Caps the diff at `MAX_DIFF` UTF-16 units, marking the cut, so one huge change cannot exhaust the prompt.
/// Cutting at a char boundary is the only difference from a raw JS `slice`: it never leaves a lone surrogate.
fn bounded(diff: String) -> String {
    let mut units = 0;
    for (i, c) in diff.char_indices() {
        if units + c.len_utf16() > MAX_DIFF {
            return format!("{}\n…[diff truncated]", &diff[..i]);
        }
        units += c.len_utf16();
    }
    diff
}

/// Reads the Change named by a git range or by commits. Errors as the TS did: "No changes in …" when the
/// range or commits have no diff under the pathspecs.
pub fn read_change(repo: &Path, spec: &ChangeSpec, ui_paths: &[String]) -> Result<Change> {
    let git = Git(repo);
    require_git(&git, repo)?;
    let specs = pathspecs(ui_paths);
    let place = where_clause(ui_paths);
    match spec {
        ChangeSpec::Range(range) => {
            let d = diff_of(&git, &[range.as_str()], &specs)?;
            if d.diff.trim().is_empty() {
                return Err(err!("No changes in \"git diff {range}\"{place} for {}", repo.display()));
            }
            Ok(Change {
                range: range.clone(),
                files: d.files,
                diff: bounded(d.diff),
            })
        }
        ChangeSpec::Commits(shas) => commits_change(&git, repo, shas, &specs, &place),
    }
}

fn commits_change(git: &Git, repo: &Path, shas: &[String], specs: &[String], place: &str) -> Result<Change> {
    let commits = ordered_in(git, shas)?;
    let (Some(oldest), Some(newest)) = (commits.first(), commits.last()) else {
        return Err(err!("A Change needs at least one commit"));
    };

    if commits.len() == 1 || contiguous(git, &commits)? {
        let label = if commits.len() == 1 {
            short(newest).to_owned()
        } else {
            format!("{}..{}", short(oldest), short(newest))
        };
        let range = format!("{}..{newest}", base_of(git, oldest));
        let d = diff_of(git, &[range.as_str()], specs)?;
        if d.diff.trim().is_empty() {
            return Err(err!("No changes in {label}{place} for {}", repo.display()));
        }
        return Ok(Change {
            range: label,
            files: d.files,
            diff: bounded(d.diff),
        });
    }

    // Not contiguous: each commit's own diff, oldest first, so the planner reads them in the order they happened.
    let mut parts = Vec::new();
    let mut files = Vec::new();
    for sha in &commits {
        let range = format!("{}..{sha}", base_of(git, sha));
        let d = diff_of(git, &[range.as_str()], specs)?;
        if d.diff.trim().is_empty() {
            continue;
        }
        let subject = git.run(&["log", "-1", "--format=%s", sha])?;
        parts.push(format!("# Commit {}: {}\n{}", short(sha), subject.trim(), d.diff));
        files.extend(d.files);
    }
    let labels = commits.iter().map(|s| short(s)).collect::<Vec<_>>().join(", ");
    if parts.is_empty() {
        return Err(err!("No changes in {labels}{place} for {}", repo.display()));
    }
    Ok(Change {
        range: labels,
        files: unique(files),
        diff: bounded(parts.join("\n")),
    })
}

/// Files not yet committed under the project folder (modified, staged, deleted, new), with lines added and removed.
pub fn uncommitted_files(repo: &Path) -> Result<Vec<FileChange>> {
    let git = Git(repo);
    require_git(&git, repo)?;
    let specs = pathspecs(&[]);
    let head = head_or_empty(&git);
    let numstat = git.run(&argv(&["diff", "--relative", "--numstat"], &[head.as_str()], &specs))?;
    let mut out: Vec<FileChange> = lines(&numstat).map(parse_numstat).collect();
    for path in untracked(&git, &specs)? {
        let added = line_count(&repo.join(&path));
        out.push(FileChange {
            path,
            added,
            removed: 0,
        });
    }
    Ok(out)
}

/// One `--numstat` row: `added<TAB>removed<TAB>path`. Binary files print `-`, which reads as 0.
fn parse_numstat(line: &str) -> FileChange {
    let mut it = line.splitn(3, '\t');
    let added = it.next().unwrap_or("").parse().unwrap_or(0);
    let removed = it.next().unwrap_or("").parse().unwrap_or(0);
    let path = it.next().unwrap_or("").to_owned();
    FileChange { path, added, removed }
}

/// Lines of a new text file; 0 for binary or very large files, which the diff does not show either.
fn line_count(file: &Path) -> usize {
    let Ok(meta) = std::fs::metadata(file) else {
        return 0;
    };
    if meta.len() > 1_000_000 {
        return 0;
    }
    let Ok(bytes) = std::fs::read(file) else {
        return 0;
    };
    if bytes.contains(&0) {
        return 0;
    }
    // `split('\n').length` is newlines + 1; a trailing newline does not start an extra line.
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    newlines + usize::from(!bytes.ends_with(b"\n"))
}

/// The Change made of the work not yet committed: every tracked file against HEAD (staged or not), plus new files in
/// full. A repository with no commits yet diffs against the empty tree, so a brand-new project can be planned.
pub fn read_uncommitted(repo: &Path, ui_paths: &[String]) -> Result<Change> {
    let git = Git(repo);
    require_git(&git, repo)?;
    let specs = pathspecs(ui_paths);
    let head = head_or_empty(&git);
    let tracked = diff_of(&git, &[head.as_str()], &specs)?;
    let added = untracked(&git, &specs)?;

    let mut parts = vec![tracked.diff];
    for f in &added {
        parts.push(git.stdout_any(&["diff", "--no-index", "--no-color", "-U5", "--", "/dev/null", f]));
    }
    let diff = parts
        .into_iter()
        .filter(|d| !d.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if diff.trim().is_empty() {
        return Err(err!("No uncommitted changes{} in {}", where_clause(ui_paths), repo.display()));
    }
    Ok(Change {
        range: UNCOMMITTED.to_owned(),
        files: unique(tracked.files.into_iter().chain(added)),
        diff: bounded(diff),
    })
}

/// HEAD's sha, or the empty tree when the repository has no commits yet.
fn head_or_empty(git: &Git) -> String {
    git.run(&["rev-parse", "--verify", "--quiet", "HEAD"])
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| EMPTY_TREE.to_owned())
}

/// New files under the project folder that git does not ignore, relative to it.
fn untracked(git: &Git, specs: &[String]) -> Result<Vec<String>> {
    let out = git.run(&argv(&["ls-files", "--others", "--exclude-standard"], &[], specs))?;
    Ok(lines(&out).map(str::to_owned).collect())
}

/// The full shas of a Change's commits, deduplicated and oldest first.
pub fn ordered_commits(repo: &Path, shas: &[String]) -> Result<Vec<String>> {
    ordered_in(&Git(repo), shas)
}

fn ordered_in(git: &Git, shas: &[String]) -> Result<Vec<String>> {
    if shas.is_empty() {
        return Err(err!("A Change needs at least one commit"));
    }
    let resolved = shas
        .iter()
        .map(|s| {
            git.run(&["rev-parse", "--verify", "--quiet", &format!("{s}^{{commit}}")])
                .map(|o| o.trim().to_owned())
                .map_err(|_| err!("{s} is not a commit"))
        })
        .collect::<Result<Vec<String>>>()?;

    let mut timed = Vec::new();
    for sha in unique(resolved) {
        let when = git.run(&["log", "-1", "--format=%ct", &sha])?;
        timed.push((sha, when.trim().parse::<i64>().unwrap_or(0)));
    }

    // Insertion sort rather than `sort_by`: with clock skew the ancestry test and commit time can disagree, and
    // std's sort may panic on an inconsistent comparator (panic = abort in release). Commit lists are short.
    let mut out: Vec<(String, i64)> = Vec::with_capacity(timed.len());
    for item in timed {
        let mut pos = out.len();
        while pos > 0 && order(git, &out[pos - 1], &item) == Ordering::Greater {
            pos -= 1;
        }
        out.insert(pos, item);
    }
    Ok(out.into_iter().map(|(sha, _)| sha).collect())
}

/// Ancestors first; commit time orders unrelated commits.
fn order(git: &Git, a: &(String, i64), b: &(String, i64)) -> Ordering {
    if is_ancestor(git, &a.0, &b.0) {
        Ordering::Less
    } else if is_ancestor(git, &b.0, &a.0) {
        Ordering::Greater
    } else {
        a.1.cmp(&b.1)
    }
}

fn is_ancestor(git: &Git, ancestor: &str, descendant: &str) -> bool {
    git.succeeds(&["merge-base", "--is-ancestor", ancestor, descendant])
}

/// What a commit is diffed against: its first parent, or the empty tree for a root commit.
fn base_of(git: &Git, sha: &str) -> String {
    git.run(&["rev-parse", "--verify", "--quiet", &format!("{sha}~1")])
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|_| EMPTY_TREE.to_owned())
}

/// True when the commits (oldest first) are exactly the first-parent history from the oldest's parent to the newest.
fn contiguous(git: &Git, commits: &[String]) -> Result<bool> {
    let (Some(oldest), Some(newest)) = (commits.first(), commits.last()) else {
        return Ok(false);
    };
    let base = base_of(git, oldest);
    let range = if base == EMPTY_TREE {
        newest.clone()
    } else {
        format!("{base}..{newest}")
    };
    let chain_out = git.run(&["rev-list", "--first-parent", &range])?;
    let chain: HashSet<&str> = lines(&chain_out).collect();
    let count = lines(&chain_out).count();
    Ok(count == commits.len() && commits.iter().all(|c| chain.contains(c.as_str())))
}
