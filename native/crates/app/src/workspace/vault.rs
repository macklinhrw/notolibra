//! Opening another vault, as the Electron app's `openVault` does
//! (`src/use-workspace.ts`): pending edits are saved first (`canLeave`), and
//! if any can't be, the switch stops with its message. Then everything kept
//! for the old vault is replaced (`openSnapshot`): the layout (the new
//! vault's saved one, or the default), and with it every pane's view (its
//! notes, their mention indexes and watches, the Files explorer with its
//! expansion, sort and file history, browser pages), the vault's settings
//! and theme (`crate::appearance`), and an open Settings dialog closes.
//! Work still running for the old vault stops or is dropped by generation
//! (`crate::vaults`).
//!
//! The Workspace views menu's Open vault…, Reveal vault in Finder and New
//! folder at vault root (`WorkspaceMenu` in `PaneHost.tsx`) come here.

use super::{PaneContent, PaneWorkspace, WorkspaceEvent};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// `canLeave`'s message.
pub const UNSAVED: &str = "Some edits could not be saved. Resolve the save error before switching vaults.";
/// A file operation is still running.
pub const BUSY: &str = "A file operation is still running. Wait for it to finish before switching vaults.";

/// What Reveal vault in Finder would have shown, in checks (which never
/// open Finder).
pub static REVEALED_FOR_CHECK: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

impl PaneWorkspace {
    /// The open vault's folder.
    pub fn vault(&self) -> &Path {
        &self.vault
    }

    /// For checks: the folder the next Open vault… chooses, in place of the
    /// system panel.
    pub fn set_vault_choice_for_check(&mut self, folder: PathBuf) {
        self.vault_choice = Some(folder);
    }

    /// Open vault…: saves pending edits, asks for a folder (the system
    /// panel, which can create one, as `showOpenDialog`'s `openDirectory`
    /// and `createDirectory` do), then opens it.
    pub fn choose_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(message) = self.can_leave(cx) {
            self.show_status(message, cx);
            return;
        }
        if let Some(folder) = self.vault_choice.take() {
            let _ = self.open_vault(folder, window, cx);
            return;
        }
        // Checks never show the panel.
        if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() {
            log::warn!("workspace: Open vault… needs a chosen folder in checks");
            return;
        }
        let chosen =
            cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let folder = match chosen.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| this.show_status(format!("Cannot show the folder chooser: {error:#}"), cx));
                    None
                }
                _ => None,
            };
            if let Some(folder) = folder {
                let _ = this.update_in(cx, |this, window, cx| this.open_vault(folder, window, cx));
            }
        })
        .detach();
    }

    /// Opens `folder` as the vault, after saving pending edits. An error
    /// (unsaved edits, an unreadable folder) shows and leaves the open vault
    /// as it was.
    pub fn open_vault(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.switch_to(&folder, window, cx);
        if let Err(message) = &result {
            self.show_status(message.clone(), cx);
        }
        result
    }

    /// `canLeave`: every note's pending edits saved, no file operation running.
    fn can_leave(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let busy = self.contents.values().any(|content| match content {
            PaneContent::Files(explorer) => explorer.read(cx).busy(),
            _ => false,
        });
        if busy {
            return Err(BUSY.into());
        }
        self.flush_notes(cx).map_err(|error| {
            log::warn!("workspace: switching vaults: {error}");
            UNSAVED.to_owned()
        })
    }

    fn switch_to(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        self.can_leave(cx)?;
        let root = crate::vaults::validate(folder)?;
        crate::vaults::remember(&root);
        if self.vault.canonicalize().is_ok_and(|current| current == root) {
            return Ok(());
        }
        let started = std::time::Instant::now();
        log::info!("workspace: opening vault {}", root.display());
        crate::vaults::advance();
        // The window's buttons come back before the workspace is replaced.
        self.end_zen(window, cx);
        self.finish_layout_editor(window, cx);
        crate::settings_dialog::close_in(window, cx);
        crate::appearance::switch_vault(&root, cx);
        let (layout_dir, url) = (self.layout_dir.clone(), self.default_url.clone());
        let next = PaneWorkspace::new(root, &layout_dir, &url, window, cx);
        let old = std::mem::replace(self, next);
        old.release(cx);
        if let Some(active) = self.active_pane() {
            self.focus_pane(&active, window, cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
        log::info!("workspace: vault open in {:.1} ms", started.elapsed().as_secs_f64() * 1000.);
        cx.emit(WorkspaceEvent::ActiveChanged);
        cx.notify();
        Ok(())
    }

    /// Lets go of the old vault's views, its hidden workspaces' too: browser
    /// pages close; the rest go with their last handle (their tasks with them).
    fn release(mut self, cx: &mut App) {
        self.release_hidden(cx);
        for content in self.contents.into_values() {
            match content {
                PaneContent::Browser(browser) => browser.update(cx, |browser, _| browser.close_page()),
                // Saved, to come back with the vault.
                PaneContent::Terminal(terminal) => terminal.update(cx, |terminal, _| terminal.suspend()),
                _ => {}
            }
        }
    }

    /// Reveal vault in Finder (`shell.showItemInFolder`).
    pub fn reveal_vault(&mut self, cx: &mut Context<Self>) {
        if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() {
            log::info!("workspace: would reveal {} in Finder", self.vault.display());
            REVEALED_FOR_CHECK.lock().unwrap().push(self.vault.clone());
            return;
        }
        if let Err(error) = std::process::Command::new("open").arg("-R").arg(&self.vault).spawn() {
            self.show_status(format!("Could not reveal the vault in Finder: {error}"), cx);
        }
    }

    /// New folder at vault root: Files, with its New folder form in the root.
    pub fn new_folder_at_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_files(window, cx);
        let explorer = match self.active_pane().and_then(|id| self.contents.get(&id)) {
            Some(PaneContent::Files(explorer)) => Some(explorer.clone()),
            _ => None,
        };
        if let Some(explorer) = explorer {
            explorer.update(cx, |explorer, cx| explorer.new_folder_at_root(window, cx));
        }
    }
}
