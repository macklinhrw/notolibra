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
        let shared = if self.composing.unshared {
            None
        } else {
            self.workspace().map(|workspace| workspace.chat_workspace_state(cx)).filter(|s| !s.is_empty())
        };
        // An embedding applet's own (Learn's lesson context) goes either way.
        let app = self.app_context.as_ref().and_then(|context| context(cx)).filter(|s| !s.trim().is_empty());
        match (shared, app) {
            (Some(shared), Some(app)) => Some(format!("{shared}\n\n{app}")),
            (shared, app) => shared.or(app),
        }
    }
}
