//! Share what's open (docs/ai-chat.md, "Every message carries a short
//! `<workspace_state>`"; Electron's `ChatPane.tsx` `includeWorkspace` and
//! `WorkspacePreview`): each message sent or queued carries what is open in
//! the workspace (`PaneWorkspace::chat_workspace_state`), unless the pane
//! turns it off. On by default; the choice is the pane's, kept with the
//! layout as Electron's was (`chatWorkspace: false`). The composer's
//! settings menu has the switch and shows the state that would go now.

use super::*;

impl ChatPane {
    /// Whether messages from this pane carry the workspace state.
    pub fn shares_workspace(&self) -> bool {
        !self.composing.unshared
    }

    pub fn set_share_workspace(&mut self, share: bool, cx: &mut Context<Self>) {
        self.composing.unshared = !share;
        let mut state = Map::new();
        state.insert("chatWorkspace".into(), if share { Value::Null } else { Value::Bool(false) });
        cx.emit(ChatEvent::State(state));
        cx.notify();
    }

    /// The `<workspace_state>` to send now, if shared.
    pub(super) fn workspace_state(&self, cx: &App) -> Option<String> {
        let shared = if self.composing.unshared { None } else { self.workspace().map(|workspace| workspace.read(cx).chat_workspace_state(cx)).filter(|s| !s.is_empty()) };
        // An embedding applet's own (Learn's lesson context) goes either way.
        let app = self.app_context.as_ref().and_then(|context| context(cx)).filter(|s| !s.trim().is_empty());
        match (shared, app) {
            (Some(shared), Some(app)) => Some(format!("{shared}\n\n{app}")),
            (shared, app) => shared.or(app),
        }
    }

    /// The settings menu's Workspace section: the switch, and while on,
    /// what would be sent.
    pub(super) fn share_section(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let agent = self.settings(cx).provider().name();
        let shared = self.shares_workspace();
        let me = cx.entity().downgrade();
        let switch = ::ui::Switch::new("chat-share-workspace")
            .trailing()
            .label("Share what’s open")
            .description(format!("Each message tells {agent} which notes, PDFs and books are open, and where you are in them. Contents are only sent for notes you attach."))
            .checked(shared)
            .on_change(move |on, _, cx| {
                let _ = me.update(cx, |this, cx| this.set_share_workspace(*on, cx));
            });
        let preview = self.workspace_state(cx).map(|state| {
            div()
                .id("chat-share-preview")
                .mx(px(8.))
                .mt(px(4.))
                .max_h(px(120.))
                .overflow_y_scroll()
                .p(px(6.))
                .rounded(px(6.))
                .bg(pal.surface_sunken)
                .font_family(::ui::MONO)
                .text_size(px(11.))
                .line_height(px(15.))
                .text_color(pal.muted_foreground)
                .child(state)
        });
        div()
            .flex()
            .flex_col()
            .child(div().px(px(8.)).py(px(4.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.document_muted).child("Workspace"))
            .child(div().px(px(8.)).py(px(4.)).child(switch))
            .children(preview)
            .into_any_element()
    }
}
