//! The `adb` client: one process per command, the device picked by serial. [`Shell`] is the seam tests replace.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use d2d_types::util::{is_executable, which};
use d2d_types::{Result, err};

/// Runs an adb command for one device and returns its standard output.
pub trait Shell: Send {
    /// `adb -s <serial> <args…>`; an error carries adb's own message.
    fn adb(&self, args: &[&str]) -> Result<Vec<u8>>;

    /// `adb shell <command>` as text.
    fn shell(&self, command: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.adb(&["shell", command])?).into_owned())
    }

    /// Starts a long-running `adb shell <command>` (screenrecord). `None` where processes cannot be spawned.
    fn spawn_shell(&self, _command: &str) -> Result<Option<Child>> {
        Ok(None)
    }
}

/// The real adb binary.
pub struct Adb {
    pub bin: PathBuf,
    pub serial: String,
}

impl Shell for Adb {
    fn adb(&self, args: &[&str]) -> Result<Vec<u8>> {
        run(&self.bin, Some(&self.serial), args)
    }

    fn spawn_shell(&self, command: &str) -> Result<Option<Child>> {
        let child = Command::new(&self.bin)
            .args(["-s", &self.serial, "shell", command])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| err!("adb failed to start: {e}"))?;
        Ok(Some(child))
    }
}

fn run(bin: &Path, serial: Option<&str>, args: &[&str]) -> Result<Vec<u8>> {
    let mut cmd = Command::new(bin);
    if let Some(s) = serial {
        cmd.args(["-s", s]);
    }
    let out = cmd.args(args).stdin(Stdio::null()).output().map_err(|e| err!("adb failed to start: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        let msg = if msg.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { msg };
        return Err(err!("adb {}: {}", args.join(" "), msg.trim()));
    }
    Ok(out.stdout)
}

/// The adb to use: `$DIFF2DEMO_ADB`, the SDK's platform-tools (`$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, the default
/// SDK folder), `<user dir>/bin/platform-tools/adb`, or `adb` on PATH.
pub fn find_adb() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("DIFF2DEMO_ADB").map(PathBuf::from) {
        return if is_executable(&p) { Ok(p) } else { Err(err!("DIFF2DEMO_ADB is not an executable: {}", p.display())) };
    }
    let mut tried: Vec<PathBuf> = sdk_roots().into_iter().map(|r| r.join("platform-tools").join("adb")).collect();
    tried.push(d2d_types::user::user_dir().join("bin").join("platform-tools").join("adb"));
    if let Some(p) = tried.into_iter().find(|p| is_executable(p)) {
        return Ok(p);
    }
    which("adb").ok_or_else(|| {
        err!("adb not found. Run `diff2demo setup` to download Android platform-tools, or install Android Studio, or set DIFF2DEMO_ADB")
    })
}

/// Where an Android SDK may live.
pub fn sdk_roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        out.push(if cfg!(target_os = "macos") { home.join("Library/Android/sdk") } else { home.join("Android/Sdk") });
    }
    out
}

/// Serials of the devices adb sees as ready (`device` state), emulators included.
pub fn devices(bin: &Path) -> Result<Vec<String>> {
    let out = String::from_utf8_lossy(&run(bin, None, &["devices"])?).into_owned();
    Ok(parse_devices(&out))
}

pub fn parse_devices(out: &str) -> Vec<String> {
    out.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            match (it.next(), it.next()) {
                (Some(serial), Some("device")) => Some(serial.to_string()),
                _ => None,
            }
        })
        .collect()
}

/// The device to film on: `serial` when given, else the only one connected, else the emulator `avd` booted.
pub fn pick_device(bin: &Path, serial: Option<&str>, avd: Option<&str>, boot_timeout: Duration) -> Result<String> {
    let found = devices(bin)?;
    if let Some(s) = serial {
        return if found.iter().any(|d| d == s) {
            Ok(s.to_string())
        } else {
            Err(err!("Android device {s} is not connected (adb sees: {})", list(&found)))
        };
    }
    match (found.len(), avd) {
        (1, _) => Ok(found[0].clone()),
        (0, Some(avd)) => boot_emulator(bin, avd, boot_timeout),
        (0, None) => Err(err!(
            "No Android device or emulator is running. Start one in Android Studio, connect a phone with USB debugging, or set app.emulator to an AVD name"
        )),
        _ => Err(err!("Several Android devices are connected ({}): set app.serial to one", list(&found))),
    }
}

