//! Code files in the workspace (`crate::code`): the `code` pane kind, opened
//! as the Electron app's `openNote` opens one (`kind === 'code'`,
//! `src/workspace/docking.ts`) from Files, links and history, with the tab
//! and preview rules of notes; the start page (`openCodeStart`); and the
//! `openCodeInApplet` setting, which sends code files to the system's apps
//! instead.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::code::{CodePane, CodePaneEvent};
use gpui_kit::*;
use pane_layout::geometry::Edge;
use pane_layout::layout::PaneDescriptor;
use serde_json::{Map, Value};

/// A `location` request: where to put the cursor once, with a serial so the
/// same place asked twice still moves there.
fn location(line: usize, character: usize) -> Value {
    let mut location = Map::new();
    location.insert("line".into(), Value::from(line));
    location.insert("character".into(), Value::from(character));
    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_millis() as f64);
    location.insert("serial".into(), Value::from(serial));
    Value::Object(location)
}

fn location_of(state: &Map<String, Value>) -> Option<(usize, usize)> {
    let location = state.get("location")?;
    Some((location.get("line")?.as_u64()? as usize, location.get("character")?.as_u64()? as usize))
}

impl PaneWorkspace {
    /// A Code pane's view: the file in its descriptor, or the start page.
    pub(super) fn mount_code(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let Some(descriptor) = self.layout.panels.get(id).cloned() else { return (PaneContent::Unavailable, Vec::new()) };
        let path = descriptor.resource.clone().filter(|r| !r.is_empty());
        if let Some(path) = &path
            && !self.vault.join(path).is_file()
        {
            return (PaneContent::Missing, Vec::new());
        }
        let vault = self.vault.clone();
        // A tab opened by Learn's Open in Code has language features off.
        let language = descriptor.state.get("language").and_then(Value::as_bool).unwrap_or(true);
        let code = cx.new(|cx| CodePane::new(vault, path, language, window, cx));
        // Code home from a file's tab: open at that file's folder.
        if let Some(file) = descriptor.state.get("reveal").and_then(Value::as_str)
            && let Some(start) = code.read(cx).start()
        {
            let file = file.to_owned();
            start.update(cx, |start, cx| start.reveal(file, cx));
            if let Some(pane) = self.layout.panels.get_mut(id) {
                pane.state.remove("reveal");
            }
        }
        if let Some((line, character)) = location_of(&descriptor.state) {
            code.update(cx, |code, cx| code.reveal(line, character, window, cx));
            if let Some(pane) = self.layout.panels.get_mut(id) {
                pane.state.remove("location");
            }
        }
        let pane_id = id.to_owned();
        let mut subscriptions = vec![cx.subscribe_in(&code, window, move |this, _, event: &CodePaneEvent, window, cx| match event {
            CodePaneEvent::OpenFile { path, location } => {
                let absolute = this.vault.join(path);
                let options = LinkOptions { keep: true, ..Default::default() };
                // A file Code opens of a type it doesn't list (a new
                // `Cargo.toml`) stays in Code as plain text; notes, PDFs and
                // books still open as their type opens.
                let lower = path.to_ascii_lowercase();
                let other = !code_model::is_code_path(path)
                    && !vault_ops::paths::is_markdown(path)
                    && !lower.ends_with(".pdf")
                    && !lower.ends_with(".epub");
                let opened = if other {
                    this.open_code(path, Some(&pane_id), options, false, window, cx)
                } else {
                    this.open_note(&absolute, Some(&pane_id), options, None, false, window, cx)
                };
                if let Some(opened) = opened
                    && let Some((line, character)) = location
                {
                    this.reveal_code(&opened, *line, *character, window, cx);
                }
            }
            CodePaneEvent::Notice(text) => this.show_status(text.clone(), cx),
            CodePaneEvent::OpenSettings => crate::settings_dialog::open_at(crate::settings_dialog::Category::Code, cx),
            CodePaneEvent::Used => this.keep(&pane_id, cx),
            CodePaneEvent::OpenTerminal(folder) => {
                this.new_terminal_in(Some(&pane_id), Some(folder), window, cx);
            }
            CodePaneEvent::OpenWeb(url) => this.open_web(url, browser_data::Transition::Link, Some(&pane_id), window, cx),
            CodePaneEvent::OpenHome => this.code_home_in(&pane_id, window, cx),
        })];
        // The tab's unsaved dot follows the file.
        let pane_id = id.to_owned();
        let last = std::rc::Rc::new(std::cell::Cell::new(false));
        let workspace = cx.entity().downgrade();
        subscriptions.push(App::observe(cx, &code, move |code, cx| {
            let dirty = code.read(cx).dirty(cx);
            if dirty != last.get() {
                last.set(dirty);
                let _ = workspace.update(cx, |this, cx| this.refresh_title(&pane_id, cx));
            }
        }));
        (PaneContent::Code(code), subscriptions)
    }

