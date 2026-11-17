//! Port of `packages/core/test/change.test.ts`: uncommitted work and commit ranges, scoped to the project folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use d2d_ai::change::{ChangeSpec, read_change, read_uncommitted, uncommitted_files};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("d2d-ai-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=T", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .expect("run git");
    assert!(status.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&status.stderr));
}

#[test]
fn uncommitted_work_is_a_change_scoped_to_the_project_folder() {
    let tmp = TempDir::new("change");
    let root = &tmp.0;
    git(root, &["init", "-q"]);
    let app = root.join("app");
    fs::create_dir_all(&app).expect("mkdir app");
    fs::write(app.join("page.js"), "one\n").expect("write page");
    fs::write(root.join("outside.txt"), "not the project\n").expect("write outside");

    // Nothing committed yet: new files are the whole Change.
    let first = read_uncommitted(&app, &[]).expect("first uncommitted");
    assert_eq!(first.files, vec!["page.js".to_string()]);
    assert!(first.diff.contains("+one"), "diff: {}", first.diff);

    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "App"]);
    fs::write(app.join("page.js"), "one\ntwo\n").expect("append page");
    fs::write(app.join("new.js"), "a\nb\n").expect("write new");
    let next = read_uncommitted(&app, &[]).expect("next uncommitted");
    let mut files = next.files.clone();
    files.sort();
    assert_eq!(files, vec!["new.js".to_string(), "page.js".to_string()]);
    assert!(next.diff.contains("+two"), "diff: {}", next.diff);

    let mut stats = uncommitted_files(&app).expect("stats");
    stats.sort_by(|a, b| a.path.cmp(&b.path));
    let got: Vec<(String, usize, usize)> = stats.into_iter().map(|f| (f.path, f.added, f.removed)).collect();
    assert_eq!(
        got,
        vec![("new.js".to_string(), 2, 0), ("page.js".to_string(), 1, 0)]
    );

    // A commit's diff uses the same folder-relative paths the planner opens.
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "More"]);
    let mut committed = read_change(&app, &ChangeSpec::Range("HEAD~1".into()), &[])
        .expect("range change")
        .files;
    committed.sort();
    assert_eq!(committed, vec!["new.js".to_string(), "page.js".to_string()]);

    let err = read_uncommitted(&app, &[]).expect_err("nothing left uncommitted");
    assert!(err.0.starts_with("No uncommitted changes"), "error: {}", err.0);
}
