//! Scores in the workspace (`applet_score`, docs/sheet-music.md): the
//! `score` pane kind, a `.ly` file in the score editor, opened from Files,
//! links and history with the tab and preview rules of code files
//! (`code_host`); and its start page.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use applet_score::{ScorePane, ScorePaneEvent};
use gpui_kit::*;
use pane_layout::geometry::Edge;
use pane_layout::layout::PaneDescriptor;
use serde_json::Value;

/// Whether a vault path is a score the applet opens.
pub fn is_score_path(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".ly")
}

impl PaneWorkspace {
    /// A Score pane's view: the file in its descriptor, or the start page.
    pub(super) fn mount_score(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let Some(descriptor) = self.layout.panels.get(id).cloned() else { return (PaneContent::Unavailable, Vec::new()) };
        let path = descriptor.resource.clone().filter(|r| !r.is_empty());
        if let Some(path) = &path
            && !self.vault.join(path).is_file()
        {
            return (PaneContent::Missing, Vec::new());
        }
        let vault = self.vault.clone();
        let view = cx.new(|cx| ScorePane::new(vault, path, window, cx));
        let pane_id = id.to_owned();
        let mut subscriptions = vec![cx.subscribe_in(&view, window, move |this, _, event: &ScorePaneEvent, window, cx| match event {
            ScorePaneEvent::OpenFile(path) => {
                this.open_score(path, Some(&pane_id), LinkOptions { keep: true, ..Default::default() }, false, window, cx);
            }
            ScorePaneEvent::Used => this.keep(&pane_id, cx),
            ScorePaneEvent::Notice(text) => this.show_status(text.clone(), cx),
        })];
        // The tab's unsaved dot follows the file.
        let pane_id = id.to_owned();
        let last = std::rc::Rc::new(std::cell::Cell::new(false));
        let workspace = cx.entity().downgrade();
        subscriptions.push(App::observe(cx, &view, move |view, cx| {
            let dirty = view.read(cx).dirty();
            if dirty != last.get() {
                last.set(dirty);
                let _ = workspace.update(cx, |this, cx| this.refresh_title(&pane_id, cx));
            }
        }));
        (PaneContent::Score(view), subscriptions)
    }

    /// The Score view of a pane, if it is one.
    pub fn score(&self, id: &str) -> Option<Entity<ScorePane>> {
        match self.contents.get(id) {
            Some(PaneContent::Score(view)) => Some(view.clone()),
            _ => None,
        }
    }

    /// `openNote` for a score: the origin's group reuses its view of the
    /// file, else a launcher, the start page or a clean preview turns into
    /// it, else a new tab.
    pub fn open_score(
        &mut self,
        relative: &str,
        from: Option<&str>,
        options: LinkOptions,
        traversing: bool,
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
        let existing = (!options.side)
            .then(|| {
                views
                    .iter()
                    .find(|id| self.layout.panels.get(*id).is_some_and(|p| p.kind == "score" && p.resource.as_deref() == Some(relative)))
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
        let mut pane = PaneDescriptor::new("score");
        pane.resource = Some(relative.to_owned());
        pane.state.insert("kept".into(), Value::Bool(keep));
        let origin = from.map(str::to_owned).or_else(|| self.active_pane());
        let replaceable =
            origin.filter(|id| self.pane(id).is_some_and(|p| p.kind == "launcher" || (p.kind == "score" && p.resource.is_none())));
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

    /// The start page, in place of a launcher, or the open one, or a new
    /// tab among the documents.
    pub fn open_score_start(&mut self, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let mut pane = PaneDescriptor::new("score");
        pane.state.insert("kept".into(), Value::Bool(true));
        if let Some(launcher) = from.filter(|id| self.pane(id).is_some_and(|p| p.kind == "launcher")).map(str::to_owned) {
            self.replace_pane(&launcher, pane, window, cx);
            return Some(launcher);
        }
        let existing = self.ordered_panes().into_iter().find(|id| self.pane(id).is_some_and(|p| p.kind == "score" && p.resource.is_none()));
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

    /// Writes every Score pane's unsaved changes (before closing, file
    /// operations, switching vaults).
    pub(super) fn flush_scores(&mut self, cx: &mut Context<Self>) {
        let views: Vec<Entity<ScorePane>> =
            self.contents.values().filter_map(|c| if let PaneContent::Score(v) = c { Some(v.clone()) } else { None }).collect();
        for view in views {
            view.update(cx, |view, cx| view.flush(cx));
        }
    }
}

/// Settings → Music: which libraries scores play on.
pub fn follow_settings(cx: &App) {
    let settings = crate::appearance::settings(cx);
    score::perform::set_library(score::perform::Library {
        ivory: settings.music_ivory,
        bbc: settings.music_bbc,
        pigments: settings.music_pigments,
    });
}

/// The sound libraries installed on this Mac.
pub fn installed() -> score::perform::Library {
    #[cfg(target_os = "macos")]
    return score::playback::installed();
    #[cfg(not(target_os = "macos"))]
    score::perform::Library::default()
}