fn list(v: &[String]) -> String {
    if v.is_empty() { "none".into() } else { v.join(", ") }
}

/// Starts the emulator `avd` and waits until Android has finished booting.
fn boot_emulator(adb: &Path, avd: &str, timeout: Duration) -> Result<String> {
    let emulator = sdk_roots()
        .into_iter()
        .map(|r| r.join("emulator").join("emulator"))
        .find(|p| is_executable(p))
        .or_else(|| which("emulator"))
        .ok_or_else(|| err!("The Android emulator was not found (looked in $ANDROID_HOME/emulator): install it in Android Studio"))?;
    Command::new(&emulator)
        .args(["-avd", avd, "-no-snapshot-save", "-no-boot-anim"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| err!("The Android emulator failed to start: {e}"))?;
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if let Some(serial) = devices(adb)?.into_iter().find(|d| d.starts_with("emulator-")) {
            let booted = run(adb, Some(&serial), &["shell", "getprop", "sys.boot_completed"]).unwrap_or_default();
            if String::from_utf8_lossy(&booted).trim() == "1" {
                return Ok(serial);
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Err(err!("The emulator {avd} did not finish booting within {}s", timeout.as_secs()))
}

/// `input text` argument: spaces become `%s` and shell metacharacters are escaped. Android's `input text` takes
/// ASCII only; other characters are refused rather than typed wrong.
pub fn input_text_arg(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        match c {
            ' ' => out.push_str("%s"),
            '%' => out.push_str("\\%"),
            '\'' | '"' | '\\' | '`' | '$' | '&' | '|' | ';' | '<' | '>' | '(' | ')' | '*' | '~' | '#' | '?' | '[' | ']'
            | '{' | '}' | '!' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_ascii_graphic() => out.push(c),
            c => return Err(err!("Android's `input text` cannot type {c:?}: use ASCII text in fill values")),
        }
    }
    Ok(out)
}

/// The keycode `press` sends for a key name, or `None` for a single character typed as text.
pub fn keycode(key: &str) -> Option<u32> {
    Some(match key {
        "Enter" => 66,
        "Tab" => 61,
        "Backspace" => 67,
        "Delete" => 112,
        "Escape" => 111,
        "Back" => 4,
        "Home" => 3,
        "AppSwitch" => 187,
        "Space" | " " => 62,
        "ArrowUp" => 19,
        "ArrowDown" => 20,
        "ArrowLeft" => 21,
        "ArrowRight" => 22,
        "PageUp" => 92,
        "PageDown" => 93,
        "MoveHome" => 122,
        "End" => 123,
        "Search" => 84,
        "Menu" => 82,
        "VolumeUp" => 24,
        "VolumeDown" => 25,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_in_device_state_only() {
        let out = "* daemon started successfully\nList of devices attached\nemulator-5554\tdevice\nR58M\tunauthorized\n0A1B\tdevice product:x\n\n";
        assert_eq!(parse_devices(out), vec!["emulator-5554", "0A1B"]);
    }

    #[test]
    fn text_is_escaped_for_input() {
        assert_eq!(input_text_arg("a b's (1)").unwrap(), "a%sb\\'s%s\\(1\\)");
        assert_eq!(input_text_arg("50%").unwrap(), "50\\%");
        assert!(input_text_arg("café").is_err());
    }

    #[test]
    fn named_keys_have_keycodes() {
        assert_eq!(keycode("Back"), Some(4));
        assert_eq!(keycode("Enter"), Some(66));
        assert_eq!(keycode("a"), None);
    }
}