    /// The Code view of a pane, if it is one.
    pub fn code(&self, id: &str) -> Option<Entity<CodePane>> {
        match self.contents.get(id) {
            Some(PaneContent::Code(code)) => Some(code.clone()),
            _ => None,
        }
    }

    /// A note pane's view, for verification runs.
    pub fn note(&self, id: &str) -> Option<Entity<crate::note_pane::NotePane>> {
        match self.contents.get(id) {
            Some(PaneContent::Note(note)) => Some(note.clone()),
            _ => None,
        }
    }

    /// Maximizes (or restores) the active pane's group, for verification runs.
    pub fn maximize_active(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.active_group() else { return };
        if (self.maximized.as_deref() == Some(group.as_str())) != on {
            self.toggle_maximize(&group, window, cx);
        }
    }

    /// Puts a Code pane's cursor at a line and UTF-16 character, now if it
    /// is mounted, else when it mounts.
    pub fn reveal_code(&mut self, id: &str, line: usize, character: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.code(id) {
            Some(code) => code.update(cx, |code, cx| code.reveal(line, character, window, cx)),
            None => {
                if let Some(pane) = self.layout.panels.get_mut(id) {
                    pane.state.insert("location".into(), location(line, character));
                }
            }
        }
    }

    /// A code file a link or Files opened: in the Code applet, or with
    /// `openCodeInApplet` off in the system's app (a shell script is only
    /// revealed in Finder, since opening one could run it).
    pub(super) fn open_code_file(
        &mut self,
        relative: &str,
        from: Option<&str>,
        options: LinkOptions,
        traversing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !crate::appearance::settings(cx).open_code_in_applet {
            let reveal = code_model::language_of(relative).is_some_and(|l| l.id == "bash");
            crate::code::service::open_with_system(&self.vault.join(relative), reveal);
            return None;
        }
        self.open_code(relative, from, options, traversing, window, cx)
    }

    /// `openNote` for a code file: the origin's group reuses its view of the
    /// file, else a new tab's launcher, the start page or the group's clean
    /// preview turns into it, else a new tab.
    pub fn open_code(
        &mut self,
        relative: &str,
        from: Option<&str>,
        options: LinkOptions,
        traversing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.open_code_as(relative, from, options, traversing, true, window, cx)
    }

