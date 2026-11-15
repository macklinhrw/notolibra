//! The vault's settings file, `<vault>/.second-brain/settings.md`: YAML
//! frontmatter over a prose body, as `electron/settings-document.ts` reads
//! and patches it, with the validation of `electron/settings-schema.ts` and
//! the defaults of `src/shared/settings.ts`.
//!
//! Only the keys the native app uses are read ([`Settings`]); to add one,
//! give it a field, a default and an arm in [`read_settings`] (a boolean
//! only needs a line in [`BOOLEANS`]). [`set_property`] patches one key as
//! the Settings dialog saves it. Obsidian's
//! inherited settings (`electron/obsidian-settings.ts`) cover note creation
//! and templates only, so none of these keys inherit.

use crate::creation::{NewNoteMode, PeriodKind, PeriodSettings, Periods};
use crate::palette::ThemeId;
use crate::yaml::{Kind, Node, Value, parse_document};

#[path = "settings_organize.rs"]
mod organize;
pub use organize::{
    PomodoroProfile, check_sync_url, default_profiles as default_pomodoro_profiles, set_pomodoro_profiles,
    validate as validate_pomodoro_profiles,
};
#[path = "settings_ribbon.rs"]
mod ribbon;
pub use ribbon::set_ribbon;

/// The note font (`fontFamily`), as `noteStyle` maps it to a font stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontFamily {
    /// `Inter, sans-serif` (bundled).
    #[default]
    Inter,
    /// `-apple-system, BlinkMacSystemFont, sans-serif`.
    System,
    /// `Georgia, serif`.
    Serif,
}

impl FontFamily {
    pub fn id(self) -> &'static str {
        match self {
            FontFamily::Inter => "inter",
            FontFamily::System => "system",
            FontFamily::Serif => "serif",
        }
    }
}

/// The view newly opened notes start in (`defaultMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DefaultMode {
    /// Live preview.
    #[default]
    Write,
    Read,
}

impl DefaultMode {
    pub fn id(self) -> &'static str {
        match self {
            DefaultMode::Write => "write",
            DefaultMode::Read => "read",
        }
    }
}

/// How a reply is shown while it is written (`chatResponseStreaming`, T3
/// Code's `responseStreamingMode`, whose default is the same).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResponseStreaming {
    /// Each paragraph, list item or code block as soon as it is finished.
    #[default]
    Paragraph,
    /// Nothing until the reply is finished.
    Turn,
}

impl ResponseStreaming {
    pub fn id(self) -> &'static str {
        match self {
            ResponseStreaming::Paragraph => "paragraph",
            ResponseStreaming::Turn => "turn",
        }
    }
}

/// What Enter does while a reply runs (`chatFollowUp`, T3 Code's
/// `followUpBehavior`, whose default is the same): the message waits for
/// the reply to end, or goes into it now. ⌘↩ does the other for one message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowUp {
    Queue,
    #[default]
    Steer,
}

impl FollowUp {
    pub fn id(self) -> &'static str {
        match self {
            FollowUp::Queue => "queue",
            FollowUp::Steer => "steer",
        }
    }
}

/// Which key sends from the chat composer (`chatSendShortcut`, T3 Code's
/// `sendShortcut`): Enter, ⌘↩ once the prompt has more than one line, or ⌘↩ always.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SendShortcut {
    #[default]
    Enter,
    ModEnterMultiline,
    ModEnter,
}

impl SendShortcut {
    pub fn id(self) -> &'static str {
        match self {
            SendShortcut::Enter => "enter",
            SendShortcut::ModEnterMultiline => "mod-enter-multiline",
            SendShortcut::ModEnter => "mod-enter",
        }
    }

    /// Whether sending `prompt` needs ⌘ (T3's `composerRequiresModifier`).
    pub fn requires_modifier(self, prompt: &str) -> bool {
        match self {
            SendShortcut::Enter => false,
            SendShortcut::ModEnterMultiline => prompt.contains('\n'),
            SendShortcut::ModEnter => true,
        }
    }
}

/// How wide a chat's lane runs (`chatWidth`, T3 Code's chat width setting,
/// upstream 67eebaca2: `--chat-content-max-width` 46 rem, 72 rem, or the pane).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatWidth {
    /// 736 px.
    #[default]
    Comfortable,
    /// 1,152 px.
    Wide,
    /// The pane, less its gutters.
    Full,
}

impl ChatWidth {
    pub fn id(self) -> &'static str {
        match self {
            ChatWidth::Comfortable => "comfortable",
            ChatWidth::Wide => "wide",
            ChatWidth::Full => "full",
        }
    }

    /// The lane's widest, in pixels.
    pub fn max(self) -> f32 {
        match self {
            ChatWidth::Comfortable => 736.,
            ChatWidth::Wide => 1152.,
            ChatWidth::Full => f32::INFINITY,
        }
    }
}

/// How the chat writes times (`chatTimestampFormat`, T3 Code's
/// `timestampFormat`): the system's choice, or 12 or 24 hours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimestampFormat {
    #[default]
    Locale,
    Hours12,
    Hours24,
}

impl TimestampFormat {
    pub fn id(self) -> &'static str {
        match self {
            TimestampFormat::Locale => "locale",
            TimestampFormat::Hours12 => "12-hour",
            TimestampFormat::Hours24 => "24-hour",
        }
    }
}

/// How the composer's model button shows the effort
/// (`chatEffortDisplay`, T3 Code's Appearance → `effortDisplay`): the
/// level's name, or rising bars. Max is named either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffortDisplay {
    #[default]
    Label,
    Bars,
}

impl EffortDisplay {
    pub fn id(self) -> &'static str {
        match self {
            EffortDisplay::Label => "label",
            EffortDisplay::Bars => "bars",
        }
    }
}

/// `chatSettleAfterDays`' choices; 0 is never.
pub const SETTLE_CHOICES: [u32; 6] = [0, 1, 3, 7, 14, 30];

/// How a chat that needs you says so (`chatNotifyMode`, T3 Code's
/// notification setting; features audit P2 35).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatNotifyMode {
    /// A notification and the chime.
    #[default]
    Both,
    Notification,
    Sound,
    Off,
}

impl ChatNotifyMode {
    pub fn id(self) -> &'static str {
        match self {
            ChatNotifyMode::Both => "both",
            ChatNotifyMode::Notification => "notification",
            ChatNotifyMode::Sound => "sound",
            ChatNotifyMode::Off => "off",
        }
    }

    pub fn notifies(self) -> bool {
        matches!(self, ChatNotifyMode::Both | ChatNotifyMode::Notification)
    }

    pub fn chimes(self) -> bool {
        matches!(self, ChatNotifyMode::Both | ChatNotifyMode::Sound)
    }
}

/// The math switches (`math*` in `src/shared/settings.ts`), all on by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MathSwitches {
    /// `mathRendering`: formulas render in Live preview and Reading view.
    pub rendering: bool,
    pub snippets: bool,
    pub auto_expand: bool,
    /// `mathCompletion`: the `\command` list.
    pub completion: bool,
    /// `mathEditPreview` (only with `rendering`, as `MarkdownEditor` adds it).
    pub edit_preview: bool,
    pub pairs: bool,
    pub auto_fraction: bool,
    pub auto_subscript: bool,
    pub matrix_shortcuts: bool,
    pub tab_out: bool,
    pub bracket_matching: bool,
    pub selection_shortcuts: bool,
}

impl Default for MathSwitches {
    fn default() -> Self {
        MathSwitches {
            rendering: true,
            snippets: true,
            auto_expand: true,
            completion: true,
            edit_preview: true,
            pairs: true,
            auto_fraction: true,
            auto_subscript: true,
            matrix_shortcuts: true,
            tab_out: true,
            bracket_matching: true,
            selection_shortcuts: true,
        }
    }
}

