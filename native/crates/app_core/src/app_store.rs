//! The few settings kept outside the vault (the look's blur, audio levels):
//! rows of the app's SQLite store (`browser_data::shared`,
//! `browser-data.sqlite`), which the browser applet opens at launch and
//! connects here ([`set_backend`]), so `app_core` needn't depend on
//! `browser_data`. Until it does (unit tests), a map in memory stands in, as
//! the store's own in-memory stand-in did.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Where the settings are kept.
pub trait Backend: Send + Sync + 'static {
    fn setting(&self, key: &str) -> Result<Option<String>, String>;
    fn set_setting(&self, key: &str, value: &str) -> Result<(), String>;
}

static BACKEND: OnceLock<&'static dyn Backend> = OnceLock::new();

/// The store, once open (the browser applet's `browsing::init`, at launch).
pub fn set_backend(backend: &'static dyn Backend) {
    let _ = BACKEND.set(backend);
}

/// The settings, as [`store`] gives them.
pub struct Settings(());

/// The settings kept outside the vault.
pub fn store() -> Settings {
    Settings(())
}

fn memory() -> &'static Mutex<HashMap<String, String>> {
    static MEMORY: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    MEMORY.get_or_init(Default::default)
}

impl Settings {
    pub fn setting(&self, key: &str) -> Result<Option<String>, String> {
        match BACKEND.get() {
            Some(backend) => backend.setting(key),
            None => Ok(memory().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(key).cloned()),
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        match BACKEND.get() {
            Some(backend) => backend.set_setting(key, value),
            None => {
                memory().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key.to_owned(), value.to_owned());
                Ok(())
            }
        }
    }
}
