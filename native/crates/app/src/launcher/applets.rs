//! The launcher's applets and its search (`src/workspace/launcher-applets.ts`).
//!
//! The spec offers "only working built-in tools" (docs/product-design.md,
//! "Applications launcher (0.2.158)"), so applets the native app doesn't
//! have yet are left out rather than shown disabled. Web page and Open vault
//! are the native app's own: it has a browser pane, and Macklin asked for
//! Open vault to be easy to find (native/README.md, Vaults).

/// `appletCategories`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    All,
    Notes,
    Explore,
    Organize,
    System,
}

impl Category {
    pub const ALL: [Category; 5] = [Category::All, Category::Notes, Category::Explore, Category::Organize, Category::System];

    pub fn label(self) -> &'static str {
        match self {
            Category::All => "All applets",
            Category::Notes => "Notes",
            Category::Explore => "Explore",
            Category::Organize => "Organize",
            Category::System => "System",
        }
    }
}

/// An icon tile's tint (`launcher-tone-*`): `--accent`, `--green` or `--warning`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Accent,
    Green,
    Warm,
}

/// What choosing an applet does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// ⌘N's creation, by `newNoteMode`.
    NewNote,
    /// Today's daily note, opened or created.
    DailyNote,
    /// The Files tool, in place of the launcher.
    Files,
    /// A browser page, in place of the launcher (native only).
    WebPage,
    /// The Settings dialog; the launcher stays.
    Settings,
    /// The Open vault panel; the launcher stays (native only).
    OpenVault,
    /// The Books library (`crate::epub`), in place of the launcher.
    Books,
    /// The Code applet's start page (`crate::code`), in place of the launcher.
    Code,
    /// A terminal (`crate::terminal`), in place of the launcher.
    Terminal,
    /// The Score applet's start page (`applet_score`), in place of the launcher.
    Score,
    /// The import dialog (`crate::browsing`); the launcher stays (native only).
    ImportBrowserData,
    /// A new drawing (`crate::drawing`), in place of the launcher.
    Drawing,
    /// A new artboard (`crate::artboard`), in place of the launcher.
    Artboard,
    /// The first library in the Library folder, or a new one (`crate::library`).
    Library,
    /// A navigation tool (`crate::tools`) in place of the launcher, with its
    /// starting `mode` (`{ tool, state }`).
    Tool { kind: &'static str, mode: Option<&'static str> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Applet {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    /// The Lucide icon, as `icons::path` names it.
    pub icon: &'static str,
    pub tone: Tone,
    pub action: Action,
}

/// The native applets, in the Electron list's order.
pub const APPLETS: &[Applet] = &[
    Applet {
        id: "new-note",
        name: "New note",
        description: "Capture a thought with your configured template",
        category: Category::Notes,
        icon: "file-plus-corner",
        tone: Tone::Accent,
        action: Action::NewNote,
    },
    Applet {
        id: "daily-note",
        name: "Daily note",
        description: "Open today’s journal",
        category: Category::Notes,
        icon: "calendar-days",
        tone: Tone::Warm,
        action: Action::DailyNote,
    },
    Applet {
        id: "drawing",
        name: "Drawing",
        description: "Sketch on an infinite canvas, saved as Markdown",
        category: Category::Notes,
        icon: "pen-line",
        tone: Tone::Accent,
        action: Action::Drawing,
    },
    Applet {
        id: "artboard",
        name: "Artboard",
        description: "Gather reference images on a board: arrange, crop, compare and annotate",
        category: Category::Notes,
        icon: "images",
        tone: Tone::Warm,
        action: Action::Artboard,
    },
    Applet {
        id: "library",
        name: "Photo Library",
        description: "Collect and organize images and files: folders, tags, colours, ratings, search",
        category: Category::Organize,
        icon: "library-big",
        tone: Tone::Accent,
        action: Action::Library,
    },
    Applet {
        id: "recent-notes",
        name: "Recent notes",
        description: "Recently edited or created notes",
        category: Category::Notes,
        icon: "clock-3",
        tone: Tone::Green,
        action: Action::Tool { kind: "activity", mode: Some("edited") },
    },
    Applet {
        id: "search",
        name: "Search",
        description: "Find notes and text in your vault",
        category: Category::Explore,
        icon: "search",
        tone: Tone::Accent,
        action: Action::Tool { kind: "search", mode: None },
    },
    Applet {
        id: "chat",
        name: "Chat",
        description: "Think with Codex about your notes and readings",
        category: Category::Explore,
        icon: "messages-square",
        tone: Tone::Green,
        action: Action::Tool { kind: "chat", mode: None },
    },
    Applet {
        id: "tutor",
        name: "Tutor",
        description: "Talk through a lesson with its tutor, beside what you're studying",
        category: Category::Explore,
        icon: "message-circle-question-mark",
        tone: Tone::Accent,
        action: Action::Tool { kind: "tutor", mode: None },
    },
    Applet {
        id: "web-page",
        name: "Web page",
        description: "Browse the web in a tab beside your notes",
        category: Category::Explore,
        icon: "globe",
        tone: Tone::Green,
        action: Action::WebPage,
    },
    Applet {
        id: "web-history",
        name: "Web History",
        description: "Pages you visited in the browser",
        category: Category::Explore,
        icon: "clock-fading",
        tone: Tone::Accent,
        action: Action::Tool { kind: "history", mode: None },
    },
    Applet {
        id: "web-bookmarks",
        name: "Web bookmarks",
        description: "Pages you bookmarked in the browser",
        category: Category::Explore,
        icon: "bookmark",
        tone: Tone::Warm,
        action: Action::Tool { kind: "web-bookmarks", mode: None },
    },
    Applet {
        id: "feeds",
        name: "Feeds",
        description: "Read RSS and Atom feeds, and save articles as notes",
        category: Category::Explore,
        icon: "rss",
        tone: Tone::Warm,
        action: Action::Tool { kind: "feeds", mode: None },
    },
    Applet {
        id: "ebooks",
        name: "Ebook reader",
        description: "Read EPUB books from your vault",
        category: Category::Explore,
        icon: "book-open",
        tone: Tone::Warm,
        action: Action::Books,
    },
    Applet {
        id: "graph",
        name: "Vault graph",
        description: "Explore connections between notes and tags",
        category: Category::Explore,
        icon: "waypoints",
        tone: Tone::Accent,
        action: Action::Tool { kind: "graph", mode: None },
    },
    Applet {
        id: "references",
        name: "References",
        description: "Most referenced notes and tags",
        category: Category::Explore,
        icon: "tags",
        tone: Tone::Green,
        action: Action::Tool { kind: "references", mode: Some("popular") },
    },
    Applet {
        id: "recent-references",
        name: "Recent references",
        description: "Notes and tags linked recently",
        category: Category::Explore,
        icon: "network",
        tone: Tone::Accent,
        action: Action::Tool { kind: "references", mode: Some("referenced") },
    },
    Applet {
        id: "learn",
        name: "Learn",
        description: "Lessons that map skills to master and facts to remember, reviewed as you are about to forget them",
        category: Category::Explore,
        icon: "graduation-cap",
        tone: Tone::Accent,
        action: Action::Tool { kind: "learn", mode: None },
    },
    Applet {
        id: "score",
        name: "Score",
        description: "Write and play sheet music, edited as in Dorico; embed scores in notes",
        category: Category::Explore,
        icon: "music",
        tone: Tone::Accent,
        action: Action::Score,
    },
    Applet {
        id: "piano",
        name: "Piano",
        description: "See what you play on a MIDI keyboard, and record it as plain text",
        category: Category::Explore,
        icon: "piano",
        tone: Tone::Green,
        action: Action::Tool { kind: "piano", mode: None },
    },
    Applet {
        id: "bookmarks",
        name: "Bookmarks",
        description: "Your saved notes and folders",
        category: Category::Explore,
        icon: "bookmark",
        tone: Tone::Warm,
        action: Action::Tool { kind: "bookmarks", mode: None },
    },
    Applet {
        id: "bookmarks-browser",
        name: "Bookmarks Browser",
        description: "Your bookmarks, newest first, a page at a time",
        category: Category::Explore,
        icon: "book-marked",
        tone: Tone::Accent,
        action: Action::Tool { kind: "bookmarks-browser", mode: None },
    },
    Applet {
        id: "recent-history",
        name: "Recent history",
        description: "Recently opened files",
        category: Category::Explore,
        icon: "rotate-ccw-clock",
        tone: Tone::Green,
        action: Action::Tool { kind: "recent", mode: None },
    },
    Applet {
        id: "tasks",
        name: "Tasks",
        description: "Inbox, today, upcoming and projects, kept as Markdown",
        category: Category::Organize,
        icon: "list-todo",
        tone: Tone::Green,
        action: Action::Tool { kind: "tasks", mode: None },
    },
    Applet {
        id: "schedule",
        name: "Schedule",
        description: "Plan tasks on a day, week or month calendar",
        category: Category::Organize,
        icon: "calendar-clock",
        tone: Tone::Warm,
        action: Action::Tool { kind: "schedule", mode: None },
    },
    Applet {
        id: "pomodoro",
        name: "Pomodoro",
        description: "Focus in timed sessions with breaks, logged to your daily note",
        category: Category::Organize,
        icon: "timer",
        tone: Tone::Accent,
        action: Action::Tool { kind: "pomodoro", mode: None },
    },
    Applet {
        id: "timer",
        name: "Timer",
        description: "Countdown timers with an alert, and a stopwatch",
        category: Category::Organize,
        icon: "hourglass",
        tone: Tone::Warm,
        action: Action::Tool { kind: "timer", mode: None },
    },
    Applet {
        id: "files",
        name: "Files",
        description: "Browse and organize your vault",
        category: Category::Organize,
        icon: "files",
        tone: Tone::Accent,
        action: Action::Files,
    },
    Applet {
        id: "calendar",
        name: "Calendar",
        description: "Browse daily and periodic notes",
        category: Category::Organize,
        icon: "calendar-days",
        tone: Tone::Warm,
        action: Action::Tool { kind: "calendar", mode: None },
    },
    Applet {
        id: "outline",
        name: "Outline",
        description: "Navigate headings in the current note",
        category: Category::Organize,
        icon: "list-tree",
        tone: Tone::Green,
        action: Action::Tool { kind: "outline", mode: None },
    },
    Applet {
        id: "code",
        name: "Code",
        description: "Edit code files with highlighting and language servers; new files go in your Code folder",
        category: Category::System,
        icon: "code-xml",
        tone: Tone::Accent,
        action: Action::Code,
    },
    Applet {
        id: "terminal",
        name: "Terminal",
        description: "A shell in your vault folder",
        category: Category::System,
        icon: "square-terminal",
        tone: Tone::Green,
        action: Action::Terminal,
    },
    Applet {
        id: "import-browser",
        name: "Import from another browser",
        description: "Bookmarks, history and open tabs from Zen or Firefox",
        category: Category::System,
        icon: "import",
        tone: Tone::Green,
        action: Action::ImportBrowserData,
    },
    Applet {
        id: "open-vault",
        name: "Open vault",
        description: "Switch to another folder of notes",
        category: Category::System,
        icon: "folder-open",
        tone: Tone::Warm,
        action: Action::OpenVault,
    },
    Applet {
        id: "settings",
        name: "Settings",
        description: "Appearance, editing, shortcuts and vault preferences",
        category: Category::System,
        icon: "settings-2",
        tone: Tone::Accent,
        action: Action::Settings,
    },
    Applet {
        id: "design-system",
        name: "Design system",
        description: "Every interface component and token, in every state",
        category: Category::System,
        icon: "swatch-book",
        tone: Tone::Accent,
        action: Action::Tool { kind: "design-system", mode: None },
    },
    Applet {
        id: "agent-tools",
        name: "Agent tools",
        description: "Every tool the chat's agents can call: descriptions, schemas, a runner and the latest calls",
        category: Category::System,
        icon: "wrench",
        tone: Tone::Green,
        action: Action::Tool { kind: "agent-tools", mode: None },
    },
];

/// `findLauncherApplets(query, category)`: the category's applets whose
/// name, description and category hold every word of the query, an exact
/// name first, then names starting with it. Within each of those, the
/// applets in `recent` (ids, most recently used first) come first in its
/// order, then the rest in list order (Macklin, October 21, 2026: "sort by
/// most recently used as its default view").
pub fn find(query: &str, category: Category, recent: &[String]) -> Vec<&'static Applet> {
    let term = query.trim().to_lowercase();
    let words: Vec<&str> = term.split_whitespace().collect();
    let rank = |name: &str| {
        let name = name.to_lowercase();
        if name == term {
            0
        } else if name.starts_with(&term) {
            1
        } else {
            2
        }
    };
    let mut found: Vec<&Applet> = APPLETS
        .iter()
        .filter(|applet| category == Category::All || applet.category == category)
        .filter(|applet| {
            let text = format!("{} {} {}", applet.name, applet.description, applet.category.label()).to_lowercase();
            words.iter().all(|word| text.contains(word))
        })
        .collect();
    let used = |id: &str| recent.iter().position(|recent| recent == id).unwrap_or(usize::MAX);
    // A stable sort, as `Array.prototype.sort` is.
    found.sort_by_key(|applet| (rank(applet.name), used(applet.id)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(found: Vec<&Applet>) -> Vec<&str> {
        found.iter().map(|applet| applet.name).collect()
    }

    #[test]
    fn searches_names_descriptions_and_categories() {
        assert_eq!(find("", Category::All, &[]).len(), APPLETS.len());
        assert_eq!(names(find("today journal", Category::All, &[])), ["Daily note"]);
        assert_eq!(
            names(find("ORGANIZE", Category::All, &[])),
            ["Photo Library", "Tasks", "Schedule", "Pomodoro", "Timer", "Files", "Calendar", "Outline"]
        );
        assert_eq!(names(find("nothing matches this", Category::All, &[])), Vec::<&str>::new());
        assert_eq!(names(find("", Category::Notes, &[])), ["New note", "Daily note", "Drawing", "Artboard", "Recent notes"]);
        // The notes' Bookmarks first; the browser's after it.
        assert_eq!(
            names(find("bookmark", Category::All, &[])),
            ["Bookmarks", "Bookmarks Browser", "Web bookmarks", "Import from another browser"]
        );
        assert_eq!(names(find("history", Category::All, &[]))[0], "Web History");
        assert_eq!(names(find("recent", Category::All, &[])), ["Recent notes", "Recent references", "Recent history"]);
        assert_eq!(
            names(find("", Category::System, &[])),
            ["Code", "Terminal", "Import from another browser", "Open vault", "Settings", "Design system", "Agent tools"]
        );
        // Exact names, then prefixes, then the rest in list order.
        assert_eq!(names(find("settings", Category::All, &[])), ["Settings"]);
        assert_eq!(names(find("note", Category::All, &[]))[..2], ["New note", "Daily note"]);
        assert_eq!(names(find("files", Category::All, &[]))[0], "Files");
        assert_eq!(names(find("  web  ", Category::All, &[]))[0], "Web page");
        assert_eq!(names(find("files", Category::Notes, &[])), Vec::<&str>::new());
    }

    #[test]
    fn the_most_recently_used_come_first() {
        let recent: Vec<String> = ["tasks", "daily-note", "gone-applet"].map(String::from).into();
        let all = names(find("", Category::All, &recent));
        assert_eq!(all[..4], ["Tasks", "Daily note", "New note", "Drawing"]);
        assert_eq!(all.len(), APPLETS.len());
        assert_eq!(names(find("", Category::Notes, &recent)), ["Daily note", "New note", "Drawing", "Artboard", "Recent notes"]);
        // Exact names and prefixes still lead a search.
        assert_eq!(names(find("note", Category::All, &recent))[..3], ["Daily note", "New note", "Drawing"]);
        assert_eq!(names(find("ta", Category::All, &recent))[0], "Tasks");
        assert_eq!(names(find("settings", Category::All, &recent)), ["Settings"]);
    }
}
