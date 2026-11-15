//! The ribbon's layout (`src/shared/ribbon.ts`): which actions the left
//! ribbon shows, in which order, kept per vault in `.second-brain/settings.md`
//! under `ribbon:` as a list of `{ id, visible }` (read and written by
//! [`crate::settings`], `settings_ribbon.rs`).
//!
//! - [`RIBBON_IDS`] is `ribbonIds`: every action, in the Electron app's
//!   catalog order (Settings → Ribbon's Available applets keep this order).
//! - [`default_ribbon`] is the native app's default, used when a vault's
//!   settings have no `ribbon` key: Macklin's own layout, as his vault held
//!   it on October 18, 2026 ("let my current ribbon config be the default").
//!   The Electron app's `defaultRibbon` differs (every id in catalog order).
//! - [`complete`] is `completeRibbon`: actions a layout doesn't list are
//!   added at its end, in catalog order, with `defaultRibbon`'s visibility,
//!   so older layouts gain new actions without losing their choices. Unlike
//!   `completeRibbon`, ids this app doesn't know are kept where they are
//!   (the Electron app may be newer), so writing a layout back loses nothing.
//! - [`move_item`] is `moveRibbonItem`.

/// `ribbonIds`, in order.
pub const RIBBON_IDS: [&str; 33] = [
    "new-note",
    "daily-note",
    "search",
    "note-options",
    "activity",
    "references",
    "chat",
    "tasks",
    "schedule",
    "pomodoro",
    "feeds",
    "layout",
    "left-pane",
    "space",
    "workspaces",
    "notifications",
    "minimized",
    "workspace",
    "settings",
    "recent-references",
    "bookmarks",
    "recent-history",
    "files",
    "calendar",
    "outline",
    "terminal",
    "timer",
    "piano",
    "code",
    // The Score applet (November 6, 2026; docs/sheet-music.md).
    "score",
    // The native app's own (October 27, 2026): the applet launcher popup.
    "launcher",
    // The native app's own (October 30, 2026): what is playing, to pause or mute.
    "audio",
    // The native app's own (November 10, 2026): tutor mode on or off (docs/learn.md → Tutor mode).
    "tutor-mode",
];

/// The flexible space: it separates the ribbon's top and bottom groups.
pub const SPACE: &str = "space";

/// One action's place in the ribbon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RibbonEntry {
    pub id: String,
    pub visible: bool,
}

impl RibbonEntry {
    pub fn new(id: &str, visible: bool) -> Self {
        RibbonEntry { id: id.to_owned(), visible }
    }
}

/// Macklin's layout (his vault's `ribbon`, October 18, 2026), in order.
/// Piano and Code weren't in it; [`complete`] adds them, hidden. Audio
/// (October 30, 2026) sits above the bell; Tutor mode (November 10, 2026)
/// below Chat. Since the bell's control centre (November 10, 2026) holds
/// Pomodoro, Audio, Minimized tabs and Tutor mode, they default hidden
/// here; each still works as its own button when shown in Settings → Ribbon.
pub const DEFAULT: [(&str, bool); 30] = [
    ("new-note", true),
    ("daily-note", true),
    ("search", true),
    ("launcher", true),
    ("note-options", false),
    ("activity", true),
    ("references", true),
    ("left-pane", false),
    ("layout", true),
    ("chat", true),
    ("tutor-mode", false),
    ("schedule", true),
    ("tasks", true),
    ("feeds", false),
    ("space", true),
    ("workspace", false),
    ("recent-references", false),
    ("recent-history", false),
    ("files", false),
    ("bookmarks", false),
    ("calendar", false),
    ("outline", false),
    ("pomodoro", false),
    ("audio", false),
    ("notifications", true),
    ("minimized", false),
    ("workspaces", true),
    ("settings", true),
    ("terminal", false),
    ("timer", false),
];

/// The native default (see the module notes), completed.
pub fn default_ribbon() -> Vec<RibbonEntry> {
    complete(&DEFAULT.iter().map(|(id, visible)| RibbonEntry::new(id, *visible)).collect::<Vec<_>>())
}

