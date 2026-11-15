//! The format's components in the text (docs/learn-explainer-native.md,
//! phase 3), as `browser.js` makes them: checklists whose ticks are kept
//! (and redraw the figures that read them), stopwatches kept across runs,
//! Copy buttons on code listings, and copy and download links.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui_kit::*;
use learn::explainer::doc::{self, Block, Code, Doc, FigureContent};
use serde_json::json;

use super::store;
use crate::learn::pane::LearnPane;

/// How long a Copy button or copy link reads "Copied".
pub const COPIED: Duration = Duration::from_millis(1200);

/// What a stopwatch's buttons do.
#[derive(Clone, Debug, PartialEq)]
pub enum Watch {
    Start,
    Lap(String),
    Stop,
    Reset,
}

/// Verification runs: downloads go here, without the save dialog.
static TEST_DOWNLOADS: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_test_downloads(dir: Option<PathBuf>) {
    *TEST_DOWNLOADS.lock().unwrap() = dir;
}

/// A code listing's text, as its `pre`'s `textContent`.
pub fn code_text(code: &Code) -> String {
    code.lines.iter().map(|line| doc::plain_text(line)).collect::<Vec<_>>().join("\n")
}

/// The code listing with that id, wherever it is (a folded one, a figure's).
pub fn find_code<'a>(doc: &'a Doc, id: &str) -> Option<&'a Code> {
    let mut found = None;
    doc.visit(&mut |b| {
        if found.is_some() {
            return;
        }
        match b {
            Block::Code(code) if code.id.as_deref() == Some(id) => found = Some(code),
            Block::Figure(figure) => {
                if let FigureContent::Code(code) = &figure.content
                    && code.id.as_deref() == Some(id)
                {
                    found = Some(code);
                }
            }
            _ => {}
        }
    });
    found
}

impl LearnPane {
    /// A checklist's item ticked or unticked: kept for the file, and every
    /// figure drawn again (`checked`), as the browser does.
    pub fn toggle_explainer_tick(&mut self, list: &str, item: usize, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let indices: Vec<usize> = {
            let mut ticks = state.ticks.borrow_mut();
            let Some(row) = ticks.get_mut(list) else { return };
            let Some(tick) = row.get_mut(item) else { return };
            *tick = !*tick;
            row.iter().enumerate().filter(|(_, t)| **t).map(|(i, _)| i).collect()
        };
        if let Some(vault) = self.vault.as_ref().filter(|_| !self.agent_view) {
            store::save(vault, &state.path, &format!("checklist:{list}"), json!(indices));
        }
        let n = state.loaded.as_ref().map_or(0, |l| l.figures.len());
        for place in 0..n {
            self.explainer_event(place, json!({ "k": "checked" }), cx);
        }
        cx.notify();
    }

    /// A stopwatch's button: the watch changed, kept, and its clock run.
    pub fn explainer_stopwatch(&mut self, key: &str, action: Watch, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let saved = {
            let mut watches = state.stopwatches.borrow_mut();
            let watch = watches.entry(key.to_owned()).or_default();
            match &action {
                Watch::Start => watch.start(),
                Watch::Lap(name) => watch.lap(name),
                Watch::Stop => watch.stop(),
                Watch::Reset => watch.reset(),
            }
            watch.clone()
        };
        if let Some(vault) = self.vault.as_ref().filter(|_| !self.agent_view) {
            store::save(vault, &state.path, key, serde_json::to_value(&saved).unwrap_or_default());
        }
        self.run_stopwatch_clock(cx);
        cx.notify();
    }

    /// While a stopwatch runs, its clock is drawn again twice a second (the browser's `setInterval(tick, 500)`).
    pub fn run_stopwatch_clock(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_mut() else { return };
        let running = state.stopwatches.borrow().values().any(|w| w.running());
        if !running {
            state.clock = None;
            return;
        }
        if state.clock.is_some() {
            return;
        }
        let path = state.path.clone();
        state.clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let going = this.update(cx, |this, cx| {
                    let Some(state) = this.explainer.as_ref().filter(|e| e.path == path) else { return false };
                    let running = state.stopwatches.borrow().values().any(|w| w.running());
                    cx.notify();
                    running
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Copies `text` and marks `key` (a Copy button, a copy link) "Copied" for a moment.
    pub fn explainer_copy(&mut self, text: String, key: String, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        crate::app_clipboard::write_text(text, cx);
        *state.copied.borrow_mut() = Some((key, Instant::now()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED + Duration::from_millis(20)).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// `<a data-copy href="#id">`: the `pre`'s text.
    pub fn explainer_copy_pre(&mut self, target: &str, key: &str, cx: &mut Context<Self>) {
        let text = self.explainer.as_ref().and_then(|e| e.loaded.as_ref()).and_then(|l| find_code(&l.doc, target).map(code_text));
        if let Some(text) = text {
            self.explainer_copy(text, key.to_owned(), cx);
        }
    }

    /// `<a download="file" href="#id">`: the `pre`'s text saved as the file,
    /// through the save dialog (in Downloads, by default).
    pub fn explainer_download(&mut self, file: &str, target: &str, cx: &mut Context<Self>) {
        let Some(text) = self.explainer.as_ref().and_then(|e| e.loaded.as_ref()).and_then(|l| find_code(&l.doc, target).map(code_text))
        else {
            return;
        };
        let name = if file.is_empty() { "file.txt".to_owned() } else { file.to_owned() };
        if let Some(dir) = TEST_DOWNLOADS.lock().unwrap().clone() {
            let _ = std::fs::create_dir_all(&dir);
            if let Err(error) = std::fs::write(dir.join(&name), &text) {
                ::log::warn!("learn: couldn't save {name}: {error}");
            }
            return;
        }
        let downloads = dirs_downloads();
        let chosen = cx.prompt_for_new_path(&downloads, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else { return };
            if let Err(error) = std::fs::write(&path, &text) {
                let message = format!("Couldn't save {}: {error}", path.display());
                let _ = this.update(cx, |this, cx| {
                    this.notice = Some((message, true));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Whether `key` was just copied.
    pub fn explainer_copied(&self, key: &str) -> bool {
        self.explainer.as_ref().is_some_and(|e| e.copied.borrow().as_ref().is_some_and(|(k, at)| k == key && at.elapsed() < COPIED))
    }
}

fn dirs_downloads() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).map(|h| h.join("Downloads")).filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir)
}