/// The settings the native app applies.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: ThemeId,
    pub font_family: FontFamily,
    /// `--note-font-size`, px (12–24, whole pixels).
    pub font_size: f32,
    /// `--note-line-height`, a multiple of the font size (1.2–2, steps of .1).
    pub line_height: f32,
    /// `--note-measure` when `readable_width` is on, px (480–1100, steps of 20).
    pub line_width: f32,
    /// Off: the text column fills the pane (`--note-measure: 100%`).
    pub readable_width: bool,
    /// Off: list guides are transparent (`--note-list-guide`).
    pub indentation_guides: bool,
    /// `autoPair`: Markdown delimiter pairing.
    pub auto_pair: bool,
    pub default_mode: DefaultMode,
    pub math: MathSwitches,
    /// The file list's switches (`crate::` users: the explorer).
    pub show_markdown_extensions: bool,
    pub show_markdown_icons: bool,
    pub auto_reveal_files: bool,
    /// `previewTabs`: a plain open reuses the preview tab.
    pub preview_tabs: bool,
    /// Note creation (Settings → Notes & templates). Obsidian's creation
    /// settings supply these keys' defaults (`vault_ops::creation`).
    pub new_note_mode: NewNoteMode,
    /// Unique notes' folder; empty uses `inbox`.
    pub unique_folder: String,
    pub unique_format: String,
    pub unique_template: String,
    pub templates_folder: String,
    /// The named-note template.
    pub default_template: String,
    pub template_date_format: String,
    pub template_time_format: String,
    pub periodic_notes: Periods,
    /// Named notes and missing links.
    pub inbox: String,
    /// Settings → Calendar: weeks start on Monday (`calendarWeekStart`).
    pub calendar_monday: bool,
    /// Ask before creating a missing daily note (`calendarConfirmCreate`).
    pub calendar_confirm_create: bool,
    /// Dots on days with a daily note (`calendarNoteDots`).
    pub calendar_note_dots: bool,
    /// The Organize applets (`settings_organize.rs`): the Tasks applet's
    /// folder (`tasksFolder`) and the Pomodoro log's (`pomodoroFolder`).
    pub tasks_folder: String,
    pub pomodoro_folder: String,
    /// Settings → Notifications.
    pub system_notifications: bool,
    pub task_notifications: bool,
    pub notification_sound: bool,
    /// 0–100, steps of 5.
    pub notification_volume: f32,
    /// HH:MM when all-day tasks and date-only reminders come due.
    pub all_day_reminder_time: String,
    /// Settings → Pomodoro.
    pub pomodoro_profiles: Vec<PomodoroProfile>,
    pub pomodoro_profile: String,
    /// 2–8 focus sessions before a long break.
    pub pomodoro_long_break_every: f32,
    /// Settings → General, "Unload tabs not viewed for": minutes a hidden
    /// tab stays loaded after it was last seen; 0 never unloads
    /// (`unloadTabsAfter`, one of [`UNLOAD_CHOICES`]).
    pub unload_tabs_after: u32,
    /// Settings → Chat, "Claude compacts at" (`chatAutoCompact`): 0 is
    /// Claude's default, else one of [`AUTO_COMPACT_CHOICES`] tokens.
    pub chat_auto_compact: u32,
    /// Settings → Chat, "Tell me when a chat needs me" (`chatNotify`); off
    /// means [`ChatNotifyMode::Off`] unless `chatNotifyMode` says otherwise.
    pub chat_notify: bool,
    /// Settings → Chat, "When a chat needs me" (`chatNotifyMode`); `None`
    /// follows `chatNotify` (a file from before the choice).
    pub chat_notify_mode: Option<ChatNotifyMode>,
    /// Settings → Chat, "Name new chats for me" (`chatGeneratedTitles`): a
    /// new chat's title is generated from its first message (`chat_runtime::titles`).
    pub chat_generated_titles: bool,
    /// Settings → Chat, "While a reply is written" (`chatResponseStreaming`).
    pub chat_response_streaming: ResponseStreaming,
    /// Settings → Chat, "Chat width" (`chatWidth`).
    pub chat_width: ChatWidth,
    /// Settings → Chat, "Compact idle chats" (`chatIdleCompaction`, T3 Code's
    /// `idleCompaction`): `onReturn`, `beforeCacheExpires` or `off`; `None`
    /// when unset (the app's default, `chat::idle_compact`).
    pub chat_idle_compaction: Option<&'static str>,
    /// Settings → Chat, "While a reply runs, Enter" (`chatFollowUp`).
    pub chat_follow_up: FollowUp,
    /// Settings → Chat, "Send with" (`chatSendShortcut`).
    pub chat_send_shortcut: SendShortcut,
    /// Settings → Chat, "Skills in the / menu" (`chatShowSkillsInSlashMenu`,
    /// T3's `showSkillsInSlashMenu`); `$` lists them either way.
    pub chat_slash_skills: bool,
    /// Settings → Chat, "Settle idle chats after" (`chatSettleAfterDays`,
    /// T3's `sidebarAutoSettleAfterDays`): one of [`SETTLE_CHOICES`], 0 never.
    pub chat_settle_after_days: u32,
    /// Settings → Chat, "Time format" (`chatTimestampFormat`).
    pub chat_timestamps: TimestampFormat,
    /// Settings → Chat, "Effort shows as" (`chatEffortDisplay`).
    pub chat_effort_display: EffortDisplay,
    /// Settings → Chat, at a usage limit: resume at reset by default
    /// (`chatResumeLimited`, T3's `autoResumeLimitedThreads`), and snooze
    /// until then (`chatSnoozeLimited`, T3's `snoozeLimitedThreads`). Off.
    pub chat_resume_limited: bool,
    /// Settings → Chat, "Wrap code in replies" (`chatCodeWrap`, T3's
    /// `wordWrap`, on): a block's Wrap button still toggles it.
    pub chat_code_wrap: bool,
    /// Settings → Chat, "Fold chats at work into Working" (`chatWorkingShelf`,
    /// T3's `sidebarWorkingShelfEnabled`, on).
    pub chat_working_shelf: bool,
    /// Settings → Chat, "Sort chats by" last activity (`chatSortUpdated`,
    /// T3's `sidebarThreadSortOrder: updated`); off sorts by creation as before.
    pub chat_sort_updated: bool,
    pub chat_snooze_limited: bool,
    pub pomodoro_pause_between: bool,
    pub pomodoro_log: bool,
    pub pomodoro_widget: bool,
    /// Settings → Tasks.
    pub tasks_log: bool,
    pub tasks_sync: bool,
    pub tasks_sync_url: String,
    /// Settings → Code: where the Code applet creates files (`codeFolder`).
    pub code_folder: String,
    /// `artboardsFolder`: where new artboards go (the Artboard applet).
    pub artboards_folder: String,
    /// `libraryFolder`: where the Library applet looks for and creates libraries.
    pub library_folder: String,
    /// `feedsFolder`: the Feeds applet's Subscriptions note and saved articles.
    pub feeds_folder: String,
    /// `savedPagesFolder`: where the browser's Save page puts the notes it
    /// makes (native/README.md, Saving web pages).
    pub saved_pages_folder: String,
    /// `savedPageImages`: Save page downloads a page's images into the vault
    /// (an `attachments` folder beside the notes) instead of linking them.
    pub saved_page_images: bool,
    /// `searchByMeaning`: search also finds notes by meaning, with an
    /// embedding model on this Mac (docs/vault-embeddings.md).
    pub search_by_meaning: bool,
    /// `pianoFolder`: where the Piano applet saves recordings.
    pub piano_folder: String,
    /// Links and Files open code files in the Code applet (`openCodeInApplet`).
    pub open_code_in_applet: bool,
    /// Settings → Music: scores' pianos play on Synthogy Ivory
    /// (`musicIvory`), their orchestra on BBC Symphony Orchestra
    /// (`musicBbcSymphonyOrchestra`), when installed; else the built-in sound.
    pub music_ivory: bool,
    pub music_bbc: bool,
    /// … and their synths on Arturia Pigments (`musicPigments`).
    pub music_pigments: bool,
    /// Settings → Code, "Wrap long lines" (`codeWordWrap`; ⌥Z in the editor).
    pub code_word_wrap: bool,
    /// Settings → Code, "Language servers" (`codeLanguageServers`; ⌥L in
    /// the editor): completion, problems, hover and go to definition.
    pub code_language_servers: bool,
    /// Settings → Code, "Suggestions as you type" (`codeSuggestions`): the
    /// completion list opens by itself while typing; off, only ⌃Space opens it.
    pub code_suggestions: bool,
    /// Settings → Code, which language server each language uses, per
    /// surface (`codeServers`: `python=ty, python.notebook=pyright`; empty:
    /// automatic). Read by `code_lsp::ServerChoices`.
    pub code_servers: String,
    /// The ribbon's layout as the file lists it (`ribbon`); `None` when the
    /// key is missing ([`Settings::ribbon_layout`] gives the default).
    pub ribbon: Option<Vec<crate::ribbon::RibbonEntry>>,
}

