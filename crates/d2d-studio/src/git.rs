//! A project's git repository: its Changes (commits and uncommitted work) and state for the Project card, and the
//! actions that move it (switch, fetch, pull). A port of `git.ts`. Git runs as a subprocess and never prompts for
//! credentials: the Studio has no terminal to answer with.

use std::path::Path;
use std::process::{Command, Output};

use d2d_api::{ChangeInfo, ChangedFile, GitBranch, GitState};

use crate::engine::Engine;
use crate::util::Fail;

/// Whether the folder is in a git work tree: its own, or a parent's (a project in a monorepo's subfolder).
/// `.git` may be a file (worktrees, submodules), so existence is the test.
pub fn inside_git(dir: &Path) -> bool {
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    abs.ancestors().any(|d| d.join(".git").exists())
}

fn command(repo: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new("git").arg("-C").arg(repo).args(args).env("GIT_TERMINAL_PROMPT", "0").output()
}

/// Trimmed stdout, or `None` when git exits non-zero (no upstream, detached HEAD, no such ref).
fn git_or_null(repo: &Path, args: &[&str]) -> Option<String> {
    let out = command(repo, args).ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Raw stdout. A non-zero exit is a 409 carrying git's own words ("Your local changes would be overwritten…"),
/// which are the useful error.
fn git(repo: &Path, args: &[&str]) -> Result<String, Fail> {
    match command(repo, args) {
        Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(Fail::new(409, if stderr.is_empty() { format!("git {} failed", args.join(" ")) } else { stderr }))
        }
        Err(e) => Err(Fail::new(409, e.to_string())),
    }
}

/// Like `git`, for the commands whose failure is a plain server error (the TypeScript `run` throws there).
fn git_checked(repo: &Path, args: &[&str]) -> Result<String, Fail> {
    match command(repo, args) {
        Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(out) => Err(Fail::new(500, String::from_utf8_lossy(&out.stderr).trim().to_string())),
        Err(e) => Err(Fail::new(500, e.to_string())),
    }
}

