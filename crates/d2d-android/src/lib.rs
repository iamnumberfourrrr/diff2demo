//! Android apps as a Platform (ADR 0013). Everything goes through `adb`: the screen's accessibility hierarchy
//! comes from `uiautomator dump`, input from `input tap|swipe|text|keyevent`, video from `screenrecord`.
//! Nothing runs on the device that Android does not ship.

pub mod adb;
pub mod capture;
pub mod driver;
pub mod hierarchy;
pub mod select;

pub use adb::{Adb, Shell};
pub use capture::{Overlay, ScreenRecord};
pub use driver::{AndroidDriver, DriverOptions};
pub use hierarchy::{Hierarchy, Node};
