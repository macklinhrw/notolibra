//! Settings rows, as the Settings dialog (the app's `settings_dialog`)
//! lists them and applets add theirs (`settings_rows` functions such as the
//! Organize applets'): the categories, each row's control, and the row.

use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    General,
    /// The ribbon's arrangement (`crate::workspace::ribbon::builder`).
    Ribbon,
    /// The pane header's drawer (`crate::workspace::floats`), in the
    /// ribbon's builder: app-wide, not the vault's.
    PaneDrawer,
    Editor,
    Math,
    /// Notes & templates (`crate::launcher::creation_settings`).
    Notes,
    /// The Calendar pane's (`crate::tools::calendar`).
    Calendar,
    /// The Organize applets' (`crate::organize::settings`).
    Notifications,
    Tasks,
    Pomodoro,
    Chat,
    /// The model for titles and note suggestions, and their instructions
    /// (after T3 Code's Text generation section).
    TextGeneration,
    Appearance,
    Files,
    /// Search by meaning (`applet_chat`'s `embeddings`).
    Search,
    /// Dark mode for web pages (`dark_mode`): app-wide, not the vault's.
    WebPages,
    /// The Code applet's (`crate::code::settings`).
    Code,
    Hotkeys,
}

impl Category {
    /// The Electron dialog's order.
    /// Web pages is the native app's own (the Electron app has no browser).
    pub const ALL: [Category; 18] = [Category::General, Category::Ribbon, Category::PaneDrawer, Category::Editor, Category::Math, Category::Notes, Category::Calendar, Category::Notifications, Category::Tasks, Category::Pomodoro, Category::Chat, Category::TextGeneration, Category::Appearance, Category::Code, Category::Files, Category::Search, Category::WebPages, Category::Hotkeys];

    pub fn label(self) -> &'static str {
        match self {
            Category::General => "General",
            Category::Ribbon => "Ribbon",
            Category::PaneDrawer => "Pane drawer",
            Category::Editor => "Editor",
            Category::Math => "Math",
            Category::Notes => "Notes & templates",
            Category::Calendar => "Calendar",
            Category::Notifications => "Notifications",
            Category::Tasks => "Tasks",
            Category::Pomodoro => "Pomodoro",
            Category::Chat => "Chat",
            Category::TextGeneration => "Text generation",
            Category::Appearance => "Appearance",
            Category::Files => "Files & links",
            Category::Search => "Search",
            Category::WebPages => "Web pages",
            Category::Code => "Code",
            Category::Hotkeys => "Hotkeys",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Category::General => "Your vault, your files, your workspace.",
            Category::Ribbon => "Choose your shortcuts and put them in reach.",
            Category::PaneDrawer => "Choose the buttons in each pane's drawer, beside Pane actions. Saved for the app, not this vault.",
            Category::Editor => "Make writing feel right.",
            Category::Math => "Render equations and type LaTeX with fewer keystrokes.",
            Category::Notes => "Unique notes, templates, daily notes, and periodic reviews.",
            Category::Calendar => "Navigate your daily notes.",
            Category::Notifications => "Due tasks and reminders from your notes.",
            Category::Tasks => "The completion log, and syncing tasks with Macklin Life.",
            Category::Pomodoro => "Focus sessions, breaks and the focus log.",
            Category::Chat => "The model and permissions new chats start with, and when Claude compacts a long conversation.",
            Category::TextGeneration => "The model that writes titles and note suggestions, and your own rules for them. Saved for the app; the rules for this vault.",
            Category::Appearance => "Adjust how your notes look and read.",
            Category::Files => "Choose how notes are created and opened.",
            Category::Search => "Find notes by what they mean, not only the words they use.",
            Category::WebPages => "Home page, search engine, new tabs, dark mode, video letterboxing, history and importing for the pages you browse. Saved for the app, not this vault.",
            Category::Code => "The Code applet: which files it opens, where new ones go, and language servers.",
            Category::Hotkeys => "Every shortcut, in regular or Vim mode. Change them in keymap.json.",
        }
    }

    /// The Lucide icon (`Settings2`, `TextCursorInput`, …).
    pub fn icon(self) -> &'static str {
        match self {
            Category::General => "settings-2",
            Category::Ribbon => "panel-left",
            Category::PaneDrawer => "panels-top-left",
            Category::Editor | Category::Math => "text-cursor-input",
            Category::Notes => "book-open",
            Category::Calendar => "calendar-days",
            Category::Notifications => "bell",
            Category::Tasks => "list-todo",
            Category::Pomodoro => "timer",
            Category::Chat => "message-square",
            Category::TextGeneration => "sparkles",
            Category::Appearance => "palette",
            Category::Files => "folder",
            Category::Search => "search",
            Category::WebPages => "moon",
            Category::Code => "code-xml",
            Category::Hotkeys => "keyboard",
        }
    }
}

/// A row's control (`Toggle`, `Range`, `<select>`, or a fixed value).
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Select { key: &'static str, options: Vec<(&'static str, &'static str)>, current: &'static str },
    Range { key: &'static str, value: f32, min: f32, max: f32, step: f32, unit: &'static str, disabled: bool },
    Toggle { key: &'static str, value: bool },
    /// `.settings-value`.
    Value(SharedString),
    /// The current vault's name and a Change… button (Open vault).
    Vault(SharedString),
    /// `.settings-fixed`: a check and the text.
    Fixed(&'static str),
    /// A shortcut's keys (Hotkeys, from `crate::keymap`): each label and
    /// whether it is bound (Vim mode's keys are recorded before they bind).
    Keys(Vec<(SharedString, bool)>),
    /// Hotkeys' keymap.json buttons: open it, and read it again.
    KeymapFile,
    /// Notes & templates' form, below its row's copy.
    Creation,
    /// Settings → Code's folder field and Save folder (`crate::code::settings`).
    CodeFolder,
    /// Settings → Code's language servers, below their row's copy.
    LanguageServers,
    /// An Organize control (`crate::organize::settings::control`), by row id;
    /// `true` puts it below the row's copy.
    Organize(&'static str, bool),
    /// A browsing button (`crate::browsing::settings::control`), by id.
    Browsing(&'static str),
    /// Chat's model for new chats (`crate::chat::model_picker::new_chat_choices`):
    /// a select whose models come from the providers.
    ChatModel,
    /// Chat's permissions for new chats (`crate::chat::model_picker::new_chat_mode`).
    ChatMode,
    /// Text generation's model for a feature (`crate::chat::model_picker::text_model`):
    /// the chat's model dropup and effort menu, and a reset.
    TextModel(crate::text_models::TextFeature),
    /// A settings file text, edited in a text area below its row's copy.
    Instructions(&'static str),
    /// Search by meaning's model and progress (`applet_chat`'s `embeddings`).
    Embeddings,
}

/// What a Text generation row's trigger opens, and its reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextPart {
    Model,
    Traits,
    Reset,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub category: Category,
    pub title: &'static str,
    pub description: SharedString,
    pub control: Control,
}
