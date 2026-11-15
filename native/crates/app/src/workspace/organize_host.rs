//! The Organize applets in the workspace (`crate::organize`): the `tasks`,
//! `schedule`, `pomodoro` and `timer` pane kinds, opened among the documents
//! as `openTool` does for full-size applets (src/workspace/docking.ts), and
//! what they ask of the workspace.
//!
//! - **Notes:** a task's note opens beside the applet, in the nearest pane
//!   of notes, else in a new split (`destination` in src/tasks/navigation.ts);
//!   links written in tasks resolve from the task's note.
//! - **Open notes:** the applets edit an open note's draft rather than its
//!   file ([`crate::task_notes::NoteHost`]); the Pomodoro panes on
//!   screen are told as the workspace draws (the floating timer steps aside).
//! - **App-level:** a notification's click shows its note or applet, with
//!   or without an Organize pane open.

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::organize::pane::PaneEvent;
use crate::organize::{Organize, OrganizeEvent, OrganizeView, pomodoro::PomodoroPane, tasks::TasksPane, timer::TimerPane};
use crate::task_notes::{NoteHost, set_host};
use gpui_kit::*;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Each workspace's subscription to the vault's Organize events.
#[derive(Default)]
struct Links {
    by_workspace: HashMap<EntityId, (EntityId, Subscription)>,
}

impl Global for Links {}

impl PaneWorkspace {
    /// An Organize pane's view, from its descriptor.
    pub(super) fn mount_organize(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let Some(descriptor) = self.layout.panels.get(id).cloned() else { return (PaneContent::Unavailable, Vec::new()) };
        let organize = Organize::get(cx);
        let pane_id = id.to_owned();
        let handler = move |this: &mut PaneWorkspace, event: &PaneEvent, window: &mut Window, cx: &mut Context<PaneWorkspace>| {
            this.organize_event(&pane_id, event, window, cx)
        };
        let (view, subscription) = match descriptor.kind.as_str() {
            "tasks" | "schedule" => {
                let kind = descriptor.kind.clone();
                let view = cx.new(|cx| TasksPane::new(organize, &kind, &descriptor.state, window, cx));
                let subscription =
                    cx.subscribe_in(&view, window, move |this, _, event: &PaneEvent, window, cx| handler(this, event, window, cx));
                (OrganizeView::Tasks(view), subscription)
            }
            "pomodoro" => {
                let view = cx.new(|cx| PomodoroPane::new(organize, window, cx));
                let subscription =
                    cx.subscribe_in(&view, window, move |this, _, event: &PaneEvent, window, cx| handler(this, event, window, cx));
                (OrganizeView::Pomodoro(view), subscription)
            }
            "timer" => {
                let view = cx.new(|cx| TimerPane::new(organize, &descriptor.state, window, cx));
                let subscription =
                    cx.subscribe_in(&view, window, move |this, _, event: &PaneEvent, window, cx| handler(this, event, window, cx));
                (OrganizeView::Timer(view), subscription)
            }
            _ => return (PaneContent::Unavailable, Vec::new()),
        };
        (PaneContent::Organize(view), vec![subscription])
    }

    /// The Organize view of a pane, if it is one.
    pub fn organize_view(&self, id: &str) -> Option<OrganizeView> {
        match self.contents.get(id) {
            Some(PaneContent::Organize(view)) => Some(view.clone()),
            _ => None,
        }
    }

    /// `openTool`'s state for an Organize pane already open.
    pub(super) fn patch_organize(&mut self, id: &str, state: &Map<String, Value>, cx: &mut Context<Self>) {
        if let Some(view) = self.organize_view(id) {
            view.set_state(state, cx);
        }
    }

    /// `destination`: beside the applet, in the nearest pane of notes, or a new split.
    fn organize_destination(&self, from: &str, options: LinkOptions) -> (String, LinkOptions) {
        if options.background || options.side {
            return (from.to_owned(), options);
        }
        let nearby = self.document_group(None).and_then(|g| self.layout.group(&g)?.active_view.clone());
        match nearby {
            Some(nearby) => (nearby, LinkOptions { keep: true, ..options }),
            None => (from.to_owned(), LinkOptions { keep: true, side: true, ..options }),
        }
    }

