//! First-time setup of the pieces that are not in the binary (ADR 0011/0012): ffmpeg and a Chrome for Testing.
//! Both land in the user directory where `d2d-media` and `d2d-cdp` look for them. Downloads go through `curl`
//! (`d2d_types::http`), unpacking through the system `gunzip` / `unzip`; every step is idempotent and an
//! interrupted download never looks finished.

use std::path::{Path, PathBuf};
use std::process::Command;

use d2d_types::http;
use d2d_types::user::user_dir;
use d2d_types::{Error, Log, Result, err};

/// Release tag of github.com/eugeneware/ffmpeg-static that the TypeScript build used.
pub const FFMPEG_RELEASE: &str = "b6.1.1";
const CHROME_INDEX: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    Arm64,
    X64,
}

/// The OS and CPU this binary runs on; an error naming it when unsupported (Windows is WSL only).
pub fn platform() -> Result<(Os, Arch)> {
    let os = match std::env::consts::OS {
        "macos" => Os::Mac,
        "linux" => Os::Linux,
        o => return Err(err!("{o} is not supported: use macOS, Linux, or Windows through WSL")),
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => Arch::Arm64,
        "x86_64" => Arch::X64,
        a => return Err(err!("{a} CPUs are not supported (arm64 and x86_64 are)")),
    };
    Ok((os, arch))
}

