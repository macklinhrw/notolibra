//! What each ribbon action is in the native app: its icon (`ribbonItems` in
//! `src/ribbon/items.ts`), the tooltip `App.tsx` gives its button (title,
//! shortcut, muted second line), and whether the native app has the
//! feature yet.
//!
//! The spec offers "only working built-in tools" (docs/product-design.md,
//! "Applications launcher (0.2.158)"), as the native launcher does: actions
//! without a native feature are left off the ribbon rather than shown
//! disabled. They stay in the layout (it is shared with the Electron app)
//! and Settings → Ribbon lists them as not in the native app yet.

/// One action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: &'static str,
    /// The tooltip's title (the button's name).
    pub title: &'static str,
    /// The Lucide icon, as `icons::path` names it.
    pub icon: &'static str,
    /// The registry id whose key its tooltip shows (`crate::keymap`).
    pub shortcut: Option<&'static str>,
    /// The tooltip's muted line (`hint`), when it doesn't change.
    pub hint: Option<&'static str>,
    /// The native app has the feature.
    pub native: bool,
}

const fn item(
    id: &'static str,
    title: &'static str,
    icon: &'static str,
    shortcut: Option<&'static str>,
    hint: Option<&'static str>,
    native: bool,
) -> Item {
    Item { id, title, icon, shortcut, hint, native }
}

/// Every action, in `ribbonIds`' order.
pub const ITEMS: [Item; 33] = [
    item("new-note", "Create new note", "file-plus-corner", Some("workspace::NewNote"), None, true),
    item("daily-note", "Open today’s note", "calendar-days", Some("workspace::DailyNote"), None, true),
    item("search", "Search notes", "search", Some("palette::Open"), None, true),
    item("note-options", "New note options", "list-plus", Some("workspace::NewNoteOptions"), None, true),
    item("activity", "Recent notes", "clock-3", None, None, true),
    item("references", "References", "network", None, None, true),
    // The Electron app's Codex chat (0.2.184; `crate::chat`).
    item("chat", "Chat", "messages-square", None, Some("Think with Codex about your notes and readings"), true),
    item("tasks", "Tasks", "list-todo", None, Some("Inbox, today, upcoming and projects, kept as Markdown"), true),
    item("schedule", "Schedule", "calendar-clock", None, Some("Plan tasks on a day, week or month calendar"), true),
    item("pomodoro", "Pomodoro", "timer", None, None, true),
    item("feeds", "Feeds", "rss", None, Some("Read RSS and Atom feeds, and save articles as notes"), true),
    // Layout editing mode (0.2.91; `workspace::layout_editor`).
    item("layout", "Edit layout", "layout-dashboard", None, None, true),
    item("left-pane", "Left pane toggle", "panel-left", None, None, true),
    item("space", "Flexible space", "move-vertical", None, None, true),
    // Zen-style workspaces (docs/workspaces.md; `workspace::spaces`).
    item("workspaces", "Workspaces", "layers", None, Some("⌃⌥Q / ⌃⌥E to switch"), true),
    // The control centre (`ribbon::control`), opened by the bell.
    item("notifications", "Notifications", "bell", Some("workspace::ToggleControlCentre"), None, true),
    // Minimized tabs and panes, to restore (`workspace::floats`).
    item("minimized", "Minimized tabs", "eye", None, Some("Restore a minimized tab or pane"), true),
    item("workspace", "Workspace views", "panels-top-left", None, None, true),
    item("settings", "Settings", "settings-2", Some("app::OpenSettings"), None, true),
    item("recent-references", "Recent references", "network", None, Some("Notes and tags linked recently"), true),
    item("bookmarks", "Bookmarks", "bookmark", None, Some("Your saved notes and folders"), true),
    // Electron's `History` is Lucide's `rotate-ccw-clock`.
    item("recent-history", "Recent history", "rotate-ccw-clock", None, Some("Recently opened files"), true),
    item("files", "Files", "files", None, Some("Browse and organize your vault"), true),
    item("calendar", "Calendar", "calendar-days", None, Some("Browse daily and periodic notes"), true),
    item("outline", "Outline", "list-tree", None, Some("Navigate headings in the current note"), true),
    item("terminal", "Terminal", "square-terminal", None, Some("A shell in your vault folder"), true),
    item("timer", "Timer", "hourglass", None, Some("Countdown timers with an alert, and a stopwatch"), true),
    item("piano", "Piano", "piano", None, Some("See what you play on a MIDI keyboard, and record it as plain text"), true),
    item("code", "Code", "code-xml", None, Some("Edit code files with highlighting and language servers"), true),
    item("score", "Score", "music", None, Some("Write and play sheet music, edited as in Dorico"), true),
    // The applet launcher popup, as ⌘T opens it (`workspace::launcher_popup`).
    item("launcher", "App launcher", "layout-grid", None, Some("Open an applet in a new tab"), true),
    // What is playing in pages and applets, to pause or mute (`ribbon::audio`).
    item("audio", "Audio", "volume-2", None, Some("Pause or mute what’s playing"), true),
    // Tutor mode: Add to chat goes to a lesson's tutor (`chat_context`, docs/learn.md → Tutor mode).
    item("tutor-mode", "Tutor mode", "graduation-cap", Some("chat::ToggleTutorMode"), None, true),
];

pub fn get(id: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|item| item.id == id)
}

/// Shown on the native ribbon: known and native.
pub fn shown(id: &str) -> bool {
    get(id).is_some_and(|item| item.native)
}

/// Settings → Ribbon's label (`ribbonItems`' label).
pub fn label(id: &str) -> &'static str {
    note_model::ribbon::label(id).unwrap_or("Unknown action")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ribbon_id_has_an_item_in_order() {
        let ids: Vec<&str> = ITEMS.iter().map(|item| item.id).collect();
        assert_eq!(ids, note_model::ribbon::RIBBON_IDS);
        let missing: Vec<&str> = ITEMS.iter().filter(|item| !item.native).map(|item| item.id).collect();
        assert!(missing.is_empty(), "{missing:?}");
        for item in ITEMS {
            assert_ne!(label(item.id), "Unknown action");
        }
    }
}