    fn organize_event(&mut self, pane: &str, event: &PaneEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PaneEvent::State(patch) => {
                if let Some(descriptor) = self.layout.panels.get_mut(pane) {
                    for (key, value) in patch {
                        descriptor.state.insert(key.clone(), value.clone());
                    }
                    self.persist();
                }
            }
            PaneEvent::Open { path, offset, options } => {
                let (from, options) = self.organize_destination(pane, *options);
                let path = self.vault.join(path);
                if let Some(id) = self.open_note(&path, Some(&from), options, *offset, false, window, cx)
                    && !options.background
                {
                    self.focus_pane(&id, window, cx);
                }
            }
            PaneEvent::Link { from, target, options } => {
                let (origin, options) = self.organize_destination(pane, *options);
                self.open_link(from, target, options, Some(&origin), window, cx);
            }
            PaneEvent::Settings(category) => {
                use crate::settings_dialog::Category;
                let category = match *category {
                    "notifications" => Category::Notifications,
                    "tasks" => Category::Tasks,
                    _ => Category::Pomodoro,
                };
                crate::settings_dialog::open_at(category, cx);
            }
            PaneEvent::Applet { kind, state } => {
                self.open_tool(kind, state.clone(), None, window, cx);
            }
            PaneEvent::AskChat { title, from, to, project } => {
                let record = crate::chat::records::tasks_mention(title, from, to, project.as_deref());
                self.add_to_chat(vec![record], Some(pane), window, cx);
            }
        }
    }

    /// Called as the workspace draws: follows the vault's Organize state
    /// (its notification clicks), tells it which Pomodoro panes are on
    /// screen, and lends it the open notes.
    pub(super) fn organize_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(organize) = Organize::current(cx) else { return };
        let me = cx.entity_id();
        let linked =
            cx.try_global::<Links>().and_then(|links| links.by_workspace.get(&me)).is_some_and(|(id, _)| *id == organize.entity_id());
        if !linked {
            let subscription =
                cx.subscribe_in(&organize, window, |this: &mut PaneWorkspace, _, event: &OrganizeEvent, window, cx| match event {
                    OrganizeEvent::Open { path, offset } => {
                        let path = this.vault.join(path);
                        if let Some(id) =
                            this.open_note(&path, None, LinkOptions { keep: true, ..Default::default() }, Some(*offset), false, window, cx)
                        {
                            this.focus_pane(&id, window, cx);
                        }
                    }
                    OrganizeEvent::OpenApplet { kind, state } => {
                        this.open_tool(kind, state.clone(), None, window, cx);
                    }
                    OrganizeEvent::OpenChat(thread) => this.open_chat(thread, window, cx),
                });
            if !cx.has_global::<Links>() {
                cx.set_global(Links::default());
            }
            cx.global_mut::<Links>().by_workspace.insert(me, (organize.entity_id(), subscription));
            self.organize_host(cx);
        }
        let shown: HashSet<EntityId> = self
            .layout
            .visible_groups()
            .iter()
            .filter_map(|g| g.active_view.clone())
            .filter_map(|id| match self.contents.get(&id) {
                Some(PaneContent::Organize(view @ OrganizeView::Pomodoro(_))) => Some(view.entity_id()),
                _ => None,
            })
            .collect();
        if organize.read(cx).pomodoro_shown_set() != &shown {
            cx.defer(move |cx| organize.update(cx, |o, cx| o.set_pomodoro_shown(shown, cx)));
        }
    }

    /// Lends the applets the open notes (their drafts) and the kinds on screen.
    fn organize_host(&self, cx: &mut Context<Self>) {
        let workspace = cx.entity().downgrade();
        let panes = {
            let workspace = workspace.clone();
            Rc::new(move |cx: &App, path: &str| {
                let Some(workspace) = workspace.upgrade() else { return Vec::new() };
                let this = workspace.read(cx);
                this.contents
                    .iter()
                    .filter_map(|(id, content)| match content {
                        PaneContent::Note(note) if this.pane(id).and_then(|p| p.resource.as_deref()) == Some(path) => Some(note.clone()),
                        _ => None,
                    })
                    .collect()
            })
        };
        let drafts = {
            Rc::new(move |cx: &App, folder: &str| {
                let Some(workspace) = workspace.upgrade() else { return Vec::new() };
                let this = workspace.read(cx);
                let prefix = if folder.is_empty() { String::new() } else { format!("{}/", folder.trim_end_matches('/')) };
                let mut seen = HashSet::new();
                let mut drafts = Vec::new();
                for (id, content) in &this.contents {
                    if let PaneContent::Note(note) = content
                        && this.titles.get(id).is_some_and(|t| t.dirty)
                        && let Some(path) = this.pane(id).and_then(|p| p.resource.clone())
                        && path.starts_with(&prefix)
                        && seen.insert(path.clone())
                    {
                        drafts.push((path, note.read(cx).draft_text(cx)));
                    }
                }
                drafts
            })
        };
        let host = NoteHost { panes, drafts };
        cx.defer(move |cx| set_host(host, cx));
    }
}
