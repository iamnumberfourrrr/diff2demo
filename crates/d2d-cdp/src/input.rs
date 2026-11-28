//! Mouse and keyboard input for a `Page`, sent as `Input.dispatchMouseEvent` / `Input.dispatchKeyEvent`.
//!
//! Chromium takes each event with the state of the buttons and modifiers at that moment, so the page keeps that
//! state: a drag is a press, moves with the button held, then a release, and a Shift-click carries Shift on both
//! the press and the release. Callers never pass modifier bits themselves.

use std::time::Duration;

use d2d_types::plan::ClickModifier;
use d2d_types::{Result, err};
use serde_json::{Value, json};

use crate::keys::{self, KeyInfo};
use crate::page::Page;

/// A mouse button, as `Input.dispatchMouseEvent` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

impl MouseButton {
    fn name(self) -> &'static str {
        match self {
            MouseButton::Left => "left",
            MouseButton::Middle => "middle",
            MouseButton::Right => "right",
        }
    }

    /// Bit in the `buttons` mask (Left 1, Right 2, Middle 4).
    fn mask(self) -> u32 {
        match self {
            MouseButton::Left => 1,
            MouseButton::Right => 2,
            MouseButton::Middle => 4,
        }
    }
}

/// What the page has held down: the last pointer position, the buttons and the modifier bits.
#[derive(Default)]
pub(crate) struct Input {
    x: f64,
    y: f64,
    buttons: u32,
    modifiers: u32,
    /// A phone (mobile web): presses become touches, and a move with nothing held sends nothing.
    pub(crate) touch: bool,
}

/// The modifier key a `press` combination names. `ControlOrMeta` resolves per platform (see `keys`).
fn modifier_name(name: &str) -> Result<&'static str> {
    match name {
        "ControlOrMeta" => Ok(keys::click_modifier_key(ClickModifier::ControlOrMeta)),
        "Alt" => Ok("Alt"),
        "Control" => Ok("Control"),
        "Meta" => Ok("Meta"),
        "Shift" => Ok("Shift"),
        _ => Err(err!("Unknown modifier: \"{name}\"")),
    }
}

/// The key a combination names last (`Enter`, `a`) and the modifiers before it (`Shift+Tab`, `ControlOrMeta+a`).
/// `+` alone is the key `+`; `Control++` holds Control and presses `+`.
fn split_combo(combo: &str) -> (Vec<&str>, &str) {
    if let Some(rest) = combo.strip_suffix("++") {
        return (rest.split('+').filter(|s| !s.is_empty()).collect(), "+");
    }
    if combo == "+" {
        return (vec![], "+");
    }
    match combo.rsplit_once('+') {
        Some((mods, key)) => (mods.split('+').filter(|s| !s.is_empty()).collect(), key),
        None => (vec![], combo),
    }
}

impl Page {
    /// Moves the pointer to (`x`, `y`) in top-page CSS px. A button held down is held during the move (a drag).
    pub fn mouse_move(&self, x: f64, y: f64) -> Result<()> {
        let (button, buttons, modifiers) = {
            let mut s = self.input.borrow_mut();
            s.x = x;
            s.y = y;
            (held_name(s.buttons), s.buttons, s.modifiers)
        };
        if self.input.borrow().touch {
            return if buttons == 0 { Ok(()) } else { self.dispatch_touch("touchMove", Some((x, y)), modifiers) };
        }
        self.dispatch_mouse("mouseMoved", x, y, button, buttons, 0, modifiers)
    }

    /// Presses `button` at the last pointer position. `click_count` is 2 for the second press of a double-click:
    /// the page sees `dblclick` only when the count says so.
    pub fn mouse_down(&self, button: MouseButton, click_count: u32) -> Result<()> {
        let (x, y, buttons, modifiers) = {
            let mut s = self.input.borrow_mut();
            s.buttons |= button.mask();
            (s.x, s.y, s.buttons, s.modifiers)
        };
        if self.input.borrow().touch {
            return self.dispatch_touch("touchStart", Some((x, y)), modifiers);
        }
        self.dispatch_mouse("mousePressed", x, y, button.name(), buttons, click_count, modifiers)
    }

    /// Releases `button` at the last pointer position.
    pub fn mouse_up(&self, button: MouseButton, click_count: u32) -> Result<()> {
        let (x, y, buttons, modifiers) = {
            let mut s = self.input.borrow_mut();
            s.buttons &= !button.mask();
            (s.x, s.y, s.buttons, s.modifiers)
        };
        if self.input.borrow().touch {
            return self.dispatch_touch("touchEnd", None, modifiers);
        }
        self.dispatch_mouse("mouseReleased", x, y, button.name(), buttons, click_count, modifiers)
    }