impl Default for Settings {
    /// `defaultSettings`.
    fn default() -> Self {
        Settings {
            theme: ThemeId::SecondBrain,
            font_family: FontFamily::Inter,
            font_size: 16.,
            line_height: 1.5,
            line_width: 700.,
            readable_width: true,
            indentation_guides: true,
            auto_pair: true,
            default_mode: DefaultMode::Write,
            math: MathSwitches::default(),
            show_markdown_extensions: false,
            show_markdown_icons: false,
            auto_reveal_files: false,
            preview_tabs: true,
            new_note_mode: NewNoteMode::Unique,
            unique_folder: String::new(),
            unique_format: "YYYYMMDDHHmm".into(),
            unique_template: String::new(),
            templates_folder: "Templates".into(),
            default_template: String::new(),
            template_date_format: "YYYY-MM-DD".into(),
            template_time_format: "HH:mm".into(),
            periodic_notes: Periods::default(),
            inbox: "01 Inbox".into(),
            calendar_monday: false,
            calendar_confirm_create: true,
            calendar_note_dots: true,
            tasks_folder: "Tasks".into(),
            pomodoro_folder: "Pomodoro".into(),
            system_notifications: true,
            task_notifications: true,
            notification_sound: true,
            notification_volume: 60.,
            all_day_reminder_time: "09:00".into(),
            pomodoro_profiles: organize::default_profiles(),
            pomodoro_profile: "classic".into(),
            pomodoro_long_break_every: 4.,
            unload_tabs_after: 30,
            chat_auto_compact: 0,
            chat_response_streaming: ResponseStreaming::Paragraph,
            chat_width: ChatWidth::Comfortable,
            chat_idle_compaction: None,
            chat_follow_up: FollowUp::Steer,
            chat_send_shortcut: SendShortcut::Enter,
            chat_slash_skills: true,
            chat_settle_after_days: 3,
            chat_timestamps: TimestampFormat::Locale,
            chat_effort_display: EffortDisplay::Label,
            chat_resume_limited: false,
            chat_code_wrap: true,
            chat_working_shelf: true,
            chat_sort_updated: false,
            chat_snooze_limited: false,
            chat_notify: true,
            chat_notify_mode: None,
            chat_generated_titles: true,
            pomodoro_pause_between: false,
            pomodoro_log: true,
            pomodoro_widget: true,
            tasks_log: true,
            tasks_sync: false,
            tasks_sync_url: String::new(),
            code_folder: "Code".into(),
            artboards_folder: "Artboards".into(),
            library_folder: "Library".into(),
            feeds_folder: "Feeds".into(),
            saved_pages_folder: "Saved pages".into(),
            saved_page_images: false,
            search_by_meaning: false,
            piano_folder: "Piano".into(),
            open_code_in_applet: true,
            music_ivory: false,
            music_bbc: false,
            music_pigments: false,
            code_word_wrap: false,
            code_language_servers: true,
            code_suggestions: true,
            code_servers: String::new(),
            ribbon: None,
        }
    }
}

impl Settings {
    /// The ribbon to show: the file's layout, else the native default,
    /// completed (`crate::ribbon`).
    pub fn ribbon_layout(&self) -> Vec<crate::ribbon::RibbonEntry> {
        self.ribbon.as_deref().map_or_else(crate::ribbon::default_ribbon, crate::ribbon::complete)
    }
}

/// The boolean keys and their fields.
pub const BOOLEANS: &[(&str, fn(&mut Settings) -> &mut bool)] = &[
    ("readableWidth", |s| &mut s.readable_width),
    ("savedPageImages", |s| &mut s.saved_page_images),
    ("searchByMeaning", |s| &mut s.search_by_meaning),
    ("calendarConfirmCreate", |s| &mut s.calendar_confirm_create),
    ("calendarNoteDots", |s| &mut s.calendar_note_dots),
    ("openCodeInApplet", |s| &mut s.open_code_in_applet),
    ("musicIvory", |s| &mut s.music_ivory),
    ("musicBbcSymphonyOrchestra", |s| &mut s.music_bbc),
    ("musicPigments", |s| &mut s.music_pigments),
    ("codeWordWrap", |s| &mut s.code_word_wrap),
    ("codeLanguageServers", |s| &mut s.code_language_servers),
    ("codeSuggestions", |s| &mut s.code_suggestions),
    ("indentationGuides", |s| &mut s.indentation_guides),
    ("autoPair", |s| &mut s.auto_pair),
    ("mathRendering", |s| &mut s.math.rendering),
    ("mathSnippets", |s| &mut s.math.snippets),
    ("mathAutoExpand", |s| &mut s.math.auto_expand),
    ("mathCompletion", |s| &mut s.math.completion),
    ("mathEditPreview", |s| &mut s.math.edit_preview),
    ("mathPairs", |s| &mut s.math.pairs),
    ("mathAutoFraction", |s| &mut s.math.auto_fraction),
    ("mathAutoSubscript", |s| &mut s.math.auto_subscript),
    ("mathMatrixShortcuts", |s| &mut s.math.matrix_shortcuts),
    ("mathTabOut", |s| &mut s.math.tab_out),
    ("mathBracketMatching", |s| &mut s.math.bracket_matching),
    ("mathSelectionShortcuts", |s| &mut s.math.selection_shortcuts),
    ("showMarkdownExtensions", |s| &mut s.show_markdown_extensions),
    ("showMarkdownIcons", |s| &mut s.show_markdown_icons),
    ("autoRevealFiles", |s| &mut s.auto_reveal_files),
    ("previewTabs", |s| &mut s.preview_tabs),
    ("systemNotifications", |s| &mut s.system_notifications),
    ("taskNotifications", |s| &mut s.task_notifications),
    ("notificationSound", |s| &mut s.notification_sound),
    ("pomodoroPauseBetween", |s| &mut s.pomodoro_pause_between),
    ("pomodoroLog", |s| &mut s.pomodoro_log),
    ("pomodoroWidget", |s| &mut s.pomodoro_widget),
    ("tasksLog", |s| &mut s.tasks_log),
    ("tasksSync", |s| &mut s.tasks_sync),
    ("chatNotify", |s| &mut s.chat_notify),
    ("chatGeneratedTitles", |s| &mut s.chat_generated_titles),
    ("chatShowSkillsInSlashMenu", |s| &mut s.chat_slash_skills),
    ("chatResumeLimited", |s| &mut s.chat_resume_limited),
    ("chatCodeWrap", |s| &mut s.chat_code_wrap),
    ("chatWorkingShelf", |s| &mut s.chat_working_shelf),
    ("chatSortUpdated", |s| &mut s.chat_sort_updated),
    ("chatSnoozeLimited", |s| &mut s.chat_snooze_limited),
];

impl Settings {
    /// A boolean key's value (`None` for keys not in [`BOOLEANS`]).
    pub fn boolean(&self, key: &str) -> Option<bool> {
        let mut copy = self.clone();
        BOOLEANS.iter().find(|(name, _)| *name == key).map(|(_, field)| *field(&mut copy))
    }
}

impl Settings {
    /// How a chat that needs you says so: `chatNotifyMode`, else `chatNotify`.
    pub fn chat_notify_mode(&self) -> ChatNotifyMode {
        self.chat_notify_mode.unwrap_or(if self.chat_notify { ChatNotifyMode::Both } else { ChatNotifyMode::Off })
    }

    /// The text column's maximum width, or `None` for the pane's width.
    pub fn measure(&self) -> Option<f32> {
        self.readable_width.then_some(self.line_width)
    }
}

/// What a new settings file holds below its frontmatter (`patchSettingsDocument`).
pub const DEFAULT_BODY: &str = "\n# Workspace settings\n\nNote creation, templates, and periodic notes are configured below.\n";

/// The frontmatter's parts (`documentParts`): the YAML's byte range and
/// where the body starts.
struct Parts {
    yaml: std::ops::Range<usize>,
    body: usize,
}