pub fn is_known(id: &str) -> bool {
    RIBBON_IDS.contains(&id)
}

/// `defaultRibbon`'s visibility: the launcher tools added to the ribbon
/// later default off.
pub fn electron_default_visible(id: &str) -> bool {
    !["recent-references", "bookmarks", "recent-history", "files", "calendar", "outline", "terminal", "timer", "piano", "code", "score"]
        .contains(&id)
}

/// `completeRibbon`, keeping unknown ids in place: duplicates after the
/// first are dropped, and missing actions are added at the end.
pub fn complete(layout: &[RibbonEntry]) -> Vec<RibbonEntry> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<RibbonEntry> = layout.iter().filter(|entry| seen.insert(entry.id.clone())).cloned().collect();
    for id in RIBBON_IDS {
        if !seen.contains(id) {
            out.push(RibbonEntry::new(id, electron_default_visible(id)));
        }
    }
    out
}

/// `moveRibbonItem`: `id` moved before `before` (`None`: to the end). An
/// unknown `id` or `before` changes nothing.
pub fn move_item(layout: &[RibbonEntry], id: &str, before: Option<&str>) -> Vec<RibbonEntry> {
    if before == Some(id) {
        return layout.to_vec();
    }
    let Some(item) = layout.iter().find(|entry| entry.id == id).cloned() else { return layout.to_vec() };
    let mut next: Vec<RibbonEntry> = layout.iter().filter(|entry| entry.id != id).cloned().collect();
    let index = match before {
        None => next.len(),
        Some(before) => match next.iter().position(|entry| entry.id == before) {
            Some(index) => index,
            None => return layout.to_vec(),
        },
    };
    next.insert(index, item);
    next
}

/// The layout with `id` shown or hidden.
pub fn set_visible(layout: &[RibbonEntry], id: &str, visible: bool) -> Vec<RibbonEntry> {
    layout.iter().map(|entry| if entry.id == id { RibbonEntry { id: entry.id.clone(), visible } } else { entry.clone() }).collect()
}

/// `ribbonItems`' labels (Settings → Ribbon, search, the drag status).
pub fn label(id: &str) -> Option<&'static str> {
    Some(match id {
        "new-note" => "Create new note",
        "daily-note" => "Open today’s note",
        "search" => "Search notes",
        "note-options" => "New note options",
        "activity" => "Recent notes",
        "references" => "References",
        "chat" => "Chat",
        "tasks" => "Tasks",
        "schedule" => "Schedule",
        "feeds" => "Feeds",
        "pomodoro" => "Pomodoro",
        "layout" => "Edit layout",
        "left-pane" => "Left pane toggle",
        "space" => "Flexible space",
        "notifications" => "Notifications",
        "minimized" => "Minimized tabs",
        "workspace" => "Workspace views",
        "recent-references" => "Recent references",
        "bookmarks" => "Bookmarks",
        "recent-history" => "Recent history",
        "files" => "Files",
        "calendar" => "Calendar",
        "outline" => "Outline",
        "timer" => "Timer",
        "piano" => "Piano",
        "code" => "Code",
        "score" => "Score",
        "terminal" => "Terminal",
        "workspaces" => "Workspaces",
        "settings" => "Open settings",
        "launcher" => "App launcher",
        "audio" => "Audio",
        "tutor-mode" => "Tutor mode",
        _ => return None,
    })
}