fn run(cmd: &mut Command, what: &str) -> Result<()> {
    let out = cmd.output().map_err(|e| err!("{what}: could not run {:?} ({e})", cmd.get_program()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(err!("{what} failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

pub mod ffmpeg {
    use super::*;

    /// `<user dir>/bin/ffmpeg`: the second place `d2d-media` looks.
    pub fn path() -> PathBuf {
        user_dir().join("bin").join("ffmpeg")
    }

    pub fn installed() -> bool {
        d2d_types::util::is_executable(&path())
    }

    pub fn url() -> Result<String> {
        let (os, arch) = platform()?;
        let name = format!(
            "ffmpeg-{}-{}",
            if os == Os::Mac { "darwin" } else { "linux" },
            if arch == Arch::Arm64 { "arm64" } else { "x64" }
        );
        Ok(format!("https://github.com/eugeneware/ffmpeg-static/releases/download/{FFMPEG_RELEASE}/{name}.gz"))
    }

    /// Downloads the static ffmpeg build (~20 MB) unless it is already there.
    pub fn install(log: &Log) -> Result<PathBuf> {
        let dest = path();
        if installed() {
            return Ok(dest);
        }
        let url = url()?;
        log(&format!("• Downloading ffmpeg ({FFMPEG_RELEASE}) from {url}"));
        let gz = dest.with_extension("gz");
        http::download(&url, &gz, &[], true)?;
        let tmp = dest.with_extension("part");
        let out = std::fs::File::create(&tmp)?;
        run(Command::new("gunzip").arg("-c").arg(&gz).stdout(out), "Unpacking ffmpeg")?;
        let _ = std::fs::remove_file(&gz);
        set_executable(&tmp)?;
        std::fs::rename(&tmp, &dest)?;
        log(&format!("✓ ffmpeg at {}", d2d_types::util::display_path(&dest)));
        Ok(dest)
    }
}

pub mod chrome {
    use super::*;

    pub fn root() -> PathBuf {
        user_dir().join("browsers")
    }

    /// The executable inside an unpacked Chrome for Testing folder.
    pub fn executable_in(dir: &Path) -> Option<PathBuf> {
        let mac = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find_map(|p| {
            let app = p.join("Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing");
            app.is_file().then_some(app)
        });
        mac.or_else(|| {
            std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path().join("chrome")).find(|p| d2d_types::util::is_executable(p))
        })
    }

    /// The newest Chrome for Testing that `install` put in the user directory.
    pub fn find_installed() -> Option<PathBuf> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(root()).ok()?.flatten().map(|e| e.path()).collect();
        dirs.retain(|d| d.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("chrome-")));
        dirs.sort_by(|a, b| version_key(b).cmp(&version_key(a)));
        dirs.iter().find_map(|d| executable_in(d))
    }

    fn version_key(p: &Path) -> Vec<u32> {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        n.trim_start_matches("chrome-").split('.').map(|x| x.parse().unwrap_or(0)).collect()
    }

    fn platform_name() -> Result<&'static str> {
        Ok(match platform()? {
            (Os::Mac, Arch::Arm64) => "mac-arm64",
            (Os::Mac, Arch::X64) => "mac-x64",
            (Os::Linux, Arch::Arm64) => "linux-arm64",
            (Os::Linux, Arch::X64) => "linux64",
        })
    }

    /// `(version, zip url)` of the Stable channel for this platform.
    pub fn latest() -> Result<(String, String)> {
        let r = http::request(&http::Request { url: CHROME_INDEX.into(), ..Default::default() })?;
        if !r.ok() {
            return Err(err!("{CHROME_INDEX} answered {}", r.status));
        }
        pick(&r.json()?, platform_name()?)
    }

    pub(crate) fn pick(index: &serde_json::Value, platform: &str) -> Result<(String, String)> {
        let stable = &index["channels"]["Stable"];
        let version = stable["version"].as_str().ok_or_else(|| Error::new("The Chrome for Testing index has no Stable version"))?;
        let url = stable["downloads"]["chrome"]
            .as_array()
            .and_then(|l| l.iter().find(|d| d["platform"] == platform))
            .and_then(|d| d["url"].as_str())
            .ok_or_else(|| err!("Chrome for Testing has no build for {platform}"))?;
        Ok((version.to_string(), url.to_string()))
    }

    /// Downloads Chrome for Testing (~150 MB) unless one is already installed.
    pub fn install(log: &Log) -> Result<PathBuf> {
        if let Some(p) = find_installed() {
            return Ok(p);
        }
        let (version, url) = latest()?;
        log(&format!("• Downloading Chrome for Testing {version} from {url}"));
        let dir = root().join(format!("chrome-{version}"));
        let zip = root().join(format!("chrome-{version}.zip"));
        http::download(&url, &zip, &[], true)?;
        let tmp = root().join(format!("chrome-{version}.part"));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        run(Command::new("unzip").arg("-q").arg(&zip).arg("-d").arg(&tmp), "Unpacking Chrome (needs `unzip`)")?;
        let _ = std::fs::remove_file(&zip);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::rename(&tmp, &dir)?;
        let exe = executable_in(&dir).ok_or_else(|| Error::new("Chrome was unpacked but its executable was not found"))?;
        log(&format!("✓ Chrome at {}", d2d_types::util::display_path(&exe)));
        Ok(exe)
    }
}

/// Android platform-tools (adb), for filming Android apps (ADR 0013). Google's own zip; Linux builds are x64 only.
pub mod platform_tools {
    use super::*;

    /// `<user dir>/bin/platform-tools`: where `d2d-android` looks after the SDK.
    pub fn dir() -> PathBuf {
        user_dir().join("bin").join("platform-tools")
    }

    pub fn adb() -> PathBuf {
        dir().join("adb")
    }

    pub fn url() -> Result<String> {
        let (os, arch) = platform()?;
        let name = match (os, arch) {
            (Os::Mac, _) => "darwin",
            (Os::Linux, Arch::X64) => "linux",
            (Os::Linux, Arch::Arm64) => {
                return Err(err!("Google publishes no Linux arm64 platform-tools: install adb from your package manager (apt install adb)"));
            }
        };
        Ok(format!("https://dl.google.com/android/repository/platform-tools-latest-{name}.zip"))
    }

    /// Downloads platform-tools (~15 MB) unless adb is already there.
    pub fn install(log: &Log) -> Result<PathBuf> {
        let dest = adb();
        if d2d_types::util::is_executable(&dest) {
            return Ok(dest);
        }
        let url = url()?;
        log(&format!("• Downloading Android platform-tools from {url}"));
        let bin = user_dir().join("bin");
        std::fs::create_dir_all(&bin)?;
        let zip = bin.join("platform-tools.zip");
        http::download(&url, &zip, &[], true)?;
        let _ = std::fs::remove_dir_all(dir());
        run(Command::new("unzip").arg("-q").arg(&zip).arg("-d").arg(&bin), "Unpacking platform-tools (needs `unzip`)")?;
        let _ = std::fs::remove_file(&zip);
        if !d2d_types::util::is_executable(&dest) {
            return Err(err!("platform-tools was unpacked but adb was not found at {}", dest.display()));
        }
        log(&format!("✓ adb at {}", d2d_types::util::display_path(&dest)));
        Ok(dest)
    }
}

fn set_executable(p: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chrome_index_is_read_for_the_platform() {
        let idx = json!({"channels": {"Stable": {"version": "157.0.1", "downloads": {"chrome": [
            {"platform": "linux64", "url": "https://x/l.zip"}, {"platform": "mac-arm64", "url": "https://x/m.zip"}]}}}});
        assert_eq!(chrome::pick(&idx, "mac-arm64").unwrap(), ("157.0.1".into(), "https://x/m.zip".into()));
        assert!(chrome::pick(&idx, "mac-x64").unwrap_err().0.contains("no build for mac-x64"));
    }

    #[test]
    fn ffmpeg_url_names_this_platform() {
        let u = ffmpeg::url().unwrap();
        assert!(u.contains(FFMPEG_RELEASE) && u.ends_with(".gz"));
    }
}