/// `/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/`, or `None` without
/// frontmatter. Text that starts with `---` but doesn't close is an error,
/// as `documentParts` throws.
fn document_parts(text: &str) -> Result<Option<Parts>, String> {
    let start = if text.starts_with("---\n") {
        Some(4)
    } else if text.starts_with("---\r\n") {
        Some(5)
    } else {
        None
    };
    let found = start.and_then(|start| {
        // The lazy group ends at the first `\r?\n---` followed by a line
        // ending or the end of the text (`$` without the `m` flag).
        (start..text.len()).find_map(|at| {
            let rest = &text[at..];
            let newline = if rest.starts_with("\r\n") {
                2
            } else if rest.starts_with('\n') {
                1
            } else {
                return None;
            };
            let after = rest[newline..].strip_prefix("---")?;
            let close = if after.starts_with("\r\n") {
                2
            } else if after.starts_with('\n') {
                1
            } else if after.is_empty() {
                0
            } else {
                return None;
            };
            Some(Parts { yaml: start..at, body: at + newline + 3 + close })
        })
    });
    if text.starts_with("---") && found.is_none() {
        return Err("Settings frontmatter is incomplete. Close its YAML block with ---.".into());
    }
    Ok(found)
}

const INVALID_YAML: &str = "Settings must begin with valid YAML properties. Fix .second-brain/settings.md and try again.";

/// The frontmatter's top-level map, parsed (`parseDocument(front?.[1] || '{}')`).
fn top_map(text: &str, parts: Option<&Parts>) -> Result<Option<Node>, String> {
    let yaml = parts.map(|parts| &text[parts.yaml.clone()]).filter(|yaml| !yaml.is_empty()).unwrap_or("{}");
    let document = parse_document(yaml);
    if document.threw || document.problems {
        return Err(INVALID_YAML.into());
    }
    match document.contents {
        Some(node @ Node { kind: Kind::Map { .. }, .. }) => Ok(Some(node)),
        _ => Err(INVALID_YAML.into()),
    }
}

/// A scalar's value; `None` for collections and for a key without a value.
fn scalar(node: Option<&Node>) -> Option<&Value> {
    match &node?.kind {
        Kind::Scalar { value, .. } => Some(value),
        _ => None,
    }
}

/// `Schema.Number` plus the range and step `validateSettingsPatch` checks.
/// `unloadChoices`: Never, 15 and 30 minutes, 1 and 4 hours.
pub const UNLOAD_CHOICES: [u32; 5] = [0, 15, 30, 60, 240];

/// `chatAutoCompact`'s choices, as the Electron dialog offers them.
pub const AUTO_COMPACT_CHOICES: [u32; 8] = [0, 100_000, 150_000, 200_000, 300_000, 500_000, 750_000, 1_000_000];

fn number(key: &str, node: Option<&Node>, min: f64, max: f64, step: f64) -> Result<f32, String> {
    let message = || format!("{key} must be between {min} and {max}, in steps of {step}.");
    match scalar(node) {
        Some(Value::Num(value))
            if value.is_finite() && *value >= min && *value <= max && (value / step - (value / step).round()).abs() <= 0.00001 =>
        {
            Ok(*value as f32)
        }
        Some(Value::Num(_)) => Err(message()),
        _ => Err(format!("{key} must be a number.")),
    }
}

fn boolean(key: &str, node: Option<&Node>) -> Result<bool, String> {
    match scalar(node) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(format!("{key} must be true or false.")),
    }
}

fn text_value(node: Option<&Node>) -> Option<&str> {
    match scalar(node) {
        Some(Value::Str(text)) => Some(text),
        _ => None,
    }
}

/// The text keys of note creation and their fields.
pub const TEXTS: &[(&str, fn(&mut Settings) -> &mut String)] = &[
    ("uniqueFolder", |s| &mut s.unique_folder),
    ("uniqueFormat", |s| &mut s.unique_format),
    ("uniqueTemplate", |s| &mut s.unique_template),
    ("templatesFolder", |s| &mut s.templates_folder),
    ("defaultTemplate", |s| &mut s.default_template),
    ("templateDateFormat", |s| &mut s.template_date_format),
    ("templateTimeFormat", |s| &mut s.template_time_format),
    ("inbox", |s| &mut s.inbox),
    ("tasksFolder", |s| &mut s.tasks_folder),
    ("pomodoroFolder", |s| &mut s.pomodoro_folder),
    ("pomodoroProfile", |s| &mut s.pomodoro_profile),
    ("allDayReminderTime", |s| &mut s.all_day_reminder_time),
    ("tasksSyncUrl", |s| &mut s.tasks_sync_url),
    ("codeFolder", |s| &mut s.code_folder),
    ("codeServers", |s| &mut s.code_servers),
    ("artboardsFolder", |s| &mut s.artboards_folder),
    ("libraryFolder", |s| &mut s.library_folder),
    ("feedsFolder", |s| &mut s.feeds_folder),
    ("savedPagesFolder", |s| &mut s.saved_pages_folder),
    ("pianoFolder", |s| &mut s.piano_folder),
];

impl Settings {
    /// A text key's value (`None` for keys not in [`TEXTS`]).
    pub fn text(&self, key: &str) -> Option<String> {
        let mut copy = self.clone();
        TEXTS.iter().find(|(name, _)| *name == key).map(|(_, field)| field(&mut copy).clone())
    }
}

/// `PeriodSchema` inside `periodicNotes`: every kind, each with all four
/// fields of the right type.
fn periods(node: Option<&Node>) -> Result<Periods, String> {
    let message = || {
        "periodicNotes must give daily, weekly, monthly, quarterly and yearly rules, each with enabled (true or false) and folder, format and template (text).".to_owned()
    };
    let Some(Node { kind: Kind::Map { items, .. }, .. }) = node else { return Err(message()) };
    let get = |items: &[crate::yaml::Pair], key: &str| -> Option<Node> {
        items
            .iter()
            .find(|pair| matches!(scalar(Some(&pair.key)), Some(Value::Str(name)) if name == key))
            .and_then(|pair| pair.value.clone())
    };
    let mut rules = Periods::default();
    for kind in PeriodKind::ALL {
        let Some(Node { kind: Kind::Map { items: fields, .. }, .. }) = get(items, kind.id()) else { return Err(message()) };
        let text = |key: &str| get(&fields, key).and_then(|node| text_value(Some(&node)).map(str::to_owned)).ok_or_else(message);
        let enabled = match get(&fields, "enabled").as_ref().and_then(|node| scalar(Some(node))) {
            Some(Value::Bool(value)) => *value,
            _ => return Err(message()),
        };
        *rules.get_mut(kind) = PeriodSettings { enabled, folder: text("folder")?, format: text("format")?, template: text("template")? };
    }
    Ok(rules)
}

/// `readSettingsDocument`, for the keys of [`Settings`]: missing keys take
/// their defaults, and a value of the wrong type or out of range fails the
/// whole read, as the schema's decode throws. (Electron also validates every
/// other key; this reader ignores the ones it doesn't use.)
pub fn read_settings(text: &str) -> Result<Settings, String> {
    read_settings_over(text, Settings::default())
}