/// `matchingRibbonItems`: the completed layout's known actions whose label
/// (with "ribbon shortcuts visibility order") holds every word of `query`.
pub fn matching(layout: &[RibbonEntry], query: &str) -> Vec<RibbonEntry> {
    let query = query.trim().to_lowercase();
    let terms: Vec<&str> = query.split_whitespace().collect();
    complete(layout)
        .into_iter()
        .filter(|entry| {
            let Some(label) = label(&entry.id) else { return false };
            let text = format!("{label} ribbon shortcuts visibility order").to_lowercase();
            terms.iter().all(|term| text.contains(term))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(layout: &[RibbonEntry]) -> Vec<&str> {
        layout.iter().map(|entry| entry.id.as_str()).collect()
    }

    fn layout(items: &[(&str, bool)]) -> Vec<RibbonEntry> {
        items.iter().map(|(id, visible)| RibbonEntry::new(id, *visible)).collect()
    }

    #[test]
    fn the_default_is_macklins_layout_completed() {
        let default = default_ribbon();
        assert_eq!(default.len(), 33);
        assert_eq!(&ids(&default)[..30], DEFAULT.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        assert_eq!(&default[30..], &layout(&[("piano", false), ("code", false), ("score", false)])[..]);
        let shown: Vec<&str> = default.iter().filter(|e| e.visible).map(|e| e.id.as_str()).collect();
        assert_eq!(
            shown,
            [
                "new-note",
                "daily-note",
                "search",
                "launcher",
                "activity",
                "references",
                "layout",
                "chat",
                "schedule",
                "tasks",
                "space",
                "notifications",
                "workspaces",
                "settings"
            ]
        );
        // Every id once.
        let mut sorted = ids(&default);
        sorted.sort();
        let mut all = RIBBON_IDS.to_vec();
        all.sort();
        assert_eq!(sorted, all);
    }

    // `completeRibbon`: older preferences acquire new commands.
    #[test]
    fn complete_adds_missing_actions_in_catalog_order() {
        let partial = layout(&[("search", false), ("settings", true)]);
        let done = complete(&partial);
        assert_eq!(done.len(), 33);
        assert_eq!(&done[..2], &partial[..]);
        // Older layouts gain Audio and Tutor mode, shown.
        assert!(done.iter().find(|e| e.id == "audio").unwrap().visible);
        assert!(done.iter().find(|e| e.id == "tutor-mode").unwrap().visible);
        assert_eq!(ids(&done)[2..5], ["new-note", "daily-note", "note-options"]);
        assert!(done.iter().find(|e| e.id == "chat").unwrap().visible);
        assert!(!done.iter().find(|e| e.id == "files").unwrap().visible);
        assert!(!done.iter().find(|e| e.id == "piano").unwrap().visible);
        assert_eq!(complete(&done), done);
    }

    #[test]
    fn complete_keeps_unknown_ids_and_drops_duplicates() {
        let odd = layout(&[("search", true), ("future-thing", false), ("search", false), ("settings", true)]);
        let done = complete(&odd);
        assert_eq!(ids(&done)[..3], ["search", "future-thing", "settings"]);
        assert!(done[0].visible);
        assert_eq!(done.len(), 34);
        assert_eq!(done.iter().filter(|e| e.id == "search").count(), 1);
    }

    // `moveRibbonItem`.
    #[test]
    fn moves_before_another_or_to_the_end() {
        let base = layout(&[("a", true), ("b", true), ("c", false), ("d", true)]);
        assert_eq!(ids(&move_item(&base, "d", Some("a"))), ["d", "a", "b", "c"]);
        assert_eq!(ids(&move_item(&base, "a", Some("c"))), ["b", "a", "c", "d"]);
        assert_eq!(ids(&move_item(&base, "a", None)), ["b", "c", "d", "a"]);
        assert_eq!(move_item(&base, "b", Some("b")), base);
        assert_eq!(move_item(&base, "z", Some("a")), base);
        assert_eq!(move_item(&base, "a", Some("z")), base);
        // Visibility travels with the item; unknown ids keep their relative order.
        let moved = move_item(&base, "c", Some("a"));
        assert_eq!(moved[0], RibbonEntry::new("c", false));
        assert_eq!(ids(&set_visible(&base, "c", true)), ids(&base));
        assert!(set_visible(&base, "c", true)[2].visible);
    }

    #[test]
    fn matching_follows_labels() {
        let all = default_ribbon();
        assert_eq!(matching(&all, "ribbon").len(), 33);
        assert_eq!(ids(&matching(&all, "flexible space")), ["space"]);
        assert!(matching(&all, "ribbon nonexistent").is_empty());
        assert_eq!(ids(&matching(&all, "note")), ["new-note", "daily-note", "search", "note-options", "activity"]);
        // Unknown ids never match.
        assert!(matching(&layout(&[("future-thing", true)]), "").iter().all(|e| is_known(&e.id)));
    }
}