/// Recent commits touching the project folder, newest first; none in a repository without commits yet.
pub fn list_changes(repo: &Path, limit: usize) -> Result<Vec<ChangeInfo>, Fail> {
    if !inside_git(repo) || git_or_null(repo, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_none() {
        return Ok(vec![]);
    }
    // Only commits touching the project folder, with paths relative to it: a monorepo's subfolder is its own project.
    let n = limit.to_string();
    let stdout = git_checked(
        repo,
        &[
            "log",
            "-n",
            &n,
            "--no-merges",
            "--numstat",
            "--relative",
            "--format=%x1e%H%x1f%s%x1f%an%x1f%aI",
            "--",
            ".",
        ],
    )?;
    Ok(stdout
        .split('\x1e')
        .skip(1)
        .map(|chunk| {
            let mut lines = chunk.split('\n');
            let head = lines.next().unwrap_or("");
            let mut fields = head.split('\x1f');
            let sha = fields.next().unwrap_or("").to_string();
            let subject = fields.next().unwrap_or("").to_string();
            let author = fields.next().unwrap_or("").to_string();
            let when = fields.next().unwrap_or("").to_string();
            let files = lines
                .filter(|l| !l.trim().is_empty())
                .map(|l| {
                    let mut parts = l.split('\t');
                    let a = parts.next().unwrap_or("");
                    let r = parts.next().unwrap_or("");
                    // Numbers are `-` for binary files: those count as 0, as `Number(x) || 0` does.
                    ChangedFile {
                        path: parts.collect::<Vec<_>>().join("\t"),
                        added: a.parse().unwrap_or(0),
                        removed: r.parse().unwrap_or(0),
                    }
                })
                .collect();
            ChangeInfo { sha, subject, author, when, files }
        })
        .collect())
}

/// Work not yet committed under the project folder; none outside git.
pub fn list_uncommitted(engine: &dyn Engine, repo: &Path) -> Result<Vec<ChangedFile>, Fail> {
    if !inside_git(repo) {
        return Ok(vec![]);
    }
    Ok(engine.uncommitted_files(repo)?)
}

fn is_commit_id(rev: &str) -> bool {
    (4..=40).contains(&rev.len()) && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Full shas of a Change's commits (oldest first) and its name: the commit's subject, or "N commits: <newest subject>".
/// 400 when one is not a commit.
pub fn resolve_change(engine: &dyn Engine, repo: &Path, revs: &[String]) -> Result<(Vec<String>, String), Fail> {
    if !revs.iter().all(|r| is_commit_id(r)) {
        return Err(Fail::new(400, "\"shas\" must be commit ids (4–40 hex characters)"));
    }
    let shas = engine.ordered_commits(repo, revs).map_err(|e| Fail::new(400, e.0))?;
    let Some(last) = shas.last() else {
        return Err(Fail::new(400, "A Change needs at least one commit"));
    };
    let newest = git_checked(repo, &["log", "-1", "--format=%s", last])?.trim().to_string();
    let subject = if shas.len() == 1 { newest } else { format!("{} commits: {newest}", shas.len()) };
    Ok((shas, subject))
}

fn ref_exists(repo: &Path, r: &str) -> bool {
    git_or_null(repo, &["show-ref", "--verify", "--quiet", r]).is_some()
}

pub fn git_state(repo: &Path) -> Result<GitState, Fail> {
    let branch = git_or_null(repo, &["symbolic-ref", "--short", "-q", "HEAD"]);
    let head = git_or_null(repo, &["rev-parse", "--short", "HEAD"]).unwrap_or_default();
    let dirty = git(repo, &["status", "--porcelain"])?.lines().filter(|l| !l.is_empty()).count() as u32;

    let upstream = git_or_null(repo, &["rev-parse", "--abbrev-ref", "@{u}"]);
    let (mut ahead, mut behind) = (0, 0);
    if upstream.is_some() {
        // `@{u}...HEAD` counts the upstream-only commits first, then HEAD-only ones.
        let counts = git_or_null(repo, &["rev-list", "--left-right", "--count", "@{u}...HEAD"]).unwrap_or_default();
        let mut parts = counts.split_whitespace();
        behind = parts.next().and_then(|b| b.parse().ok()).unwrap_or(0);
        ahead = parts.next().and_then(|a| a.parse().ok()).unwrap_or(0);
    }

    let refs = git(repo, &["for-each-ref", "--format=%(refname)%09%(symref)%09%(HEAD)", "refs/heads", "refs/remotes"])?;
    let mut locals = Vec::new();
    let mut remotes = Vec::new();
    for line in refs.split('\n') {
        let mut f = line.split('\t');
        let r = f.next().unwrap_or("");
        let symref = f.next().unwrap_or("");
        let current = f.next().unwrap_or("");
        if let Some(name) = r.strip_prefix("refs/heads/") {
            locals.push(GitBranch { name: name.to_string(), remote: false, current: current == "*" });
        } else if let Some(name) = r.strip_prefix("refs/remotes/") {
            // origin/HEAD is a symbolic ref: not a branch.
            if symref.is_empty() {
                remotes.push(GitBranch { name: name.to_string(), remote: true, current: false });
            }
        }
    }
    // A remote branch with a local counterpart is already listed as the local one.
    let local_names: Vec<String> = locals.iter().map(|b| b.name.clone()).collect();
    let remote_only = remotes.into_iter().filter(|b| {
        let local = b.name.find('/').map_or(b.name.as_str(), |i| &b.name[i + 1..]);
        !local_names.iter().any(|n| n == local)
    });
    let mut branches = locals;
    branches.extend(remote_only);

    Ok(GitState { branch, head, dirty, upstream, ahead, behind, branches })
}

/// Switches to a local branch, or to a remote-tracking one ("origin/x") by creating a local branch that tracks it.
pub fn switch_branch(repo: &Path, name: &str) -> Result<(), Fail> {
    if ref_exists(repo, &format!("refs/heads/{name}")) {
        git(repo, &["switch", name])?;
        return Ok(());
    }
    if ref_exists(repo, &format!("refs/remotes/{name}")) {
        let local = name.find('/').map_or(name, |i| &name[i + 1..]);
        if ref_exists(repo, &format!("refs/heads/{local}")) {
            git(repo, &["switch", local])?;
        } else {
            git(repo, &["switch", "--track", name])?;
        }
        return Ok(());
    }
    Err(Fail::new(400, format!("{name} is not a branch of this repository")))
}

pub fn fetch_remotes(repo: &Path) -> Result<(), Fail> {
    git(repo, &["fetch", "--prune"]).map(|_| ())
}

pub fn pull_fast_forward(repo: &Path) -> Result<(), Fail> {
    git(repo, &["pull", "--ff-only"]).map(|_| ())
}