/// [`read_settings`] over `base` rather than the defaults: the keys the
/// file sets replace `base`'s (`{ ...defaultSettings, ...inherited, ...file }`,
/// with Obsidian's creation settings as `inherited`).
pub fn read_settings_over(text: &str, base: Settings) -> Result<Settings, String> {
    let parts = document_parts(text)?;
    let mut settings = base;
    let Some(map) = top_map(text, parts.as_ref())? else { return Ok(settings) };
    let Kind::Map { items, .. } = &map.kind else { return Ok(settings) };
    for pair in items {
        let Some(Value::Str(key)) = scalar(Some(&pair.key)) else { continue };
        // A key without a value reads as null, which no field accepts.
        let node = pair.value.as_ref();
        match key.as_str() {
            "theme" => {
                settings.theme = text_value(node)
                    .and_then(ThemeId::from_id)
                    .ok_or_else(|| "theme must be one of second-brain, tokyo-night, gruvbox, solarized.".to_owned())?
            }
            "fontFamily" => {
                settings.font_family = match text_value(node) {
                    Some("inter") => FontFamily::Inter,
                    Some("system") => FontFamily::System,
                    Some("serif") => FontFamily::Serif,
                    _ => return Err("fontFamily must be inter, system or serif.".into()),
                }
            }
            "fontSize" => settings.font_size = number(key, node, 12., 24., 1.)?,
            "lineHeight" => settings.line_height = number(key, node, 1.2, 2., 0.1)?,
            "lineWidth" => settings.line_width = number(key, node, 480., 1100., 20.)?,
            "calendarWeekStart" => {
                settings.calendar_monday = match text_value(node) {
                    Some("sunday") => false,
                    Some("monday") => true,
                    _ => return Err("calendarWeekStart must be sunday or monday.".into()),
                }
            }
            "defaultMode" => {
                settings.default_mode = match text_value(node) {
                    Some("write") => DefaultMode::Write,
                    Some("read") => DefaultMode::Read,
                    _ => return Err("defaultMode must be write or read.".into()),
                }
            }
            "newNoteMode" => {
                settings.new_note_mode = match text_value(node) {
                    Some("unique") => NewNoteMode::Unique,
                    Some("named") => NewNoteMode::Named,
                    _ => return Err("newNoteMode must be unique or named.".into()),
                }
            }
            "periodicNotes" => settings.periodic_notes = periods(node)?,
            "notificationVolume" => settings.notification_volume = number(key, node, 0., 100., 5.)?,
            "pomodoroLongBreakEvery" => settings.pomodoro_long_break_every = number(key, node, 2., 8., 1.)?,
            "unloadTabsAfter" => {
                settings.unload_tabs_after = match scalar(node) {
                    Some(Value::Num(value)) if UNLOAD_CHOICES.iter().any(|choice| *choice as f64 == *value) => *value as u32,
                    _ => return Err("unloadTabsAfter must be 0, 15, 30, 60 or 240 minutes.".into()),
                }
            }
            "chatWidth" => {
                settings.chat_width = match text_value(node) {
                    Some("comfortable") => ChatWidth::Comfortable,
                    Some("wide") => ChatWidth::Wide,
                    Some("full") => ChatWidth::Full,
                    _ => return Err("chatWidth must be comfortable, wide or full.".into()),
                }
            }
            "chatNotifyMode" => {
                settings.chat_notify_mode = Some(match text_value(node) {
                    Some("both") => ChatNotifyMode::Both,
                    Some("notification") => ChatNotifyMode::Notification,
                    Some("sound") => ChatNotifyMode::Sound,
                    Some("off") => ChatNotifyMode::Off,
                    _ => return Err("chatNotifyMode must be both, notification, sound or off.".into()),
                })
            }
            "chatResponseStreaming" => {
                settings.chat_response_streaming = match text_value(node) {
                    Some("paragraph") => ResponseStreaming::Paragraph,
                    Some("turn") => ResponseStreaming::Turn,
                    _ => return Err("chatResponseStreaming must be paragraph or turn.".into()),
                }
            }
            "chatIdleCompaction" => {
                settings.chat_idle_compaction = match text_value(node) {
                    Some("onReturn") => Some("onReturn"),
                    Some("beforeCacheExpires") => Some("beforeCacheExpires"),
                    Some("off") => Some("off"),
                    _ => return Err("chatIdleCompaction must be onReturn, beforeCacheExpires or off.".into()),
                }
            }
            "chatFollowUp" => {
                settings.chat_follow_up = match text_value(node) {
                    Some("queue") => FollowUp::Queue,
                    Some("steer") => FollowUp::Steer,
                    _ => return Err("chatFollowUp must be queue or steer.".into()),
                }
            }
            "chatSendShortcut" => {
                settings.chat_send_shortcut = match text_value(node) {
                    Some("enter") => SendShortcut::Enter,
                    Some("mod-enter-multiline") => SendShortcut::ModEnterMultiline,
                    Some("mod-enter") => SendShortcut::ModEnter,
                    _ => return Err("chatSendShortcut must be enter, mod-enter-multiline or mod-enter.".into()),
                }
            }
            "chatEffortDisplay" => {
                settings.chat_effort_display = match text_value(node) {
                    Some("label") => EffortDisplay::Label,
                    Some("bars") => EffortDisplay::Bars,
                    _ => return Err("chatEffortDisplay must be label or bars.".into()),
                }
            }
            "chatTimestampFormat" => {
                settings.chat_timestamps = match text_value(node) {
                    Some("locale") => TimestampFormat::Locale,
                    Some("12-hour") => TimestampFormat::Hours12,
                    Some("24-hour") => TimestampFormat::Hours24,
                    _ => return Err("chatTimestampFormat must be locale, 12-hour or 24-hour.".into()),
                }
            }
            "chatSettleAfterDays" => {
                settings.chat_settle_after_days = match scalar(node) {
                    Some(Value::Num(value)) if SETTLE_CHOICES.iter().any(|c| *c as f64 == *value) => *value as u32,
                    _ => return Err("chatSettleAfterDays must be 0 (never), 1, 3, 7, 14 or 30 days.".into()),
                }
            }
            "chatAutoCompact" => {
                settings.chat_auto_compact = match scalar(node) {
                    Some(Value::Num(value)) if *value == 0. || (*value >= 100_000. && *value <= 1_000_000. && value.fract() == 0.) => {
                        *value as u32
                    }
                    _ => return Err("chatAutoCompact must be 0, or between 100,000 and 1,000,000 tokens.".into()),
                }
            }
            "pomodoroProfiles" => settings.pomodoro_profiles = organize::profiles(node)?,
            "allDayReminderTime" => settings.all_day_reminder_time = organize::all_day_time(node)?,
            "tasksSyncUrl" => settings.tasks_sync_url = organize::sync_url(node)?,
            // Unlike the schema, a malformed ribbon doesn't refuse the file: it
            // reads as missing (the default), and the next save replaces it.
            "ribbon" => settings.ribbon = ribbon::read(node).ok(),
            _ => {
                if let Some((_, field)) = BOOLEANS.iter().find(|(name, _)| name == key) {
                    *field(&mut settings) = boolean(key, node)?;
                } else if let Some((_, field)) = TEXTS.iter().find(|(name, _)| name == key) {
                    *field(&mut settings) = text_value(node).ok_or_else(|| format!("{key} must be text."))?.to_owned();
                }
            }
        }
    }
    Ok(settings)
}

/// A value the Settings dialog saves.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    Number(f64),
    /// An identifier such as `tokyo-night` (always a plain YAML scalar).
    Id(&'static str),
    /// Text such as a folder or a format, written plain when that reads
    /// back as the same text, else double-quoted (the `yaml` package's choice).
    Text(String),
}

impl SettingValue {
    /// As YAML: `true`, `1.7`, `tokyo-night`.
    fn yaml(&self) -> String {
        match self {
            SettingValue::Bool(value) => value.to_string(),
            // Range steps give floats such as 1.7000000000000002.
            SettingValue::Number(value) => crate::frontmatter::js_number((value * 1e9).round() / 1e9),
            SettingValue::Id(id) => (*id).to_owned(),
            SettingValue::Text(text) => yaml_string(text),
        }
    }
}

/// A string as the `yaml` package writes it: plain when that reads back as
/// the same string, else double-quoted.
pub fn yaml_string(value: &str) -> String {
    let plain = !value.is_empty()
        && value == value.trim()
        && !value.starts_with(['-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'])
        && !value.contains(": ")
        && !value.contains(" #")
        && !value.contains(['\n', '\r', '\t'])
        && !value.ends_with(':')
        && !matches!(value.to_lowercase().as_str(), "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~")
        && value.parse::<f64>().is_err();
    let written = if plain { value.to_owned() } else { crate::frontmatter::json_string(value) };
    // Whatever YAML would read differently goes quoted.
    match parse_document(&format!("k: {written}")).contents.map(|node| node.kind) {
        Some(Kind::Map { items, .. })
            if items.len() == 1 && matches!(scalar(items[0].value.as_ref()), Some(Value::Str(text)) if text == value) =>
        {
            written
        }
        _ => crate::frontmatter::json_string(value),
    }
}

