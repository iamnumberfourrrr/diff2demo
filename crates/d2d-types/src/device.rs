//! What a Demo is filmed on (ADR 0013): the Platform, the phone presets of mobile web, and the app config of
//! native Platforms.

use serde::{Deserialize, Serialize};

use crate::config::Viewport;

/// What a Plan is filmed on. A Plan without one is `web`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// A page in Chrome, optionally emulating a phone (`device` in the config).
    #[default]
    Web,
    /// An Android app on an emulator or a USB device, driven over `adb`.
    Android,
    /// An iOS app on a Simulator, driven over `simctl` and WebDriverAgent (macOS only).
    Ios,
}

pub const PLATFORMS: [&str; 3] = ["web", "android", "ios"];

impl Platform {
    pub fn name(self) -> &'static str {
        match self {
            Platform::Web => "web",
            Platform::Android => "android",
            Platform::Ios => "ios",
        }
    }

    pub fn parse(s: &str) -> Option<Platform> {
        match s {
            "web" => Some(Platform::Web),
            "android" => Some(Platform::Android),
            "ios" => Some(Platform::Ios),
            _ => None,
        }
    }

    /// An app on a touch screen, not a browser page.
    pub fn is_native(self) -> bool {
        !matches!(self, Platform::Web)
    }

    /// Actions that mean nothing on this Platform, refused when a Plan is validated.
    pub fn refused_actions(self) -> &'static [&'static str] {
        match self {
            Platform::Web => &[],
            Platform::Android | Platform::Ios => &["hover", "select"],
        }
    }
}

/// A phone or tablet a web page is shown on: Chrome's mobile emulation (viewport, pixel ratio, touch, user agent).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DevicePreset {
    pub name: &'static str,
    pub viewport: Viewport,
    pub device_scale_factor: f64,
    pub user_agent: &'static str,
}

const IOS_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPAD_UA: &str = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const ANDROID_UA: &str = "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";
const GALAXY_UA: &str = "Mozilla/5.0 (Linux; Android 14; SM-S921B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";

/// The phones `device` may name. Sizes are CSS px in portrait.
pub const DEVICE_PRESETS: [DevicePreset; 6] = [
    DevicePreset {
        name: "iphone-16",
        viewport: Viewport {
            width: 393,
            height: 852,
        },
        device_scale_factor: 3.0,
        user_agent: IOS_UA,
    },
    DevicePreset {
        name: "iphone-16-pro-max",
        viewport: Viewport {
            width: 440,
            height: 956,
        },
        device_scale_factor: 3.0,
        user_agent: IOS_UA,
    },
    DevicePreset {
        name: "iphone-se",
        viewport: Viewport {
            width: 375,
            height: 667,
        },
        device_scale_factor: 2.0,
        user_agent: IOS_UA,
    },
    DevicePreset {
        name: "pixel-8",
        viewport: Viewport {
            width: 412,
            height: 915,
        },
        device_scale_factor: 2.625,
        user_agent: ANDROID_UA,
    },
    DevicePreset {
        name: "galaxy-s24",
        viewport: Viewport {
            width: 384,
            height: 832,
        },
        device_scale_factor: 3.0,
        user_agent: GALAXY_UA,
    },
    DevicePreset {
        name: "ipad-mini",
        viewport: Viewport {
            width: 744,
            height: 1133,
        },
        device_scale_factor: 2.0,
        user_agent: IPAD_UA,
    },
];

/// The preset called `name` (case and spaces ignored: "iPhone 16" finds `iphone-16`).
pub fn device_preset(name: &str) -> Option<DevicePreset> {
    let key: String = name
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    DEVICE_PRESETS.iter().copied().find(|d| d.name == key)
}

/// Every preset name, for help and error messages.
pub fn device_names() -> String {
    DEVICE_PRESETS
        .iter()
        .map(|d| d.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The app a native Platform films (`app` in the config). Paths are relative to the repo root.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub platform: Platform,
    /// Android package name or iOS bundle id: `com.example.app`.
    pub id: String,
    /// Command that builds the app from the repo root, run before installing: `./gradlew assembleDebug`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub build: Option<String>,
    /// The built app to install: an `.apk` (Android) or a Simulator `.app` (iOS). Absent: already installed.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub path: Option<String>,
    /// Android: the activity to launch (`.MainActivity`). Absent: the package's launcher activity.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub activity: Option<String>,
    /// Android: the emulator (AVD name) to boot when no device is connected. iOS: the Simulator device name.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub emulator: Option<String>,
    /// Android: the `adb` serial of the device to use. iOS: a Simulator UDID. Absent: the only one running.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub serial: Option<String>,
    /// URL scheme for `goto` deep links (`myapp` makes `goto /orders` open `myapp://orders`).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub scheme: Option<String>,
}

impl AppConfig {
    /// The URL `goto` opens for `path`: a full URL as is, else `<scheme>://<path without leading slash>`.
    pub fn deep_link(&self, path: &str) -> Option<String> {
        if path.contains("://") {
            return Some(path.to_string());
        }
        let scheme = self.scheme.as_deref()?;
        Some(format!("{scheme}://{}", path.trim_start_matches('/')))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_found_by_loose_name() {
        assert_eq!(device_preset("iPhone 16").unwrap().viewport.width, 393);
        assert_eq!(device_preset("pixel-8").unwrap().device_scale_factor, 2.625);
        assert!(device_preset("nokia-3310").is_none());
    }

    #[test]
    fn platform_json_is_lowercase() {
        assert_eq!(
            serde_json::to_string(&Platform::Android).unwrap(),
            "\"android\""
        );
        assert_eq!(
            serde_json::from_str::<Platform>("\"ios\"").unwrap(),
            Platform::Ios
        );
    }

    #[test]
    fn deep_links_use_the_scheme() {
        let app = AppConfig {
            scheme: Some("shop".into()),
            ..AppConfig::default()
        };
        assert_eq!(
            app.deep_link("/orders/7").as_deref(),
            Some("shop://orders/7")
        );
        assert_eq!(
            app.deep_link("https://x.dev/a").as_deref(),
            Some("https://x.dev/a")
        );
        assert_eq!(AppConfig::default().deep_link("/a"), None);
    }
}
