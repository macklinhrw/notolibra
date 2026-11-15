//! PDFs in the workspace (`crate::pdf`): the `pdf` pane kind, opened as the
//! Electron app's `openNote` opens a PDF (`kind === 'pdf'`,
//! `src/workspace/docking.ts`) from Files, links, embeds and history, with
//! the tab and preview rules of notes, and the pane's requests (state,
//! links, source notes, annotation notes, history).

use super::{LinkOptions, PaneContent, PaneWorkspace};
use crate::pdf::{PdfPane, PdfPaneEvent};
use gpui_kit::*;
use pane_layout::geometry::Edge;
use pane_layout::layout::PaneDescriptor;
use serde_json::{Map, Value};

/// A `location` request: the fragment to show and a serial, so the same
/// fragment followed twice still shows.
fn location(fragment: &str) -> Value {
    let mut location = Map::new();
    location.insert("fragment".into(), Value::String(fragment.to_owned()));
    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_millis() as f64);
    location.insert("serial".into(), Value::from(serial));
    Value::Object(location)
}

impl PaneWorkspace {
    /// A PDF pane's view, reading its descriptor's state.
    pub(super) fn mount_pdf(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let Some(descriptor) = self.layout.panels.get(id).cloned() else { return (PaneContent::Unavailable, Vec::new()) };
        let relative = descriptor.resource.clone().unwrap_or_default();
        if !self.vault.join(&relative).is_file() {
            return (PaneContent::Missing, Vec::new());
        }
        let vault = self.vault.clone();
        let pdf = cx.new(|cx| PdfPane::new(vault, relative, &descriptor.state, window, cx));
        let pane_id = id.to_owned();
        let subscription = cx.subscribe_in(&pdf, window, move |this, _, event: &PdfPaneEvent, window, cx| match event {
            PdfPaneEvent::State(patch) => {
                if let Some(pane) = this.layout.panels.get_mut(&pane_id) {
                    for (key, value) in patch {
                        pane.state.insert(key.clone(), value.clone());
                    }
                    this.persist();
                }
            }
            PdfPaneEvent::OpenUrl(url) => this.open_url(url, Some(&pane_id), window, cx),
            // `openMention(id, path, position, { keep: true })`.
            PdfPaneEvent::OpenNote { path, offset } => {
                this.open_note(path, Some(&pane_id), LinkOptions { keep: true, ..Default::default() }, Some(*offset), false, window, cx);
            }
            PdfPaneEvent::Navigate(direction) => this.navigate(&pane_id, *direction, window, cx),
            // Only a web PDF's (in a browser pane) offers these.
            PdfPaneEvent::Download | PdfPaneEvent::SaveToVault | PdfPaneEvent::MarkedArea { .. } => {}
            // The header's Vim badge (VISUAL).
            PdfPaneEvent::VimMode => cx.notify(),
        });
        (PaneContent::Pdf(pdf), vec![subscription])
    }

    /// The PDF view of a pane, if it is one.
    pub fn pdf(&self, id: &str) -> Option<Entity<PdfPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Pdf(pdf)) => Some(pdf.clone()),
            _ => None,
        }
    }

    /// The first PDF pane's view, for verification runs.
    pub fn first_pdf(&self) -> Option<Entity<PdfPane>> {
        self.ordered_panes().into_iter().find_map(|id| self.pdf(&id))
    }

    /// `openNote` for a PDF: the origin's group reuses its view of the file,
    /// else a new tab's launcher or the group's clean preview turns into it,
    /// else a new tab; a fragment (`#page=…&selection=…`) is shown there.
    #[allow(clippy::too_many_arguments)]
    pub fn open_pdf(
        &mut self,
        relative: &str,
        from: Option<&str>,
        options: LinkOptions,
        fragment: Option<&str>,
        traversing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let keep = options.keep || options.side;
        let fragment = fragment.filter(|f| !f.is_empty());
        let group = self.document_group(from);
        if !options.background
            && let Some(group) = &group
            && self.hidden_by_maximize(group)
        {
            self.maximized = None;
        }
        // A pane already showing the PDF, in the origin's group first, else
        // in any group (as the ebook reader's `revealTarget`): a highlight's
        // link in its note goes to the page in the open PDF, and only a PDF
        // not open anywhere opens a tab (Macklin, October 24, 2026).
        let views = group.as_deref().and_then(|g| self.layout.group(g)).map(|g| g.views.clone()).unwrap_or_default();
        let shows = |id: &String| self.layout.panels.get(id).is_some_and(|p| p.kind == "pdf" && p.resource.as_deref() == Some(relative));
        let existing = (!options.side)
            .then(|| views.iter().find(|id| shows(id)).cloned().or_else(|| self.ordered_panes().into_iter().find(|id| shows(id))))
            .flatten();
        if let Some(existing) = existing {
            let group = self.layout.group_of(&existing).map(|g| g.id.clone()).or(group);
            if keep {
                self.keep(&existing, cx);
            }
            // Electron also sends an empty location when going back or
            // forward, which shows page 1; here history keeps the page.
            if let Some(fragment) = fragment {
                let value = location(fragment);
                if let Some(pane) = self.layout.panels.get_mut(&existing) {
                    pane.state.insert("location".into(), value.clone());
                }
                if let Some(pdf) = self.pdf(&existing) {
                    pdf.update(cx, |pdf, cx| pdf.show_location(&value, cx));
                }
            }
            if !options.background {
                if let Some(group) = &group {
                    self.show_group(group, cx);
                }
                self.navigating = true;
                self.activate(&existing, false, window, cx);
                self.navigating = false;
                if !traversing {
                    self.visit(&existing);
                }
            }
            self.persist();
            self.sync_history(cx);
            return Some(existing);
        }
        let mut pane = PaneDescriptor::new("pdf");
        pane.resource = Some(relative.to_owned());
        pane.state.insert("kept".into(), Value::Bool(keep));
        if let Some(fragment) = fragment {
            pane.state.insert("location".into(), location(fragment));
        }
        // A new tab's launcher turns into the PDF (`replaceable`).
        if !options.side
            && !options.background
            && let Some(launcher) = self.launcher_origin(from)
        {
            self.replace_pane(&launcher, pane, window, cx);
            self.sync_history(cx);
            return Some(launcher);
        }
        if !options.background
            && let Some(group) = &group
        {
            self.show_group(group, cx);
        }
        // The group's clean preview gives way (`remove(preview)`).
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
        if !options.background && !traversing {
            self.visit(&id);
        }
        self.persist();
        self.sync_history(cx);
        Some(id)
    }

    /// Tells each PDF pane whether its group can go back and forward.
    pub(super) fn sync_pdf_history(&mut self, cx: &mut Context<Self>) {
        let panes: Vec<(String, Entity<PdfPane>)> = self
            .contents
            .iter()
            .filter_map(|(id, content)| match content {
                PaneContent::Pdf(pdf) => Some((id.clone(), pdf.clone())),
                _ => None,
            })
            .collect();
        for (id, pdf) in panes {
            let Some(group) = self.layout.group_of(&id).map(|g| g.id.clone()) else { continue };
            let (back, forward) = (self.navigation.can_go(&group, -1), self.navigation.can_go(&group, 1));
            pdf.update(cx, |pdf, cx| pdf.set_history(back, forward, cx));
        }
    }

    /// A PDF pane's focus handle, to focus its reading area.
    pub(super) fn pdf_focus(&self, id: &str, cx: &App) -> Option<FocusHandle> {
        self.pdf(id).map(|pdf| pdf.read(cx).focus_handle().clone())
    }
}
