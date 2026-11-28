//! A boolean kept in localStorage. Port of lib/stored.ts (useStoredFlag).

use crate::dom;
use crate::rt::Signal;

/// `initial` applies until the user first sets the flag, so a later change to the default does not
/// override a choice the user already made.
#[derive(Clone)]
pub struct Flag {
    key: &'static str,
    value: Signal<bool>,
}

impl Flag {
    pub fn new(key: &'static str, initial: impl FnOnce() -> bool) -> Flag {
        let value = match dom::storage_get(key) {
            None => initial(),
            Some(saved) => saved == "true",
        };
        Flag { key, value: Signal::new(value) }
    }

    /// Reading inside an effect subscribes to changes.
    pub fn get(&self) -> bool {
        self.value.get()
    }

    pub fn set(&self, next: bool) {
        self.value.set(next);
        dom::storage_set(self.key, if next { "true" } else { "false" });
    }
}
