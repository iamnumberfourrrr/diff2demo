//! `init` detection: reads files only, never runs anything, and reports what it based its guess on.

use std::fs;
use std::path::PathBuf;

use d2d_ai::detect::detect_project;

fn repo(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("d2d-ai-detect-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("repo dir");
    dir
}

#[test]
fn a_dev_script_in_package_json_is_the_basis() {
    let dir = repo("dev");
    fs::write(dir.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).expect("package.json");
    let found = detect_project(&dir).expect("detect");
    assert_eq!(found.basis, "package.json script \"dev\"");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_package_json_without_a_dev_script_says_so() {
    let dir = repo("nodev");
    fs::write(dir.join("package.json"), r#"{"name":"x"}"#).expect("package.json");
    let found = detect_project(&dir).expect("detect");
    assert!(found.basis.contains("(no dev script)"), "basis: {}", found.basis);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_malformed_package_json_is_an_error_as_in_the_ts() {
    let dir = repo("bad");
    fs::write(dir.join("package.json"), "{not json").expect("package.json");
    assert!(detect_project(&dir).is_err());
    let _ = fs::remove_dir_all(&dir);
}