    /// Scrolls the page by (`dx`, `dy`) CSS px at the last pointer position, as a wheel does.
    pub fn wheel(&self, dx: f64, dy: f64) -> Result<()> {
        let (x, y, modifiers) = {
            let s = self.input.borrow();
            (s.x, s.y, s.modifiers)
        };
        self.session.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy, "modifiers": modifiers}),
        )?;
        Ok(())
    }

    /// Holds a key down (`Shift`, `Enter`, `a`, …). A modifier stays held for later events until `key_up`.
    pub fn key_down(&self, name: &str) -> Result<()> {
        let info = keys::key_info(name)?;
        let bit = keys::modifier_bit(name);
        let modifiers = {
            let mut s = self.input.borrow_mut();
            s.modifiers |= bit;
            s.modifiers
        };
        // With Control or Meta held, Chromium does not insert the character, so no text goes with the event.
        let text = if modifiers & 6 != 0 { None } else { info.text.clone() };
        self.dispatch_key("keyDown", &info, text, modifiers)
    }

    /// Releases a key held with `key_down`. The event carries the modifiers as they are after the release.
    pub fn key_up(&self, name: &str) -> Result<()> {
        let info = keys::key_info(name)?;
        let bit = keys::modifier_bit(name);
        let modifiers = {
            let mut s = self.input.borrow_mut();
            s.modifiers &= !bit;
            s.modifiers
        };
        self.dispatch_key("keyUp", &info, None, modifiers)
    }

    /// Presses a key or combination: `Enter`, `Shift+Tab`, `ControlOrMeta+a`. The modifiers go down first and come
    /// up last, in reverse order.
    pub fn press(&self, combo: &str) -> Result<()> {
        let (mods, key) = split_combo(combo);
        let mods: Vec<&str> = mods.into_iter().map(modifier_name).collect::<Result<_>>()?;
        for m in &mods {
            self.key_down(m)?;
        }
        self.key_down(key)?;
        self.key_up(key)?;
        for m in mods.iter().rev() {
            self.key_up(m)?;
        }
        Ok(())
    }

    /// Types `text` one character at a time, `delay` between characters (zero for no pause).
    pub fn type_text(&self, text: &str, delay: Duration) -> Result<()> {
        for c in text.chars() {
            self.type_char(c)?;
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
        }
        Ok(())
    }

    /// Types one character as a key press (keyDown with its text, then keyUp).
    pub fn type_char(&self, c: char) -> Result<()> {
        let info = keys::char_key(c);
        let modifiers = self.input.borrow().modifiers;
        let text = if modifiers & 6 != 0 { None } else { info.text.clone() };
        self.dispatch_key("keyDown", &info, text, modifiers)?;
        self.dispatch_key("keyUp", &info, None, modifiers)
    }

    /// Inserts `text` into the focused element without key events (no keydown per character).
    pub fn insert_text(&self, text: &str) -> Result<()> {
        self.session.call("Input.insertText", json!({"text": text}))?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_mouse(
        &self,
        kind: &str,
        x: f64,
        y: f64,
        button: &str,
        buttons: u32,
        click_count: u32,
        modifiers: u32,
    ) -> Result<()> {
        let mut params: Value = json!({
            "type": kind, "x": x, "y": y, "button": button, "buttons": buttons, "modifiers": modifiers,
        });
        if click_count > 0 {
            params["clickCount"] = json!(click_count);
        }
        self.session.call("Input.dispatchMouseEvent", params)?;
        Ok(())
    }

    /// One finger: down or moved at `at`, or lifted (`None`). Chromium turns a short down-up into a tap and a click.
    fn dispatch_touch(&self, kind: &str, at: Option<(f64, f64)>, modifiers: u32) -> Result<()> {
        let points = match at {
            Some((x, y)) => json!([{"x": x, "y": y, "radiusX": 4, "radiusY": 4, "force": 1, "id": 0}]),
            None => json!([]),
        };
        self.session.call("Input.dispatchTouchEvent", json!({"type": kind, "touchPoints": points, "modifiers": modifiers}))?;
        Ok(())
    }

    fn dispatch_key(&self, kind: &str, info: &KeyInfo, text: Option<String>, modifiers: u32) -> Result<()> {
        let mut params = json!({
            "type": kind, "key": info.key, "code": info.code,
            "windowsVirtualKeyCode": info.vk, "nativeVirtualKeyCode": info.vk, "modifiers": modifiers,
        });
        if let Some(t) = text {
            params["text"] = json!(t);
            params["unmodifiedText"] = json!(t);
        } else if kind == "keyDown" {
            params["type"] = json!("rawKeyDown");
        }
        self.session.call("Input.dispatchKeyEvent", params)?;
        Ok(())
    }
}

/// The button a move carries: the first one held, or none.
fn held_name(buttons: u32) -> &'static str {
    if buttons & 1 != 0 {
        "left"
    } else if buttons & 2 != 0 {
        "right"
    } else if buttons & 4 != 0 {
        "middle"
    } else {
        "none"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_combinations() {
        assert_eq!(split_combo("Enter"), (vec![], "Enter"));
        assert_eq!(split_combo("Shift+Tab"), (vec!["Shift"], "Tab"));
        assert_eq!(split_combo("ControlOrMeta+Shift+a"), (vec!["ControlOrMeta", "Shift"], "a"));
        assert_eq!(split_combo("+"), (vec![], "+"));
        assert_eq!(split_combo("Control++"), (vec!["Control"], "+"));
    }

    #[test]
    fn modifier_names() {
        assert!(modifier_name("Shift").is_ok());
        assert!(modifier_name("Enter").is_err());
        assert_eq!(held_name(0), "none");
        assert_eq!(held_name(1), "left");
    }
}