/// The settings text with `periodicNotes` set to `rules`, written as the
/// Electron app writes it (a block map of block maps): the existing block is
/// replaced, or the block goes at the end of the frontmatter.
pub fn set_periodic_notes(text: &str, rules: &Periods) -> Result<String, String> {
    let mut block = String::from("periodicNotes:\n");
    for kind in PeriodKind::ALL {
        let rule = rules.get(kind);
        block.push_str(&format!(
            "  {}:\n    enabled: {}\n    folder: {}\n    format: {}\n    template: {}\n",
            kind.id(),
            rule.enabled,
            yaml_string(&rule.folder),
            yaml_string(&rule.format),
            yaml_string(&rule.template)
        ));
    }
    read_settings(text)?;
    let parts = document_parts(text)?;
    let out = match parts {
        None => format!("---\n{block}---\n{}", if text.is_empty() { DEFAULT_BODY } else { text }),
        Some(parts) => {
            let yaml = &text[parts.yaml.clone()];
            let eol = if text[..parts.yaml.start].ends_with("\r\n") { "\r\n" } else { "\n" };
            let block = block.replace('\n', eol);
            let lines: Vec<&str> = yaml.split_inclusive('\n').collect();
            let yaml = match lines.iter().position(|line| line.starts_with("periodicNotes:")) {
                Some(start) => {
                    let mut end = start + 1;
                    while end < lines.len() && (lines[end].starts_with([' ', '\t']) || lines[end].trim().is_empty()) {
                        end += 1;
                    }
                    // The YAML's range ends before the closing line's line break.
                    let block = if end == lines.len() { block.trim_end_matches(['\n', '\r']) } else { block.as_str() };
                    format!("{}{block}{}", lines[..start].concat(), lines[end..].concat())
                }
                None if yaml.is_empty() => block.trim_end_matches(['\n', '\r']).to_owned(),
                None => format!("{yaml}{eol}{}", block.trim_end_matches(['\n', '\r'])),
            };
            let body = &text[parts.body..];
            format!(
                "{}{yaml}{}{}",
                &text[..parts.yaml.start],
                &text[parts.yaml.end..parts.body],
                if body.is_empty() { DEFAULT_BODY } else { body }
            )
        }
    };
    let read = read_settings(&out)?;
    if &read.periodic_notes != rules {
        return Err("The periodic note settings couldn’t be written. Edit .second-brain/settings.md by hand.".into());
    }
    Ok(out)
}

/// The settings text with `theme` set (see [`set_property`]).
pub fn set_theme(text: &str, theme: ThemeId) -> Result<String, String> {
    set_property(text, "theme", &SettingValue::Id(theme.id()))
}

/// The settings text with `key` set, as `patchSettingsDocument` saves a
/// one-key patch, but editing only that property: its value is replaced,
/// or the property is added at the end of the frontmatter, and every other
/// byte is kept. Without frontmatter, one is added above the text; an empty
/// file gets the default body, as does an empty body. The result must read
/// back ([`read_settings`]), so a value out of range is refused with the
/// schema's message.
pub fn set_property(text: &str, key: &str, value: &SettingValue) -> Result<String, String> {
    let out = patch(text, key, &value.yaml())?;
    read_settings(&out)?;
    Ok(out)
}