    /// [`Self::open_code`], with `language` off for Learn's Open in Code: a
    /// new tab (kept so across restarts) whose editor shows no completion,
    /// problems or other language features. It never reuses a tab that has
    /// them, and other Code tabs keep them.
    #[allow(clippy::too_many_arguments)]
    pub fn open_code_as(
        &mut self,
        relative: &str,
        from: Option<&str>,
        options: LinkOptions,
        traversing: bool,
        language: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let keep = options.keep || options.side;
        let group = self.document_group(from);
        if !options.background
            && let Some(group) = &group
            && self.hidden_by_maximize(group)
        {
            self.maximized = None;
        }
        let views = group.as_deref().and_then(|g| self.layout.group(g)).map(|g| g.views.clone()).unwrap_or_default();
        let has_language = |p: &PaneDescriptor| p.state.get("language").and_then(Value::as_bool).unwrap_or(true);
        let existing = (!options.side)
            .then(|| {
                views
                    .iter()
                    .find(|id| {
                        self.layout
                            .panels
                            .get(*id)
                            .is_some_and(|p| p.kind == "code" && p.resource.as_deref() == Some(relative) && has_language(p) == language)
                    })
                    .cloned()
            })
            .flatten();
        if let Some(existing) = existing {
            if keep {
                self.keep(&existing, cx);
            }
            if !options.background {
                if let Some(group) = &group {
                    self.show_group(group, cx);
                }
                self.navigating = true;
                self.activate(&existing, true, window, cx);
                self.navigating = false;
                if !traversing {
                    self.visit(&existing);
                }
            }
            self.persist();
            self.sync_history(cx);
            return Some(existing);
        }
        let mut pane = PaneDescriptor::new("code");
        pane.resource = Some(relative.to_owned());
        pane.state.insert("kept".into(), Value::Bool(keep));
        if !language {
            pane.state.insert("language".into(), Value::Bool(false));
        }
        // A new tab's launcher, or the start page, turns into the file (`replaceable`).
        let origin = from.map(str::to_owned).or_else(|| self.active_pane());
        let replaceable =
            origin.filter(|id| self.pane(id).is_some_and(|p| p.kind == "launcher" || (p.kind == "code" && p.resource.is_none())));
        if !options.side
            && !options.background
            && let Some(replace) = replaceable
        {
            self.replace_pane(&replace, pane, window, cx);
            self.sync_history(cx);
            return Some(replace);
        }
        if !options.background
            && let Some(group) = &group
        {
            self.show_group(group, cx);
        }
        let preview = (!options.side && !keep && !options.background)
            .then(|| {
                views
                    .iter()
                    .find(|id| {
                        self.layout.panels.get(*id).is_some_and(PaneDescriptor::is_preview)
                            && !self.titles.get(*id).is_some_and(|t| t.dirty)
                    })
                    .cloned()
            })
            .flatten();
        if let Some(preview) = preview {
            self.replace_pane(&preview, pane, window, cx);
            self.persist();
            self.sync_history(cx);
            return Some(preview);
        }
        let (target, edge) = match (&group, options.side) {
            (Some(group), true) => (Some(group.clone()), Some(Edge::Right)),
            (Some(group), false) => (Some(group.clone()), None),
            (None, _) => {
                let tools = self.active_group();
                let edge = tools.as_ref().map(|_| Edge::Right);
                (tools, edge)
            }
        };
        self.navigating = true;
        let id = self.add(pane, target.as_deref(), edge, options.background, window, cx);
        self.navigating = false;
        if edge.is_some() {
            let new_group = self.layout.group_of(&id).map(|g| g.id.clone());
            self.record_split(new_group, target.as_deref());
        }
        if !options.background {
            self.focus_pane(&id, window, cx);
            if !traversing {
                self.visit(&id);
            }
        }
        self.persist();
        self.sync_history(cx);
        Some(id)
    }

