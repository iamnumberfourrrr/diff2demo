//! Embeds the built Studio UI. `../d2d-ui/dist/manifest.txt` lists one `<path> <content-type>` per line (`#` comments
//! and blank lines allowed); each listed file must have a `<path>.gz` sibling. `index.html` is always served when
//! present. With no manifest the table is empty and the Studio shows its "not built" page.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let dist = manifest_dir.join("../d2d-ui/dist");
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("ui_table.rs");
    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rerun-if-changed={}", dist.join("manifest.txt").display());

    let mut entries: Vec<(String, String)> = Vec::new();
    let manifest = dist.join("manifest.txt");
    if manifest.is_file() {
        for line in fs::read_to_string(&manifest)?.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.splitn(2, char::is_whitespace);
            let path = parts.next().unwrap_or_default().to_string();
            let content_type = parts.next().unwrap_or("application/octet-stream").trim().to_string();
            entries.push((path, content_type));
        }
        if !entries.iter().any(|(p, _)| p == "index.html") {
            entries.push(("index.html".into(), "text/html; charset=utf-8".into()));
        }
    }

    let mut code = String::from("pub static UI_ASSETS: &[(&str, &str, &[u8])] = &[\n");
    for (path, content_type) in &entries {
        let gz = dist.join(format!("{path}.gz"));
        if !gz.is_file() {
            return Err(format!("{} is listed in the UI manifest but {} is missing", path, gz.display()).into());
        }
        code.push_str(&format!("    ({:?}, {:?}, include_bytes!({:?})),\n", path, content_type, absolute(&gz)?));
    }
    code.push_str("];\n");
    fs::write(&out, code)?;
    Ok(())
}

fn absolute(p: &Path) -> Result<String, Box<dyn Error>> {
    Ok(p.canonicalize()?.to_string_lossy().into_owned())
}
