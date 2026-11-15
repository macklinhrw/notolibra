//! Terminals in the workspace (`crate::terminal`): the `terminal` pane kind,
//! opened as the Electron app's `openTool('terminal')` opens one
//! (`src/workspace/docking.ts`): in place of a launcher (which is how to
//! open more than one), else below the documents like T3 Code's terminal
//! drawer, or beside another terminal from its context menu. Each has a
//! `terminalId` and a label (Terminal, Terminal 2, …) in its state. A
//! terminal's shell ends when its tab closes, because its view goes; its
//! saved history ([`crate::terminal::saved`], named by the `terminalId`)
//! goes with it, even when the view was never built.

use super::{PaneContent, PaneWorkspace};
use crate::terminal::{TerminalPane, TerminalPaneEvent};
use gpui_kit::*;
use pane_layout::geometry::Edge;
use pane_layout::layout::PaneDescriptor;
use serde_json::{Map, Value};

impl PaneWorkspace {
    /// `terminalState`: a new shell id and the first free label.
    pub(super) fn terminal_state(&self) -> Map<String, Value> {
        let taken: std::collections::HashSet<String> = self
            .layout
            .panels
            .values()
            .filter(|p| p.kind == "terminal")
            .filter_map(|p| p.state.get("label").and_then(Value::as_str).map(str::to_owned))
            .collect();
        let mut number = 1;
        while taken.contains(&if number == 1 { "Terminal".to_owned() } else { format!("Terminal {number}") }) {
            number += 1;
        }
        let mut state = Map::new();
        state.insert("terminalId".into(), Value::String(super::uuid()));
        state.insert("label".into(), Value::String(if number == 1 { "Terminal".into() } else { format!("Terminal {number}") }));
        state
    }

    pub(super) fn mount_terminal(&mut self, id: &str, _window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        if !self.layout.panels.contains_key(id) {
            return (PaneContent::Unavailable, Vec::new());
        }
        let state = self.layout.panels[id].state.clone();
        // A terminal a chat opened starts in the folder it asked for (`open_terminal`).
        let start = state
            .get(crate::app_tools::terminal::CWD_KEY)
            .and_then(Value::as_str)
            .map(std::path::PathBuf::from)
            .filter(|cwd| cwd.is_dir())
            .unwrap_or_else(|| self.vault.clone());
        let terminal_id = state.get("terminalId").and_then(Value::as_str).map(str::to_owned);
        let terminal = cx.new(|cx| TerminalPane::new(start, terminal_id, cx));
        // Which chat may act in it (`app_tools::tab_control`), and why it opened it.
        let because = state.get(crate::app_tools::terminal::BECAUSE_KEY).and_then(Value::as_str).map(str::to_owned);
        terminal.update(cx, |terminal, _| terminal.because = because);
        let control = self.watch_tab_control(&terminal, &state, cx);
        let pane_id = id.to_owned();
        let subscription = cx.subscribe_in(&terminal, _window, move |this, _, event: &TerminalPaneEvent, window, cx| match event {
            // A web link opens in the app's browser, as a note's do (a new
            // tab beside the most recent page; Macklin, October 21, 2026: "i
            // want it to always open in the app browser applet"). Electron's
            // terminal used the system's browser.
            TerminalPaneEvent::OpenUrl(url) => {
                this.open_web(url, browser_data::Transition::Link, Some(&pane_id), window, cx);
            }
            TerminalPaneEvent::NewTerminal => {
                this.new_terminal(Some(&pane_id), window, cx);
            }
            // The header's Vim badge follows terminal-normal.
            TerminalPaneEvent::VimMode => cx.notify(),
        });
        (PaneContent::Terminal(terminal), vec![subscription, control])
    }

    /// The Terminal applet: in place of the launcher it was chosen in, else
    /// below the documents (the active terminal shows if there is one).
    pub fn open_terminal(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let state = self.terminal_state();
        if let Some(launcher) = from.filter(|id| self.pane(id).is_some_and(|p| p.kind == "launcher")).map(str::to_owned) {
            let mut pane = PaneDescriptor::new("terminal");
            pane.state = state;
            self.replace_pane(&launcher, pane, window, cx);
            return Some(launcher);
        }
        if let Some(existing) = self.ordered_panes().into_iter().find(|id| self.pane(id).is_some_and(|p| p.kind == "terminal")) {
            if let Some(group) = self.layout.group_of(&existing).map(|g| g.id.clone()) {
                self.show_group(&group, cx);
            }
            self.activate(&existing, true, window, cx);
            return Some(existing);
        }
        self.maximized = None;
        let origin = self.document_group(from).or_else(|| self.active_group());
        let mut pane = PaneDescriptor::new("terminal");
        pane.state = state;
        let id = self.add(pane, origin.as_deref(), origin.as_ref().map(|_| Edge::Bottom), false, window, cx);
        let group = self.layout.group_of(&id).map(|g| g.id.clone());
        self.record_split(group, origin.as_deref());
        self.focus_pane(&id, window, cx);
        self.persist();
        Some(id)
    }

    /// "New terminal": another terminal as a tab beside `from`.
    pub fn new_terminal(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> String {
        self.new_terminal_in(from, None, window, cx)
    }

    /// [`Self::new_terminal`], its shell starting in `folder` (the vault's
    /// when `None`): the Code pane's terminal button, in the file's folder.
    pub fn new_terminal_in(
        &mut self,
        from: Option<&str>,
        folder: Option<&std::path::Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let group = from.and_then(|id| self.layout.group_of(id)).map(|g| g.id.clone()).or_else(|| self.active_group());
        let mut pane = PaneDescriptor::new("terminal");
        pane.state = self.terminal_state();
        if let Some(folder) = folder {
            pane.state.insert(crate::app_tools::terminal::CWD_KEY.into(), Value::String(folder.to_string_lossy().into_owned()));
        }
        let id = self.add(pane, group.as_deref(), None, false, window, cx);
        self.focus_pane(&id, window, cx);
        self.persist();
        id
    }

    /// A closing tab's saved terminal history, if it is a terminal: its
    /// view, if built, forgets it too ([`TerminalPane::shutdown`]), but a
    /// tab hidden since launch has none.
    pub(super) fn forget_terminal(&self, id: &str) {
        if let Some(pane) = self.layout.panels.get(id).filter(|p| p.kind == "terminal")
            && let Some(terminal) = pane.state.get("terminalId").and_then(Value::as_str)
        {
            crate::terminal::saved::forget(terminal);
        }
    }

    pub fn terminal(&self, id: &str) -> Option<Entity<TerminalPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Terminal(terminal)) => Some(terminal.clone()),
            _ => None,
        }
    }
}