fn patch(text: &str, key: &str, yaml: &str) -> Result<String, String> {
    let parts = document_parts(text)?;
    let map = top_map(text, parts.as_ref())?;
    let Some(parts) = parts else {
        let body = if text.is_empty() { DEFAULT_BODY } else { text };
        return Ok(format!("---\n{key}: {yaml}\n---\n{body}"));
    };
    let mut out = String::with_capacity(text.len() + 32);
    // A flow map (`{ … }`, which the Electron app writes for a vault it gave
    // settings from nothing): values are replaced in place, new keys go
    // after the last one, and text with flow indicators is quoted.
    let flow =
        matches!(map.as_ref().map(|map| &map.kind), Some(Kind::Map { flow: true, .. })) && !text[parts.yaml.clone()].trim().is_empty();
    let quoted;
    let yaml = if flow && !yaml.starts_with('"') && yaml.contains([',', '[', ']', '{', '}']) {
        quoted = crate::frontmatter::json_string(yaml);
        quoted.as_str()
    } else {
        yaml
    };
    let existing = match map.as_ref().map(|map| &map.kind) {
        Some(Kind::Map { items, .. }) => items.iter().find(|pair| matches!(scalar(Some(&pair.key)), Some(Value::Str(name)) if name == key)),
        _ => None,
    };
    match existing {
        Some(pair) => {
            let range = match &pair.value {
                Some(value) => parts.yaml.start + value.range[0]..parts.yaml.start + value.range[1],
                // `theme:` with nothing after it: the value goes after the colon.
                None => {
                    let end = parts.yaml.start + pair.key.range[2];
                    let colon = text[end..].find(':').map_or(end, |at| end + at + 1);
                    colon..colon
                }
            };
            // An empty value sits right after the colon.
            let space = if text[..range.start].ends_with(':') { " " } else { "" };
            out.push_str(&text[..range.start]);
            out.push_str(space);
            out.push_str(yaml);
            out.push_str(&text[range.end..]);
        }
        None if flow => {
            let yaml_start = parts.yaml.start;
            let column = |at: usize| at - text[..at].rfind('\n').map_or(0, |n| n + 1);
            let items = match map.as_ref().map(|map| &map.kind) {
                Some(Kind::Map { items, .. }) => items.as_slice(),
                _ => &[],
            };
            match items.last() {
                Some(last) => {
                    let end = yaml_start + last.value.as_ref().map_or(last.key.range[1], |value| value.range[1]);
                    let indent = " ".repeat(column(yaml_start + last.key.range[0]));
                    out.push_str(&format!("{},\n{indent}{key}: {yaml}{}", &text[..end], &text[end..]));
                }
                None => {
                    let close = yaml_start + map.as_ref().map_or(0, |map| map.range[1]).saturating_sub(1);
                    out.push_str(&format!("{}\n  {key}: {yaml}\n{}", &text[..close], &text[close..]));
                }
            }
        }
        None => {
            let eol = if text[..parts.yaml.start].ends_with("\r\n") { "\r\n" } else { "\n" };
            let at = parts.yaml.end;
            out.push_str(&text[..at]);
            if at > parts.yaml.start {
                out.push_str(eol);
            }
            out.push_str(key);
            out.push_str(": ");
            out.push_str(yaml);
            out.push_str(&text[at..]);
        }
    }
    let body_start = out.len() - (text.len() - parts.body);
    if body_start == out.len() {
        out.push_str(DEFAULT_BODY);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_bare_files_take_the_defaults() {
        assert_eq!(read_settings("").unwrap(), Settings::default());
        assert_eq!(read_settings("# Notes\n\nNo frontmatter.\n").unwrap(), Settings::default());
        assert_eq!(read_settings("---\n\n---\nbody").unwrap(), Settings::default());
        assert_eq!(Settings::default().measure(), Some(700.));
    }

    #[test]
    fn reads_appearance_keys() {
        let text = "---\ntheme: tokyo-night\nfontFamily: serif\nfontSize: 18\nlineHeight: 1.7\nlineWidth: 820\nreadableWidth: false\nindentationGuides: false\ninbox: 01 Inbox\nribbon:\n  - id: search\n    visible: true\n---\n# Workspace settings\n";
        let settings = read_settings(text).unwrap();
        assert_eq!(settings.theme, ThemeId::TokyoNight);
        assert_eq!(settings.font_family, FontFamily::Serif);
        assert_eq!(settings.font_size, 18.);
        assert!((settings.line_height - 1.7).abs() < 1e-6);
        assert_eq!(settings.line_width, 820.);
        assert!(!settings.readable_width);
        assert!(!settings.indentation_guides);
        assert_eq!(settings.measure(), None);
        // CRLF files and quoted strings.
        let crlf = read_settings("---\r\ntheme: \"gruvbox\"\r\nfontSize: 12\r\n---\r\nbody\r\n").unwrap();
        assert_eq!((crlf.theme, crlf.font_size), (ThemeId::Gruvbox, 12.));
    }

    #[test]
    fn reads_chat_effort_display() {
        assert_eq!(Settings::default().chat_effort_display, EffortDisplay::Label);
        assert_eq!(read_settings("---\nchatEffortDisplay: bars\n---\n").unwrap().chat_effort_display, EffortDisplay::Bars);
        assert!(read_settings("---\nchatEffortDisplay: dots\n---\n").unwrap_err().contains("chatEffortDisplay"));
    }

    #[test]
    fn reads_chat_width() {
        assert_eq!(Settings::default().chat_width, ChatWidth::Comfortable);
        assert_eq!(read_settings("---\nchatWidth: wide\n---\n").unwrap().chat_width, ChatWidth::Wide);
        assert!(read_settings("---\nchatWidth: huge\n---\n").unwrap_err().contains("chatWidth"));
    }

    #[test]
    fn reads_chat_notify_mode() {
        assert_eq!(Settings::default().chat_notify_mode(), ChatNotifyMode::Both);
        assert_eq!(read_settings("---\nchatNotify: false\n---\n").unwrap().chat_notify_mode(), ChatNotifyMode::Off);
        assert_eq!(
            read_settings("---\nchatNotify: false\nchatNotifyMode: sound\n---\n").unwrap().chat_notify_mode(),
            ChatNotifyMode::Sound
        );
        assert!(read_settings("---\nchatNotifyMode: loud\n---\n").unwrap_err().contains("chatNotifyMode"));
    }

    #[test]
    fn reads_chat_response_streaming() {
        assert_eq!(Settings::default().chat_response_streaming, ResponseStreaming::Paragraph);
        assert_eq!(read_settings("---\nchatResponseStreaming: turn\n---\n").unwrap().chat_response_streaming, ResponseStreaming::Turn);
        assert!(read_settings("---\nchatResponseStreaming: tokens\n---\n").unwrap_err().contains("chatResponseStreaming"));
    }

    #[test]
    fn reads_the_chat_composer_and_list_settings() {
        let d = Settings::default();
        assert_eq!(
            (d.chat_follow_up, d.chat_send_shortcut, d.chat_slash_skills, d.chat_settle_after_days, d.chat_timestamps),
            (FollowUp::Steer, SendShortcut::Enter, true, 3, TimestampFormat::Locale)
        );
        let s = read_settings("---\nchatFollowUp: queue\nchatSendShortcut: mod-enter-multiline\nchatShowSkillsInSlashMenu: false\nchatSettleAfterDays: 0\nchatTimestampFormat: 24-hour\n---\n").unwrap();
        assert_eq!(
            (s.chat_follow_up, s.chat_send_shortcut, s.chat_slash_skills, s.chat_settle_after_days, s.chat_timestamps),
            (FollowUp::Queue, SendShortcut::ModEnterMultiline, false, 0, TimestampFormat::Hours24)
        );
        assert!(read_settings("---\nchatFollowUp: later\n---\n").unwrap_err().contains("chatFollowUp"));
        assert!(read_settings("---\nchatSettleAfterDays: 2\n---\n").unwrap_err().contains("chatSettleAfterDays"));
        assert!(SendShortcut::ModEnterMultiline.requires_modifier("a\nb") && !SendShortcut::ModEnterMultiline.requires_modifier("a"));
    }

    #[test]
    fn reads_chat_idle_compaction() {
        assert_eq!(Settings::default().chat_idle_compaction, None);
        assert_eq!(
            read_settings("---\nchatIdleCompaction: beforeCacheExpires\n---\n").unwrap().chat_idle_compaction,
            Some("beforeCacheExpires")
        );
        assert_eq!(
            read_settings("---\nchatIdleCompaction: soon\n---\n").unwrap_err(),
            "chatIdleCompaction must be onReturn, beforeCacheExpires or off."
        );
    }

    #[test]
    fn reads_chat_auto_compact() {
        assert_eq!(Settings::default().chat_auto_compact, 0);
        assert_eq!(read_settings("---\nchatAutoCompact: 200000\n---\n").unwrap().chat_auto_compact, 200_000);
        assert_eq!(
            read_settings("---\nchatAutoCompact: 5000\n---\n").unwrap_err(),
            "chatAutoCompact must be 0, or between 100,000 and 1,000,000 tokens."
        );
    }

    #[test]
    fn reads_unload_tabs_after() {
        assert_eq!(Settings::default().unload_tabs_after, 30);
        assert_eq!(read_settings("---\nunloadTabsAfter: 0\n---\n").unwrap().unload_tabs_after, 0);
        assert_eq!(read_settings("---\nunloadTabsAfter: 240\n---\n").unwrap().unload_tabs_after, 240);
        for text in ["---\nunloadTabsAfter: 45\n---\n", "---\nunloadTabsAfter: soon\n---\n"] {
            assert_eq!(read_settings(text).unwrap_err(), "unloadTabsAfter must be 0, 15, 30, 60 or 240 minutes.");
        }
        let text = set_property("", "unloadTabsAfter", &SettingValue::Id("60")).unwrap();
        assert_eq!(read_settings(&text).unwrap().unload_tabs_after, 60);
    }

    #[test]
    fn rejects_what_the_schema_rejects() {
        for (text, needle) in [
            ("---\ntheme: dracula\n---\n", "theme must be"),
            ("---\ntheme: 3\n---\n", "theme must be"),
            ("---\nfontSize: 11\n---\n", "fontSize must be between 12 and 24"),
            ("---\nfontSize: 25\n---\n", "fontSize must be between"),
            ("---\nfontSize: 16.5\n---\n", "in steps of 1"),
            ("---\nfontSize: \"16\"\n---\n", "fontSize must be a number"),
            ("---\nfontSize:\n---\n", "fontSize must be a number"),
            ("---\nlineHeight: 1.25\n---\n", "lineHeight must be between 1.2 and 2"),
            ("---\nlineHeight: 2.1\n---\n", "lineHeight"),
            ("---\nlineWidth: 490\n---\n", "lineWidth must be between 480 and 1100, in steps of 20"),
            ("---\nreadableWidth: yes\n---\n", "readableWidth must be true or false"),
            ("---\nindentationGuides: 1\n---\n", "indentationGuides must be"),
            ("---\nfontFamily: mono\n---\n", "fontFamily must be"),
            ("---\ntheme: gruvbox\n", "incomplete"),
            ("---\ntheme: [\n---\n", "valid YAML"),
            ("---\n- a\n- b\n---\n", "valid YAML"),
            ("---\ntheme: gruvbox\ntheme: solarized\n---\n", "valid YAML"),
        ] {
            let error = read_settings(text).unwrap_err();
            assert!(error.contains(needle), "{text:?}: {error}");
        }
        // Steps are checked with the schema's tolerance: 1.2 + .1 * n.
        for value in ["1.2", "1.3", "1.4", "1.6", "1.9", "2"] {
            assert!(read_settings(&format!("---\nlineHeight: {value}\n---\n")).is_ok(), "{value}");
        }
    }

    #[test]
    fn sets_the_theme_and_keeps_everything_else() {
        let text = "---\n# Appearance\ntheme: gruvbox # chosen in Settings\nfontSize: 18\nribbon:\n  - id: search\n---\n\n# Workspace settings\n\nMy notes.\n";
        let out = set_theme(text, ThemeId::Solarized).unwrap();
        assert_eq!(out, text.replace("theme: gruvbox", "theme: solarized"));
        assert_eq!(read_settings(&out).unwrap().theme, ThemeId::Solarized);
        // Added at the end of the frontmatter when missing.
        let out = set_theme("---\nfontSize: 18\n---\nBody\n", ThemeId::TokyoNight).unwrap();
        assert_eq!(out, "---\nfontSize: 18\ntheme: tokyo-night\n---\nBody\n");
        let out = set_theme("---\r\nfontSize: 18\r\n---\r\nBody\r\n", ThemeId::TokyoNight).unwrap();
        assert_eq!(out, "---\r\nfontSize: 18\r\ntheme: tokyo-night\r\n---\r\nBody\r\n");
        // A key without a value.
        assert_eq!(set_theme("---\ntheme:\n---\nBody\n", ThemeId::Gruvbox).unwrap(), "---\ntheme: gruvbox\n---\nBody\n");
        // Empty frontmatter; a missing file; text without frontmatter.
        assert_eq!(set_theme("---\n\n---\nBody\n", ThemeId::Gruvbox).unwrap(), "---\ntheme: gruvbox\n---\nBody\n");
        assert_eq!(set_theme("", ThemeId::Gruvbox).unwrap(), format!("---\ntheme: gruvbox\n---\n{DEFAULT_BODY}"));
        assert_eq!(set_theme("Notes.\n", ThemeId::Gruvbox).unwrap(), "---\ntheme: gruvbox\n---\nNotes.\n");
        // An empty body gets the default body, as `patchSettingsDocument` gives it.
        assert_eq!(
            set_theme("---\nfontSize: 18\n---\n", ThemeId::Gruvbox).unwrap(),
            format!("---\nfontSize: 18\ntheme: gruvbox\n---\n{DEFAULT_BODY}")
        );
        // Unreadable settings are refused rather than rewritten.
        assert!(set_theme("---\nfontSize: [\n---\n", ThemeId::Gruvbox).is_err());
        assert!(set_theme("---\nfontSize: 18\n", ThemeId::Gruvbox).is_err());
        // A flow map is patched in place (the Electron app writes them).
        assert_eq!(
            set_theme("---\n{fontSize: 18}\n---\n", ThemeId::Gruvbox).unwrap(),
            format!("---\n{{fontSize: 18,\n theme: gruvbox}}\n---\n{DEFAULT_BODY}")
        );
        let flow = "---\n{\n  fontSize: 19,\n  theme: tokyo-night\n}\n---\n\n# Workspace settings\n";
        assert_eq!(set_theme(flow, ThemeId::Gruvbox).unwrap(), flow.replace("tokyo-night", "gruvbox"));
        let out = set_property(flow, "pomodoroWidget", &SettingValue::Bool(false)).unwrap();
        assert_eq!(out, flow.replace("theme: tokyo-night\n}", "theme: tokyo-night,\n  pomodoroWidget: false\n}"));
        let out = set_property(flow, "inbox", &SettingValue::Text("Notes, misc".into())).unwrap();
        assert!(out.contains("  inbox: \"Notes, misc\"\n}"), "{out}");
        assert_eq!(read_settings(&out).unwrap().inbox, "Notes, misc");
        // Every theme round-trips.
        for theme in ThemeId::ALL {
            assert_eq!(read_settings(&set_theme(text, theme).unwrap()).unwrap().theme, theme);
        }
    }

    #[test]
    fn reads_editor_math_and_file_keys() {
        let text = "---\nautoPair: false\ndefaultMode: read\nmathRendering: false\nmathTabOut: false\nshowMarkdownExtensions: true\nautoRevealFiles: true\n---\n";
        let settings = read_settings(text).unwrap();
        assert!(!settings.auto_pair);
        assert_eq!(settings.default_mode, DefaultMode::Read);
        assert!(!settings.math.rendering && !settings.math.tab_out && settings.math.snippets);
        assert!(settings.show_markdown_extensions && settings.auto_reveal_files && !settings.show_markdown_icons);
        assert_eq!(settings.boolean("mathTabOut"), Some(false));
        assert_eq!(settings.boolean("fontSize"), None);
        assert!(read_settings("---\ndefaultMode: source\n---\n").unwrap_err().contains("defaultMode"));
        let calendar =
            read_settings("---\ncalendarWeekStart: monday\ncalendarConfirmCreate: false\ncalendarNoteDots: false\n---\n").unwrap();
        assert!(calendar.calendar_monday && !calendar.calendar_confirm_create && !calendar.calendar_note_dots);
        assert!(read_settings("---\ncalendarWeekStart: wrong\n---\n").unwrap_err().contains("calendarWeekStart"));
        let defaults = read_settings("# Workspace settings\n").unwrap();
        assert!(!defaults.calendar_monday && defaults.calendar_confirm_create && defaults.calendar_note_dots);
        assert!(read_settings("---\nmathPairs: 0\n---\n").unwrap_err().contains("mathPairs must be true or false"));
    }

    #[test]
    fn patches_one_key_of_any_kind() {
        let text = "---\ntheme: gruvbox\n---\nBody\n";
        assert_eq!(set_property(text, "fontSize", &SettingValue::Number(18.)).unwrap(), "---\ntheme: gruvbox\nfontSize: 18\n---\nBody\n");
        // Range arithmetic is rounded to what the slider shows.
        let out = set_property(text, "lineHeight", &SettingValue::Number(1.2 + 0.1 * 5.)).unwrap();
        assert!(out.contains("lineHeight: 1.7\n"), "{out}");
        let out = set_property(&out, "lineHeight", &SettingValue::Number(2.)).unwrap();
        assert!(out.contains("lineHeight: 2\n") && !out.contains("1.7"), "{out}");
        assert!(set_property(text, "autoPair", &SettingValue::Bool(false)).unwrap().contains("autoPair: false\n"));
        assert!(set_property(text, "defaultMode", &SettingValue::Id("read")).unwrap().contains("defaultMode: read\n"));
        // Out of range: the schema's message, and nothing to write.
        assert_eq!(
            set_property(text, "fontSize", &SettingValue::Number(30.)).unwrap_err(),
            "fontSize must be between 12 and 24, in steps of 1."
        );
        assert!(set_property(text, "lineWidth", &SettingValue::Number(490.)).is_err());
    }

    #[test]
    fn reads_note_creation_keys() {
        let text = "---\nnewNoteMode: named\nuniqueFolder: Inbox/Zettels\nuniqueFormat: YYYYMMDDHHmmss\nuniqueTemplate: Templates/Unique.md\ninbox: \"01 Inbox\"\nperiodicNotes:\n  daily:\n    enabled: false\n    folder: Personal/Journal\n    format: YYYY/MM/YYYY-MM-DD\n    template: \"\"\n  weekly:\n    enabled: true\n    folder: Reviews\n    format: gggg-[W]ww\n    template: Templates/Week.md\n  monthly:\n    enabled: false\n    folder: Journal/Monthly\n    format: YYYY-MM\n    template: \"\"\n  quarterly:\n    enabled: false\n    folder: Journal/Quarterly\n    format: YYYY-[Q]Q\n    template: \"\"\n  yearly:\n    enabled: false\n    folder: Journal/Yearly\n    format: YYYY\n    template: \"\"\n---\n";
        let settings = read_settings(text).unwrap();
        assert_eq!(settings.new_note_mode, NewNoteMode::Named);
        assert_eq!(settings.unique_folder, "Inbox/Zettels");
        assert_eq!(settings.unique_format, "YYYYMMDDHHmmss");
        assert_eq!(settings.text("uniqueTemplate").as_deref(), Some("Templates/Unique.md"));
        assert_eq!(settings.inbox, "01 Inbox");
        assert_eq!(settings.templates_folder, "Templates");
        let daily = settings.periodic_notes.daily();
        assert!(!daily.enabled);
        assert_eq!((daily.folder.as_str(), daily.format.as_str()), ("Personal/Journal", "YYYY/MM/YYYY-MM-DD"));
        assert!(settings.periodic_notes.get(PeriodKind::Weekly).enabled);
        // A missing rule or field refuses the file, as the schema does.
        assert!(read_settings("---\nperiodicNotes:\n  daily:\n    enabled: true\n---\n").unwrap_err().contains("periodicNotes"));
        assert!(read_settings("---\nnewNoteMode: later\n---\n").unwrap_err().contains("newNoteMode"));
        assert!(read_settings("---\ninbox: 3\n---\n").unwrap_err().contains("inbox must be text"));
        // Inherited values sit beneath the file's.
        let base = Settings { unique_folder: "Meta/Capture".into(), templates_folder: "Meta/Templates".into(), ..Settings::default() };
        let read = read_settings_over("---\nuniqueFolder: Mine\n---\n", base).unwrap();
        assert_eq!((read.unique_folder.as_str(), read.templates_folder.as_str()), ("Mine", "Meta/Templates"));
    }

    #[test]
    fn writes_text_and_periodic_rules() {
        let text = "---\ntheme: gruvbox\n---\nBody\n";
        assert_eq!(
            set_property(text, "uniqueFolder", &SettingValue::Text("Inbox/Zettels".into())).unwrap(),
            "---\ntheme: gruvbox\nuniqueFolder: Inbox/Zettels\n---\nBody\n"
        );
        assert!(set_property(text, "uniqueTemplate", &SettingValue::Text(String::new())).unwrap().contains("uniqueTemplate: \"\"\n"));
        assert!(
            set_property(text, "uniqueFormat", &SettingValue::Text("[Note] YYYY".into()))
                .unwrap()
                .contains("uniqueFormat: \"[Note] YYYY\"\n")
        );
        assert!(set_property(text, "inbox", &SettingValue::Text("2026".into())).unwrap().contains("inbox: \"2026\"\n"));
        let mut rules = Periods::default();
        rules.get_mut(PeriodKind::Daily).folder = "Personal/Journal".into();
        rules.get_mut(PeriodKind::Weekly).enabled = true;
        let out = set_periodic_notes(text, &rules).unwrap();
        assert!(out.starts_with("---\ntheme: gruvbox\nperiodicNotes:\n  daily:\n    enabled: true\n    folder: Personal/Journal\n    format: YYYY-MM-DD\n    template: \"\"\n  weekly:\n    enabled: true\n"), "{out}");
        assert!(out.ends_with("template: \"\"\n---\nBody\n"), "{out}");
        assert_eq!(read_settings(&out).unwrap().periodic_notes, rules);
        // Replacing keeps what follows.
        let out = format!("{}", out.replace("---\nBody", "fontSize: 18\n---\nBody"));
        rules.get_mut(PeriodKind::Yearly).enabled = true;
        let again = set_periodic_notes(&out, &rules).unwrap();
        assert!(again.contains("fontSize: 18\n---\nBody\n"), "{again}");
        assert_eq!(read_settings(&again).unwrap().periodic_notes, rules);
        assert_eq!(read_settings(&again).unwrap().font_size, 18.);
        assert!(set_periodic_notes("", &rules).unwrap().ends_with(DEFAULT_BODY));
    }
}
