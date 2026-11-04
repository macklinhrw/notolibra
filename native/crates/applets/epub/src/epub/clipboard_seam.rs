//! The reader's clipboard writes, held back in a verification run
//! (`crate::checks::epub`), which reads them from here instead.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static TESTING: AtomicBool = AtomicBool::new(false);
static CLIPBOARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_testing() {
    TESTING.store(true, Ordering::Release);
}

pub fn clipboard_allowed() -> bool {
    !TESTING.load(Ordering::Acquire)
}

pub fn record_clipboard(text: String) {
    CLIPBOARD.lock().unwrap().push(text);
}

pub fn clipboard() -> Vec<String> {
    CLIPBOARD.lock().unwrap().clone()
}