    /// Learn's Open in Code: the file as a kept tab in the same group as
    /// `beside` (the Learn tab), placed right after it, with language
    /// features off (`language: false`; see [`Self::open_code_as`]). An open
    /// tab like it in that group is shown instead. No split (November 1,
    /// 2026: Macklin asked that it "open in the same pane as the quiz" and
    /// "as a tab right next to the Learn tab"; it opened in a split before).
    pub fn open_code_after(&mut self, relative: &str, beside: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let Some(group) = self.layout.group_of(beside).cloned() else {
            return self.open_code_as(relative, Some(beside), LinkOptions { keep: true, ..Default::default() }, false, false, window, cx);
        };
        if self.hidden_by_maximize(&group.id) {
            self.maximized = None;
        }
        let quiet = |p: &PaneDescriptor| {
            p.kind == "code" && p.resource.as_deref() == Some(relative) && p.state.get("language").and_then(Value::as_bool) == Some(false)
        };
        let existing = group.views.iter().find(|id| self.layout.panels.get(*id).is_some_and(quiet)).cloned();
        let id = match existing {
            Some(existing) => {
                self.show_group(&group.id, cx);
                self.navigating = true;
                self.activate(&existing, true, window, cx);
                self.navigating = false;
                existing
            }
            None => {
                let mut pane = PaneDescriptor::new("code");
                pane.resource = Some(relative.to_owned());
                pane.state.insert("kept".into(), Value::Bool(true));
                pane.state.insert("language".into(), Value::Bool(false));
                self.show_group(&group.id, cx);
                self.navigating = true;
                let id = self.add(pane, Some(&group.id), None, false, window, cx);
                self.navigating = false;
                // New tabs go last: move it to just after the Learn tab.
                let views = self.layout.group(&group.id).map(|g| g.views.clone()).unwrap_or_default();
                if let (Some(at), Some(learn)) = (views.iter().position(|v| *v == id), views.iter().position(|v| v == beside))
                    && at > learn + 1
                {
                    self.reorder(&id, (learn + 1) as isize - at as isize, window, cx);
                }
                self.focus_pane(&id, window, cx);
                id
            }
        };
        self.visit(&id);
        self.persist();
        self.sync_history(cx);
        Some(id)
    }

    /// `openCodeStart`: the start page, in place of a launcher, or the open
    /// one, or a new tab among the documents.
    pub fn open_code_start(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let mut pane = PaneDescriptor::new("code");
        pane.state.insert("kept".into(), Value::Bool(true));
        if let Some(launcher) = from.filter(|id| self.pane(id).is_some_and(|p| p.kind == "launcher")).map(str::to_owned) {
            self.replace_pane(&launcher, pane, window, cx);
            return Some(launcher);
        }
        let existing = self.ordered_panes().into_iter().find(|id| self.pane(id).is_some_and(|p| p.kind == "code" && p.resource.is_none()));
        if let Some(existing) = existing {
            if let Some(group) = self.layout.group_of(&existing).map(|g| g.id.clone()) {
                self.show_group(&group, cx);
            }
            self.activate(&existing, true, window, cx);
            return Some(existing);
        }
        let group = self.document_group(from).or_else(|| self.active_group());
        if let Some(group) = &group {
            self.show_group(group, cx);
        }
        let id = self.add(pane, group.as_deref(), None, false, window, cx);
        self.focus_pane(&id, window, cx);
        self.persist();
        Some(id)
    }

    /// A file's Code home button: the tab turns back into Code home (Back
    /// returns to the file), showing the file's folder. A file with unsaved
    /// edits keeps its tab (saving is ⌘S's), and Code home opens or shows
    /// beside it instead.
    fn code_home_in(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.code(id) else { return };
        let (file, dirty) = code.read_with(cx, |code, cx| (code.path().map(str::to_owned), code.dirty(cx)));
        if dirty {
            let Some(home) = self.open_code_start(Some(id), window, cx) else { return };
            if let Some(file) = file
                && let Some(start) = self.code(&home).and_then(|code| code.read(cx).start())
            {
                start.update(cx, |start, cx| start.reveal(file, cx));
            }
            return;
        }
        let mut pane = PaneDescriptor::new("code");
        pane.state.insert("kept".into(), Value::Bool(true));
        if let Some(file) = file {
            pane.state.insert("reveal".into(), Value::String(file));
        }
        self.replace_pane(id, pane, window, cx);
        self.persist();
        self.sync_history(cx);
    }

    /// Saves every Code pane's file (before closing, file operations,
    /// switching vaults).
    pub(super) fn flush_code(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        crate::code::service::flush_all(cx)
    }

    /// A Code pane's focus target.
    pub(super) fn code_focus(&self, id: &str, cx: &App) -> Option<FocusHandle> {
        self.code(id).map(|code| code.read(cx).focus_target(cx))
    }
}
