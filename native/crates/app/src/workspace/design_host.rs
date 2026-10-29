//! The Design system applet in the workspace: the `design-system` pane kind,
//! the design system's gallery (`ui::gallery`, docs/design-system.md),
//! opened among the documents. Its theme menu previews the vault's themes
//! without saving them (`crate::app_theme::preview`); closing the gallery
//! restores the saved theme.

use std::rc::Rc;

use super::{PaneContent, PaneWorkspace};
use gpui_kit::*;

impl PaneWorkspace {
    pub(super) fn mount_design(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PaneContent {
        let view = cx.new(|cx| {
            let preview: ui::gallery::PreviewTheme = Rc::new(crate::app_theme::preview);
            cx.on_release(|gallery: &mut ui::gallery::Gallery, cx| {
                if gallery.previewing().is_some() {
                    crate::app_theme::preview(None, cx);
                }
            })
            .detach();
            ui::gallery::Gallery::new(window, cx).with_themes(crate::app_theme::theme_names(), preview)
        });
        PaneContent::Design(view)
    }

    /// The Agent tools screen of a pane, if it is one.
    pub fn agent_tools_view(&self, id: &str) -> Option<Entity<crate::app_tools::screen::AgentToolsPane>> {
        match self.contents.get(id) {
            Some(PaneContent::AgentTools(view)) => Some(view.clone()),
            _ => None,
        }
    }

    pub fn design_view(&self, id: &str) -> Option<Entity<ui::gallery::Gallery>> {
        match self.contents.get(id) {
            Some(PaneContent::Design(view)) => Some(view.clone()),
            _ => None,
        }
    }
}
