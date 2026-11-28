//! Native apps as a Platform (ADR 0013): opening the device and getting the app onto it.

use std::path::Path;
use std::time::Duration;

use d2d_android::adb::{Adb, find_adb, pick_device};
use d2d_android::{AndroidDriver, DriverOptions};
use d2d_types::device::{AppConfig, Platform};
use d2d_types::util::{Cancel, Log};
use d2d_types::{Result, err};

/// How long a cold emulator may take to boot.
const BOOT_TIMEOUT: Duration = Duration::from_secs(180);

/// A driver for the Android device `app` names (or the only one connected, or its emulator, booted).
pub fn android_driver(app: &AppConfig, cancel: &Cancel) -> Result<AndroidDriver> {
    if app.platform != Platform::Android {
        return Err(err!("app.platform is {}, not android", app.platform.name()));
    }
    let bin = find_adb()?;
    let serial = pick_device(&bin, app.serial.as_deref(), app.emulator.as_deref(), BOOT_TIMEOUT)?;
    let mut o = DriverOptions::new(app.clone());
    o.cancel = cancel.clone();
    AndroidDriver::new(Box::new(Adb { bin, serial }), o)
}

/// Once per run, before filming: build and install the app, and clean the status bar.
pub fn prepare_android(app: &AppConfig, repo: &Path, log: &Log, cancel: &Cancel) -> Result<()> {
    let d = android_driver(app, cancel)?;
    d.install(repo, log)?;
    d.demo_mode(true);
    Ok(())
}
