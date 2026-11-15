//! The Settings dialog: `src/components/SettingsDialog.tsx` and
//! `src/components/settings.css`, with the rows whose settings the native
//! app honours (native/README.md, Settings, lists the rest).
//!
//! The dialog is one view, mounted over each window as a gpui root plugin
//! ([`register`]) and opened from one place ([`open`]: ⌘, and the app
//! menu's Settings…). Changes save at once through
//! [`crate::appearance::save`], which patches the one key in
//! `.second-brain/settings.md` as the Electron dialog's `configure` does;
//! ranges save when they're let go, as `Range` commits on pointer and key
//! release. A refused save shows in the footer as the Electron dialog shows
//! it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ::ui::{InputEscape, InputEvent, InputState};
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::ThemeId;
use note_model::settings::{SettingValue, Settings};
use ui::ScrollableElement as _;
use ui::StyledExt as _;
use ui::press::PressOutside as _;

/// Settings → Text generation driven for the hidden checks.
#[path = "settings_text_check.rs"]
pub mod text_check;

/// The thin scrollbar's gutter (`scrollbar-gutter: stable`).
const GUTTER: Pixels = px(11.);

actions!(settings_dialog, [CloseSettings]);

pub use crate::settings_rows::{Category, Control, ModelRow, Row, TextPart};

fn toggle(
    id: &'static str,
    category: Category,
    key: &'static str,
    title: &'static str,
    description: &'static str,
    settings: &Settings,
) -> Row {
    let value = settings.boolean(key).unwrap_or_default();
    Row { id, category, title, description: description.into(), control: Control::Toggle { key, value } }
}

/// The rows, in the Electron dialog's order, for the settings the native
/// app honours.
pub fn rows(
    settings: &Settings,
    vault: Option<&std::path::Path>,
    hotkeys_mode: crate::keymap::Mode,
    active_mode: crate::keymap::Mode,
) -> Vec<Row> {
    use Category::*;
    let math = |id, key, title, description| toggle(id, Math, key, title, description, settings);
    let mut rows = vec![
        math(
            "mathRendering",
            "mathRendering",
            "Render LaTeX",
            "Show inline $\u{2026}$, in-text $$\u{2026}$$, and display equations in Write and Read. Click an equation to edit its source.",
        ),
        math(
            "mathSnippets",
            "mathSnippets",
            "Math snippets",
            "Use familiar shortcuts such as @a for alpha, // for fractions, sq for roots, and pmat for a matrix. mk and dm start equations outside math.",
        ),
        math(
            "mathAutoExpand",
            "mathAutoExpand",
            "Automatic snippet expansion",
            "Expand automatic shortcuts as you type. Turn off to expand with Tab. Pasting and IME composition never trigger expansion.",
        ),
        math(
            "mathCompletion",
            "mathCompletion",
            "LaTeX command suggestions",
            "Suggest commands after a backslash inside equations. Choose with the arrow keys and Enter.",
        ),
        math(
            "mathEditPreview",
            "mathEditPreview",
            "Preview while editing",
            "Show the current equation above the caret after a short typing pause. The popup does not move your text.",
        ),
        math(
            "mathPairs",
            "mathPairs",
            "Pair math delimiters",
            "Close dollar signs and math brackets, skip closing delimiters, and delete empty pairs together.",
        ),
        math(
            "mathAutoFraction",
            "mathAutoFraction",
            "Automatic fractions",
            "Type / after a number, variable, or bracketed expression to make it the numerator. Tab leaves the denominator.",
        ),
        math(
            "mathAutoSubscript",
            "mathAutoSubscript",
            "Automatic numeric subscripts",
            "Turn x2 into x_{2} while typing in math. Text inside \\text{\u{2026}} stays literal.",
        ),
        math(
            "mathMatrixShortcuts",
            "mathMatrixShortcuts",
            "Matrix shortcuts",
            "Inside matrices, cases, and aligned equations: Tab inserts a column separator; Enter inserts a new row. Snippet fields take precedence.",
        ),
        math(
            "mathTabOut",
            "mathTabOut",
            "Tab out of brackets",
            "After completing snippet fields, Tab steps past a closing math bracket or dollar delimiter.",
        ),
        math(
            "mathBracketMatching",
            "mathBracketMatching",
            "Highlight matching brackets",
            "Highlight matching brackets while writing formulas.",
        ),
        math(
            "mathSelectionShortcuts",
            "mathSelectionShortcuts",
            "Selection shortcuts",
            "Select math, then type S for square root, C to cancel, U for underbrace, O for overbrace, or B to box it.",
        ),
    ];
    let vault_name = vault.and_then(|v| v.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let vault_path = vault.map(|v| v.display().to_string()).unwrap_or_default();
    rows.push(Row {
        id: "vault",
        category: General,
        title: "Current vault",
        description: vault_path.into(),
        control: Control::Vault(vault_name.into()),
    });
    rows.push(Row {
        id: "autosave",
        category: General,
        title: "Automatically save edits",
        description: "Your edits save as you write, including changes to properties and tables.".into(),
        control: Control::Fixed("Always on"),
    });
    rows.push(Row {
        id: "storage",
        category: General,
        title: "Settings storage",
        description:
            "Preferences are saved for this vault in .second-brain/settings.md. Other properties and prose in that file are preserved."
                .into(),
        control: Control::Value("Local Markdown".into()),
    });
    // App-wide, in the chat store (`crate::chat::model_picker::new_chat_model`).
    rows.push(Row {
        id: "chatNewChatModel",
        category: Chat,
        title: "Model for new chats",
        description: "The model, effort and other options a new chat starts on, and an agent’s chats when it names no model. Automatic uses what you last chose or sent with, and Claude’s default before that; choosing an effort keeps that model.".into(),
        control: Control::Model(ModelRow::NewChats),
    });
    rows.push(Row {
        id: "learnTutorModel",
        category: Chat,
        title: "Tutor model",
        description: "The model, effort and other options a lesson’s tutor chats start on, in every lesson; the agents a tutor starts use its chat’s. The same as new chats unless you choose another here. A tutor chat already open keeps what its composer has.".into(),
        control: Control::Model(ModelRow::Tutor),
    });
    rows.push(Row {
        id: "chatNewChatMode",
        category: Chat,
        title: "Permissions for new chats",
        description: "What a new chat may do without asking. A chat’s own permissions can still be changed in its settings menu.".into(),
        control: Control::ChatMode,
    });
    // Tutor mode (`workspace::apply_tutor_mode`), kept with the vault's Learn state.
    rows.push(Row {
        id: "tutorMode",
        category: Chat,
        title: "Tutor mode",
        description: "Add to chat, from anywhere in the app, goes to the tutor of the lesson you're studying instead of a chat. Also on the ribbon, and ⌥⌘L.".into(),
        control: Control::Toggle { key: "tutorMode", value: vault.is_some_and(crate::learn::explainer::reading::load_tutor_mode) },
    });
    // `chatNotifyMode` (`chat::notify`; `chatNotify: false` from before reads as Off).
    rows.push(Row {
        id: "chatNotifyMode",
        category: Chat,
        title: "When a chat needs me",
        description: "When a reply finishes or fails, or the agent waits for you, while that chat isn't on screen. Notifications also need Notifications turned on. The Dock icon counts the chats waiting for you.".into(),
        control: Control::Select {
            key: "chatNotifyMode",
            options: vec![("both", "Notification and sound"), ("notification", "Notification"), ("sound", "Sound"), ("off", "Off")],
            current: settings.chat_notify_mode().id(),
        },
    });
    // `chatGeneratedTitles` (the chat runtime reads it when a new chat's first message is sent).
    rows.push(toggle("chatGeneratedTitles", Chat, "chatGeneratedTitles", "Name new chats for me", "The chat's agent writes a short title from your first message, with its small model, while it replies. The title also names the conversation note. Off, a chat is named by the start of its first message.", settings));
    // `chatResponseStreaming` (`chat::pane`, T3 Code's `responseStreamingMode`).
    rows.push(Row {
        id: "chatResponseStreaming",
        category: Chat,
        title: "While a reply is written",
        description: match settings.chat_response_streaming {
            note_model::settings::ResponseStreaming::Paragraph => {
                "Each paragraph, list item or code block appears as soon as it is complete."
            }
            note_model::settings::ResponseStreaming::Turn => "The reply appears once the agent finishes its turn.",
        }
        .into(),
        control: Control::Select {
            key: "chatResponseStreaming",
            options: vec![("paragraph", "Show finished paragraphs"), ("turn", "Wait for the full response")],
            current: settings.chat_response_streaming.id(),
        },
    });
    // `chatFollowUp` and `chatSendShortcut` (`chat::pane::follow_up`; T3 Code
    // `followUpBehavior`, default steer, and `sendShortcut`).
    let opposite = match settings.chat_send_shortcut {
        note_model::settings::SendShortcut::Enter => "⌘↩ does the other for one message.",
        note_model::settings::SendShortcut::ModEnterMultiline => "⌘↩ does the other for a one-line message, ⇧⌘↩ for a longer one.",
        note_model::settings::SendShortcut::ModEnter => "⇧⌘↩ does the other for one message.",
    };
    rows.push(Row {
        id: "chatFollowUp",
        category: Chat,
        title: "While a reply runs, send",
        description: format!(
            "{} {opposite}",
            match settings.chat_follow_up {
                note_model::settings::FollowUp::Steer => "A message goes into the reply under way, which takes it into account (Steer).",
                note_model::settings::FollowUp::Queue => "A message waits at the end of the chat and goes once the reply ends (Queue).",
            }
        )
        .into(),
        control: Control::Select {
            key: "chatFollowUp",
            options: vec![("steer", "Steer"), ("queue", "Queue")],
            current: settings.chat_follow_up.id(),
        },
    });
    rows.push(Row {
        id: "chatSendShortcut",
        category: Chat,
        title: "Send with",
        description:
            "Which key sends from the chat’s composer; the other key starts a new line. Enter inside a code block always starts a new line."
                .into(),
        control: Control::Select {
            key: "chatSendShortcut",
            options: vec![("enter", "Enter"), ("mod-enter-multiline", "⌘↩ for longer messages"), ("mod-enter", "⌘↩ always")],
            current: settings.chat_send_shortcut.id(),
        },
    });
    // `chatShowSkillsInSlashMenu` (T3's `showSkillsInSlashMenu`).
    rows.push(toggle(
        "chatShowSkillsInSlashMenu",
        Chat,
        "chatShowSkillsInSlashMenu",
        "Skills in the / menu",
        "The / menu lists the agent’s skills after its commands. Off, it lists commands only; $ still lists skills.",
        settings,
    ));
    // `chatResumeLimited`, `chatSnoozeLimited` (`chat::limits`; T3's
    // `autoResumeLimitedThreads`, `snoozeLimitedThreads`).
    rows.push(toggle("chatResumeLimited", Chat, "chatResumeLimited", "At a usage limit, resume at reset", "A chat stopped by a usage limit carries on by itself when the limit resets, as if you chose Resume at reset. Its banner can still cancel it.", settings));
    rows.push(toggle(
        "chatSnoozeLimited",
        Chat,
        "chatSnoozeLimited",
        "At a usage limit, snooze until reset",
        "A chat stopped by a usage limit waits on the Settled shelf until the limit resets, as if you chose Snooze until reset.",
        settings,
    ));
    // `chatWorkingShelf`, `chatSortUpdated` (`chat::pane::chat_list`; T3's sidebar settings).
    rows.push(toggle("chatWorkingShelf", Chat, "chatWorkingShelf", "Fold chats at work into Working", "Chats replying, or waiting on their agents or commands, move into a folded Working section below the others, and come back when they finish or need you.", settings));
    rows.push(toggle(
        "chatSortUpdated",
        Chat,
        "chatSortUpdated",
        "Sort chats by last activity",
        "The chat list puts the chat with the newest activity first. Off, newest chats first, in the order you drag them into.",
        settings,
    ));
    // `chatCodeWrap` (`MessageDoc::set_wrap_default`; T3's `wordWrap`).
    rows.push(toggle(
        "chatCodeWrap",
        Chat,
        "chatCodeWrap",
        "Wrap code in replies",
        "Long lines in a reply's code blocks wrap. Off, they run on and scroll sideways. A block's Wrap button changes it for that block.",
        settings,
    ));
    // `chatEffortDisplay` (`chat::model_picker::trigger`; T3's Appearance → `effortDisplay`).
    rows.push(Row {
        id: "chatEffortDisplay",
        category: Chat,
        title: "Effort shows as",
        description: "How the model button beside Send shows the effort: its name (High) or rising bars. Max is always named.".into(),
        control: Control::Select {
            key: "chatEffortDisplay",
            options: vec![("label", "Name"), ("bars", "Bars")],
            current: settings.chat_effort_display.id(),
        },
    });
    // `chatTimestampFormat` (`chat::pane::select`; T3's `timestampFormat`).
    rows.push(Row {
        id: "chatTimestampFormat",
        category: Chat,
        title: "Time format",
        description: "How the chat writes times: beside messages and when a usage limit resets. System follows macOS (System Settings → General → Date & Time). Conversation notes keep 24-hour times.".into(),
        control: Control::Select { key: "chatTimestampFormat", options: vec![("locale", "System"), ("12-hour", "12-hour"), ("24-hour", "24-hour")], current: settings.chat_timestamps.id() },
    });
    // `chatSettleAfterDays` (`chat_model::lifecycle`; T3's `sidebarAutoSettleAfterDays`).
    rows.push(Row {
        id: "chatSettleAfterDays",
        category: Chat,
        title: "Settle idle chats after",
        description: "A chat you haven’t touched for this long moves to the Settled shelf at the foot of the chat list. Pinned chats, chats at work or waiting for you, and chats set to never settle stay.".into(),
        control: Control::Select {
            key: "chatSettleAfterDays",
            options: vec![("1", "1 day"), ("3", "3 days"), ("7", "1 week"), ("14", "2 weeks"), ("30", "30 days"), ("0", "Never")],
            current: match settings.chat_settle_after_days {
                1 => "1",
                7 => "7",
                14 => "14",
                30 => "30",
                0 => "0",
                _ => "3",
            },
        },
    });
    // `chatWidth` (`chat::pane::lane`, T3 Code's chat width).
    rows.push(Row {
        id: "chatWidth",
        category: Chat,
        title: "Chat width",
        description: "How wide a chat's messages and composer run in a wide pane. Comfortable keeps lines easy to read.".into(),
        control: Control::Select {
            key: "chatWidth",
            options: vec![("comfortable", "Comfortable"), ("wide", "Wide"), ("full", "Full width")],
            current: settings.chat_width.id(),
        },
    });
    // `chatAutoCompact` (the chat runtime reads it when a Claude session starts).
    rows.push(Row {
        id: "chatAutoCompact",
        category: Chat,
        title: "Claude compacts at",
        description: "Claude summarizes a long conversation by itself once it holds this much, to keep room for the next reply. Claude’s default waits until its window is nearly full; a lower size keeps replies faster and cheaper.".into(),
        control: Control::Select {
            key: "chatAutoCompact",
            options: vec![
                ("0", "Claude’s default"),
                ("100000", "100k tokens"),
                ("150000", "150k tokens"),
                ("200000", "200k tokens"),
                ("300000", "300k tokens"),
                ("500000", "500k tokens"),
                ("750000", "750k tokens"),
                ("1000000", "1M tokens"),
            ],
            current: match settings.chat_auto_compact {
                100_000 => "100000",
                150_000 => "150000",
                200_000 => "200000",
                300_000 => "300000",
                500_000 => "500000",
                750_000 => "750000",
                1_000_000 => "1000000",
                _ => "0",
            },
        },
    });
    // `chatIdleCompaction` (`crate::chat::idle_compact`, T3 Code's `idleCompaction`).
    rows.push(Row {
        id: "chatIdleCompaction",
        category: Chat,
        title: "Compact idle chats",
        description: "A chat over 200k tokens left idle loses its prompt cache (after an hour with Claude, about half an hour with Codex), and your next message then reads it all again at full price. When you return, that message compacts first; a choice beside Send keeps the full history instead. Before the cache expires also compacts it by itself, quietly, just before then.".into(),
        control: Control::Select {
            key: "chatIdleCompaction",
            options: vec![("onReturn", "When you return"), ("beforeCacheExpires", "Before the cache expires (beta)"), ("off", "Never")],
            current: crate::chat::idle_compact::mode_of(settings.chat_idle_compaction).id(),
        },
    });
    // Text generation (T3 Code `125b61954`'s `textGenerationModelSelection`), app-wide in the chat store.
    rows.push(Row {
        id: "textGenerationModel",
        category: TextGeneration,
        title: "Text generation model",
        description: "Writes chat titles, Learn’s lesson titles and other generated text, through your own Claude Code or Codex login. By default the small model of the provider new chats start on; if the chosen provider isn’t installed or signed in, another one’s small model is used.".into(),
        control: Control::Model(ModelRow::Text(crate::text_models::TextFeature::Text)),
    });
    rows.push(Row {
        id: "noteSuggestModel",
        category: TextGeneration,
        title: "Note suggestions model",
        description: "Suggests a note’s title, tags and related notes. The text generation model unless you choose another here.".into(),
        control: Control::Model(ModelRow::Text(crate::text_models::TextFeature::Suggestions)),
    });
    rows.push(Row {
        id: "chatTitleInstructions",
        category: TextGeneration,
        title: "Title instructions",
        description: "Your own rules for generated chat and lesson titles, added to the model’s instructions.".into(),
        control: Control::Instructions("chatTitleInstructions"),
    });
    rows.push(Row {
        id: "noteSuggestInstructions",
        category: TextGeneration,
        title: "Suggestion instructions",
        description: "Your own rules for note suggestions: which tags to prefer or avoid, how titles should read.".into(),
        control: Control::Instructions("noteSuggestInstructions"),
    });
    // `unloadTabsAfter` (`crate::workspace::lifecycle`).
    rows.push(Row {
        id: "unloadTabsAfter",
        category: General,
        title: "Unload tabs not viewed for",
        description: "Hidden notes, readers, web pages and the graph you haven’t looked at for this long let go of their content to save memory, as Chrome and Firefox do. The tab stays, dimmed, and opens again where you left it. Notes with unsaved edits stay loaded, and a terminal keeps running.".into(),
        control: Control::Select {
            key: "unloadTabsAfter",
            options: vec![("0", "Never"), ("15", "15 minutes"), ("30", "30 minutes"), ("60", "1 hour"), ("240", "4 hours")],
            current: match settings.unload_tabs_after {
                0 => "0",
                15 => "15",
                60 => "60",
                240 => "240",
                _ => "30",
            },
        },
    });
    rows.push(Row {
        id: "mode",
        category: Editor,
        title: "Default note view",
        description: "The view for newly opened tabs. Existing tabs keep their current view.".into(),
        control: Control::Select {
            key: "defaultMode",
            options: vec![("write", "Write · live preview"), ("read", "Read")],
            current: settings.default_mode.id(),
        },
    });
    rows.push(toggle(
        "pair",
        Editor,
        "autoPair",
        "Auto-close formatting",
        "Add matching Markdown delimiters for emphasis, bold, strikethrough, and code, including in table cells.",
        settings,
    ));
    rows.push(toggle(
        "guides",
        Editor,
        "indentationGuides",
        "Indentation guides",
        "Show the vertical lines connecting nested list items.",
        settings,
    ));
    rows.push(Row {
        id: "theme",
        category: Appearance,
        title: "Color theme",
        description: "Colors for notes, panes, and app controls. Saved for this vault.".into(),
        control: Control::Select {
            key: "theme",
            options: ThemeId::ALL.iter().map(|t| (t.id(), t.label())).collect(),
            current: settings.theme.id(),
        },
    });
    rows.push(Row {
        id: "font",
        category: Appearance,
        title: "Note font",
        description: "Used for your notes. App controls keep their familiar typeface.".into(),
        control: Control::Select {
            key: "fontFamily",
            options: vec![("inter", "Inter"), ("system", "System"), ("serif", "Georgia")],
            current: settings.font_family.id(),
        },
    });
    let range = |key, value, min, max, step, unit, disabled| Control::Range { key, value, min, max, step, unit, disabled };
    rows.push(Row {
        id: "font-size",
        category: Appearance,
        title: "Font size",
        description: "The base text size in Write and Read views.".into(),
        control: range("fontSize", settings.font_size, 12., 24., 1., " px", false),
    });
    rows.push(Row {
        id: "line-height",
        category: Appearance,
        title: "Line spacing",
        description: "Give the lines of your notes more or less breathing room.".into(),
        control: range("lineHeight", settings.line_height, 1.2, 2., 0.1, "", false),
    });
    rows.push(toggle(
        "readable",
        Appearance,
        "readableWidth",
        "Readable line length",
        "Keep notes in a centered column. Turn off to use the available pane width.",
        settings,
    ));
    rows.push(Row {
        id: "width",
        category: Appearance,
        title: "Note width",
        description: "Maximum width of the reading column when readable line length is on.".into(),
        // `<fieldset disabled={!settings.readableWidth}>`.
        control: range("lineWidth", settings.line_width, 480., 1100., 20., " px", !settings.readable_width),
    });
    rows.push(toggle(
        "extensions",
        Files,
        "showMarkdownExtensions",
        "Show Markdown extensions",
        "Display .md endings in the file sidebar.",
        settings,
    ));
    rows.push(toggle(
        "auto-reveal",
        Files,
        "autoRevealFiles",
        "Auto-reveal current file",
        "Expand folders and scroll to notes when you open them. When off, use Reveal current file to locate a note.",
        settings,
    ));
    rows.push(toggle(
        "icons",
        Files,
        "showMarkdownIcons",
        "Show Markdown file icons",
        "Display icons beside Markdown files. Other file types keep their icons.",
        settings,
    ));
    rows.push(toggle(
        "savedPageImages",
        Files,
        "savedPageImages",
        "Save images with saved pages",
        "The browser’s Save page downloads a page’s images into the vault, in an attachments folder beside the notes, so they last. When off, notes link to the images on the web.",
        settings,
    ));
    rows.push(toggle(
        "searchByMeaning",
        Search,
        "searchByMeaning",
        "Search by meaning",
        "Search also finds notes that mean what you typed, in other words or another language. An embedding model runs on this Mac; nothing is sent anywhere. The vault keeps the notes’ vectors in .second-brain/embeddings and updates them as notes change.",
        settings,
    ));
    rows.push(Row {
        id: "embeddings",
        category: Search,
        title: "Embedding model",
        description: "EmbeddingGemma 2 (Google, Apache-2.0), about 300 MB, downloaded once for this Mac. The first time, embedding a large vault takes a while in the background; searches use meaning as notes are done.".into(),
        control: Control::Embeddings,
    });
    // Native only, and app-wide: off, the Electron app's lists are read and
    // this app's changes stay here (`crate::tools::prefs`).
    rows.push(Row {
        id: "share-electron",
        category: Files,
        title: "Share bookmarks and recent files with the Electron app",
        description: "Writes this app’s bookmarks and recent files into the Electron app’s local storage while it is closed, after copying it aside. Off, they are only read from it, and the Electron app’s data is never changed.".into(),
        control: Control::Toggle { key: "shareElectronStorage", value: crate::shared_prefs::write_back_enabled() },
    });
    rows.push(Row {
        id: "creation",
        category: Notes,
        title: "Note creation",
        description: "Unique notes, daily and review notes, folders, date formats, and Templater compatibility.".into(),
        control: Control::Creation,
    });
    rows.push(Row {
        id: "calendarWeekStart",
        category: Calendar,
        title: "Start week on",
        description: "Choose the first column of the calendar.".into(),
        control: Control::Select {
            key: "calendarWeekStart",
            options: vec![("sunday", "Sunday"), ("monday", "Monday")],
            current: if settings.calendar_monday { "monday" } else { "sunday" },
        },
    });
    rows.push(toggle(
        "calendarConfirmCreate",
        Calendar,
        "calendarConfirmCreate",
        "Confirm before creating a daily note",
        "Ask before creating a missing date. Use the daily note folder, filename format, and template from Notes & templates.",
        settings,
    ));
    rows.push(toggle(
        "calendarNoteDots",
        Calendar,
        "calendarNoteDots",
        "Show daily note indicators",
        "A dot marks existing notes matching your daily note folder and filename format.",
        settings,
    ));
    crate::organize::settings_rows(&mut rows, settings);
    rows.push(toggle("openCodeInApplet", Code, "openCodeInApplet", "Open code files in the Code applet", "Links and Files open code files (.py, .ts, .go, .rs and others) in the Code applet. Turn off to open them in your computer’s default app instead.", settings));
    rows.push(toggle(
        "codeWordWrap",
        Code,
        "codeWordWrap",
        "Wrap long lines",
        "Lines wider than the editor continue on the next row, indented like the line. ⌥Z turns this on or off from the editor.",
        settings,
    ));
    rows.push(Row {
        id: "codeFolder",
        category: Code,
        title: "Code folder",
        description: "Where the Code applet creates new files. Subfolders typed in a new file’s name go inside it.".into(),
        control: Control::CodeFolder,
    });
    rows.push(toggle("codeLanguageServers", Code, "codeLanguageServers", "Use language servers", "Completion, problems, hover and go to definition. Turn off for a plain editor that starts no servers. ⌥L or the status bar turns this on or off from the editor.", settings));
    rows.push(toggle("codeSuggestions", Code, "codeSuggestions", "Suggestions as you type", "The suggestion list opens by itself while you type a name or a character like a dot: the language server's suggestions, or with servers off the words already in the file. Off, only ⌃Space opens it. The language menu in the status bar (and a notebook's toolbar) switches this too.", settings));
    rows.push(Row { id: "languageServers", category: Code, title: "Language servers", description: "Completion, problems, hover and go to definition come from these. Where a language has more than one, choose which one files and notebooks use; Automatic takes the first one installed (for Python, ty, then Pyright). TypeScript and Pyright come with Notolibra; the others are used when installed.".into(), control: Control::LanguageServers });
    // Settings → Music (docs/sheet-music.md, Playback).
    let installed = crate::workspace::score_host::installed();
    let missing = |name: &str, there: bool| {
        if there { String::new() } else { format!(" {name} isn’t installed on this Mac, so they play the built-in sound.") }
    };
    rows.push(Row {
        id: "musicIvory",
        category: Music,
        title: "Pianos play on Ivory by default",
        description: format!(
            "Piano staves play on Synthogy Ivory’s American Concert D (MidAmb microphones) instead of the built-in sound, unless their score chooses another sound. It loads in a few seconds the first time a score plays.{}",
            missing("Ivory", installed.ivory)
        )
        .into(),
        control: Control::Toggle { key: "musicIvory", value: settings.music_ivory },
    });
    rows.push(Row {
        id: "musicBbcSymphonyOrchestra",
        category: Music,
        title: "The orchestra plays on BBC Symphony Orchestra by default",
        description: format!(
            "Strings, woodwinds, brass, harp and percussion play on Spitfire’s BBC Symphony Orchestra Core: each staff on the patch its name says (Violino I is Violins 1, Vc. is Celli) or its midiInstrument names. Staccato notes play short, the rest long. Voices play on winds, as Core has no choir. Each patch loads in a few seconds the first time it plays.{}",
            missing("BBC Symphony Orchestra", installed.bbc)
        )
        .into(),
        control: Control::Toggle { key: "musicBbcSymphonyOrchestra", value: settings.music_bbc },
    });
    rows.push(Row {
        id: "musicPigments",
        category: Music,
        title: "Synths play on Pigments by default",
        description: format!(
            "Synth staves play on Arturia Pigments: leads on Back To Analog, pads on Voyage, synth bass on Fingered Bass, synth strings on Call Me Monday, synth brass on Vintage Brass. A staff is a synth when its name says so (Synth, Lead, Pad) or its midiInstrument is one of General MIDI’s synths, and midiInstrument can name any Pigments preset (midiInstrument = \"Miami Guitar Nights\").{}",
            missing("Pigments", installed.pigments)
        )
        .into(),
        control: Control::Toggle { key: "musicPigments", value: settings.music_pigments },
    });
    // Hotkeys' controls; the shortcuts themselves are `hotkey_rows`.
    rows.extend(keymap_rows(hotkeys_mode, active_mode));
    // The home page, search engine and new tabs (`crate::browsing::settings`).
    rows.extend(crate::browsing::settings::start_rows());
    rows.extend(web_rows(&crate::dark_mode::settings()));
    // History and importing (`crate::browsing::settings`).
    rows.extend(crate::browsing::settings::rows());
    rows
}

/// Hotkeys' rows above the list (`crate::keymap`, saved in the app's support
/// folder): the Vim mode switch, which mode the list shows, and keymap.json.
/// Their keys start with `keymap`, which `save` sends to the keymap.
pub fn keymap_rows(shown: crate::keymap::Mode, active: crate::keymap::Mode) -> Vec<Row> {
    use crate::keymap::Mode;
    let path = crate::keymap::keymap_path().map(|p| p.display().to_string()).unwrap_or_default();
    vec![
        Row {
            id: "keymap-vim-mode",
            category: Category::Hotkeys,
            title: "Vim mode",
            description: "Modal keys across the app: normal, insert and visual, with Space as the leader. Every ⌘ shortcut stays the same. Space (or \\) opens the leader's keys, ⌃W and ⌃hjkl move between panes, : runs commands and ? lists the keys for a pane. Vim's keys never fire while you type.".into(),
            control: Control::Toggle { key: "keymapVimMode", value: active == Mode::Vim },
        },
        Row {
            id: "keymap-shown",
            category: Category::Hotkeys,
            title: "Show the keys of",
            description: "The list below, for either mode.".into(),
            control: Control::Select { key: "keymapShown", options: vec![(Mode::Regular.id(), "Regular mode"), (Mode::Vim.id(), "Vim mode")], current: shown.id() },
        },
        Row {
            id: "keymap-file",
            category: Category::Hotkeys,
            title: "Your keymap",
            description: format!("keymap.json, in Zed's format, overrides either mode: [{{ \"context\": \"PaneWorkspace\", \"bindings\": {{ \"cmd-y\": \"pane::SplitRight\" }} }}]. Action ids are listed below. {path}").into(),
            control: Control::KeymapFile,
        },
    ]
}

/// Hotkeys' list: every registry action with keys in `mode`, in its groups'
/// order, its id and group beside its title; and the words a search finds
/// it by (its keys too).
pub fn hotkey_rows(mode: crate::keymap::Mode, cx: &App) -> Vec<(Row, String)> {
    hotkey_rows_in(mode, None, cx)
}

/// [`hotkey_rows`], only the actions with a key that works with focus whose
/// context stack is `here` (⌘? and Vim's `?`: the keys for this pane).
pub fn hotkey_rows_in(mode: crate::keymap::Mode, here: Option<&[KeyContext]>, cx: &App) -> Vec<(Row, String)> {
    let Some(registry) = crate::keymap::registry(cx) else { return Vec::new() };
    let bound: std::collections::HashSet<String> = if mode == crate::keymap::mode(cx) {
        registry.actions.iter().flat_map(|a| crate::keymap::keys_of(a.id, cx)).map(|k| crate::keymap::keys::normalize(&k)).collect()
    } else {
        Default::default()
    };
    let mut actions: Vec<&crate::keymap::Action> = registry.actions.iter().collect();
    actions.sort_by_key(|a| a.group);
    actions
        .into_iter()
        .filter(|action| here.is_none_or(|contexts| crate::keymap::works_in(action, mode, contexts)))
        .filter_map(|action| {
            let keys = crate::keymap::listed(action, mode, cx);
            if keys.is_empty() {
                return None;
            }
            let active = mode == crate::keymap::mode(cx);
            // A canvas's own keys work though gpui doesn't bind them.
            let labels: Vec<(SharedString, bool)> = keys
                .iter()
                .map(|k| {
                    (
                        crate::keymap::label_of(action.id, k, cx).into(),
                        !active || action.display_only() || bound.contains(&crate::keymap::keys::normalize(k)),
                    )
                })
                .collect();
            let words = format!(
                "{} {} {} {} hotkeys keyboard shortcuts {}",
                action.title,
                action.id,
                action.group.label(),
                keys.iter().map(|k| crate::keymap::keys::search_text(k)).collect::<Vec<_>>().join(" "),
                mode.label()
            );
            let description = if action.display_only() {
                format!("{} · its own key (its view reads it)", action.group.label())
            } else {
                format!("{} · {}", action.group.label(), action.id)
            };
            let row = Row {
                id: action.id,
                category: Category::Hotkeys,
                title: action.title,
                description: description.into(),
                control: Control::Keys(labels),
            };
            Some((row, words))
        })
        .collect()
}

/// Web pages: dark mode's switch and default theme (`dark_mode`, saved in
/// the app's support folder). Their keys start with `web`, which `save`
/// sends to `dark_mode` rather than the vault's settings.
pub fn web_rows(dark: &crate::dark_reader::Settings) -> Vec<Row> {
    use crate::dark_reader::{Filter, Mode};
    let mut rows = vec![
        Row {
            id: "web-dark-mode",
            category: Category::WebPages,
            title: "Dark mode for web pages",
            description: "Darken pages in the browser with Dark Reader, in your theme’s colors. Sites with a dark theme of their own are left as they are. The moon in the browser’s toolbar switches it for one site.".into(),
            control: Control::Toggle { key: "webDarkMode", value: dark.enabled },
        },
        Row {
            id: "web-dark-scheme",
            category: Category::WebPages,
            title: "Page theme",
            description: "Dark uses your theme’s note surface and text. Light dims bright pages instead.".into(),
            control: Control::Select { key: "webDarkModeScheme", options: vec![("dark", "Dark"), ("light", "Light")], current: if dark.mode == Mode::Dark { "dark" } else { "light" } },
        },
    ];
    rows.push(Row {
        id: "web-video-letterbox",
        category: Category::WebPages,
        title: "Theme-coloured video letterboxing",
        description: "The bars Twitch’s and YouTube’s players leave around a video take your theme’s note surface instead of black. Works with dark mode on or off.".into(),
        control: Control::Toggle { key: "webVideoLetterbox", value: dark.video_letterbox },
    });
    for (filter, id, key, description) in [
        (Filter::Brightness, "web-brightness", "webBrightness", "How bright pages are, as a percentage of their themed colors."),
        (Filter::Contrast, "web-contrast", "webContrast", "More or less difference between text and background."),
        (Filter::Sepia, "web-sepia", "webSepia", "Warm the colors toward sepia."),
        (Filter::Grayscale, "web-grayscale", "webGrayscale", "Take the color out of pages."),
    ] {
        let (min, max, _) = filter.range();
        rows.push(Row {
            id,
            category: Category::WebPages,
            title: filter.label(),
            description: description.into(),
            control: Control::Range {
                key,
                value: dark.filter(filter) as f32,
                min: min as f32,
                max: max as f32,
                step: 1.,
                unit: "%",
                disabled: false,
            },
        });
    }
    rows
}

/// Saves a Web pages row (`web_rows`) to `dark_mode`; open pages follow at once.
fn save_web(key: &str, value: &SettingValue) {
    use crate::dark_reader::{Filter, Mode};
    let filter = match key {
        "webBrightness" => Some(Filter::Brightness),
        "webContrast" => Some(Filter::Contrast),
        "webSepia" => Some(Filter::Sepia),
        "webGrayscale" => Some(Filter::Grayscale),
        _ => None,
    };
    crate::dark_mode::update(true, |settings| match (key, value, filter) {
        ("webDarkMode", SettingValue::Bool(on), _) => settings.enabled = *on,
        ("webVideoLetterbox", SettingValue::Bool(on), _) => settings.video_letterbox = *on,
        ("webDarkModeScheme", SettingValue::Id(id), _) => settings.mode = if *id == "light" { Mode::Light } else { Mode::Dark },
        (_, SettingValue::Number(n), Some(filter)) => settings.set_filter(filter, n.round().max(0.) as u32),
        _ => {}
    });
}

/// The value a range shows (`{draft}{unit}`): JavaScript's number text.
fn range_text(value: f32, unit: &str) -> String {
    format!("{}{unit}", note_model::frontmatter::js_number(((value as f64) * 1e6).round() / 1e6))
}

/// A range's value at `x` along its track, snapped to the step (an
/// `<input type=range>` keeps its thumb inside the track).
fn range_value(x: f32, width: f32, min: f32, max: f32, step: f32) -> f32 {
    let thumb = 16.;
    let t = ((x - thumb / 2.) / (width - thumb).max(1.)).clamp(0., 1.);
    let steps = ((max - min) / step).round();
    let value = min + (t * steps).round() * step;
    ((value / step).round() * step).clamp(min, max)
}

/// The window's overlay: the open dialog, or nothing.
pub struct SettingsLayer {
    dialog: Option<Entity<SettingsDialog>>,
}

impl RootPlugin for SettingsLayer {}

impl Render for SettingsLayer {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        // Deferred, so it draws in gpui's overlay pass, above the browser
        // pane's native page surface as menus and dialogs do.
        div().children(self.dialog.clone().map(|dialog| {
            deferred(anchored().position(point(px(0.), px(0.))).child(div().w(viewport.width).h(viewport.height).child(dialog)))
                .with_priority(3)
        }))
    }
}

/// Mounts the dialog's layer over every window; call before opening any.
pub fn register(cx: &mut App) {
    // Vim mode and focus-follows-mouse treat an open Settings as modal.
    crate::host::add_modal_check(|window, cx| dialog_in(window, cx).is_some(), cx);
    Root::register_plugin(cx, |_, cx| {
        // Theme changes recolour the open dialog.
        cx.observe_global::<crate::appearance::Appearance>(|layer: &mut SettingsLayer, cx| {
            if let Some(dialog) = &layer.dialog {
                dialog.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        SettingsLayer { dialog: None }
    });
}

fn layer(window: &Window, cx: &App) -> Option<Entity<SettingsLayer>> {
    Root::read(window, cx).plugin::<SettingsLayer>()
}

/// Opens the dialog in the active window (⌘, and Settings… in the app menu).
pub fn open(cx: &mut App) {
    let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else { return };
    // Deferred: ⌘, and the ribbon's button arrive while their window is
    // being updated, and updating it again from inside would do nothing.
    cx.defer(move |cx| {
        if let Err(error) = window.update(cx, |_, window, cx| open_in(window, cx)) {
            log::warn!("cannot open Settings: {error:#}");
        }
    });
}

/// Opens the dialog at a category (the Code applet's status bar and start
/// page open Settings → Code).
pub fn open_at(category: Category, cx: &mut App) {
    let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else { return };
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            open_in(window, cx);
            if let Some(dialog) = dialog_in(window, cx) {
                dialog.update(cx, |dialog, cx| dialog.set_category(category, window, cx));
            }
        });
    });
}

pub fn open_in(window: &mut Window, cx: &mut App) {
    let Some(layer) = layer(window, cx) else {
        log::warn!("cannot open Settings: the window has no Settings layer");
        return;
    };
    let dialog = match layer.read(cx).dialog.clone() {
        Some(dialog) => dialog,
        None => {
            let dialog = cx.new(|cx| SettingsDialog::new(window, cx));
            layer.update(cx, |layer, cx| {
                layer.dialog = Some(dialog.clone());
                cx.notify();
            });
            dialog
        }
    };
    // `<input autoFocus>`: the search field takes focus.
    let query = dialog.read(cx).query.clone();
    query.update(cx, |state, cx| state.focus(window, cx));
}

/// ⌘? and `?`: Settings → Hotkeys, listing only the keys that work with
/// focus whose context stack is `contexts`.
pub fn open_keys_here(contexts: Vec<KeyContext>, window: &mut Window, cx: &mut App) {
    open_in(window, cx);
    if let Some(dialog) = dialog_in(window, cx) {
        dialog.update(cx, |dialog, cx| {
            dialog.set_category(Category::Hotkeys, window, cx);
            dialog.hotkeys_here = Some(contexts);
        });
    }
}

/// Whether Hotkeys lists only the keys for the focus it was opened from,
/// for verification runs.
pub fn keys_here_for_test(window: &Window, cx: &App) -> Option<usize> {
    let dialog = dialog_in(window, cx)?;
    let dialog = dialog.read(cx);
    let here = dialog.hotkeys_here.as_deref()?;
    Some(hotkey_rows_in(crate::keymap::mode(cx), Some(here), cx).len())
}

/// The open dialog in `window`, for verification runs.
pub fn dialog_in(window: &Window, cx: &App) -> Option<Entity<SettingsDialog>> {
    layer(window, cx).and_then(|layer| layer.read(cx).dialog.clone())
}

/// Closes the dialog in `window`, for verification runs.
pub fn close_for_test(window: &mut Window, cx: &mut App) {
    close_in(window, cx);
}

/// Closes the dialog in `window` (another vault opened, as the Electron app
/// closes Settings on a vault change).
pub fn close_in(window: &mut Window, cx: &mut App) {
    // Its blur goes with it.
    ui::forget_modal_frame(MODAL_KEY, window, cx);
    if let Some(layer) = layer(window, cx) {
        layer.update(cx, |layer, cx| {
            layer.dialog = None;
            cx.notify();
        });
    }
}

/// Its panel's key for the blur under it (`ui::modal_frame`).
const MODAL_KEY: &str = "settings";

/// A range being dragged: its key and its track's bounds.
struct Drag {
    key: &'static str,
    track: Bounds<Pixels>,
}

pub struct SettingsDialog {
    pub focus_handle: FocusHandle,
    category: Category,
    query: Entity<InputState>,
    /// The footer's state: a save failed (`error`), or one succeeded.
    error: Option<String>,
    saved: bool,
    /// A redraw is scheduled while search by meaning downloads or embeds.
    embeddings_tick: bool,
    /// Ranges' values while dragged or stepped (`draft`), by key.
    drafts: HashMap<&'static str, f32>,
    drag: Option<Drag>,
    /// Each control's bounds at the last paint (a range's track), by key.
    bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    /// The keys of the selects drawn (`selects_for_test`).
    select_keys: RefCell<Vec<&'static str>>,
    range_focus: HashMap<&'static str, FocusHandle>,
    /// Notes & templates' form, once shown.
    creation: Option<Entity<crate::launcher::creation_settings::CreationSettingsForm>>,
    /// Settings → Ribbon, once shown, and its saves (for the footer).
    ribbon: Option<(Entity<crate::workspace::ribbon::builder::RibbonBuilder>, Subscription)>,
    /// Settings → Pane drawer, the same way.
    drawer: Option<(Entity<crate::workspace::ribbon::builder::RibbonBuilder>, Subscription)>,
    scroll: ScrollHandle,
    /// Text generation's model dropup (the chat's), made on first use.
    text_picker: Option<(Entity<crate::chat::model_picker::ModelPicker>, Subscription)>,
    /// Text generation's open popup: whose, which, and where.
    text_popup: Option<(ModelRow, TextPart, Point<Pixels>)>,
    /// Text generation's triggers' bounds at the last paint.
    text_bounds: Rc<RefCell<HashMap<(ModelRow, TextPart), Bounds<Pixels>>>>,
    /// The effort menu's choices' bounds, by id.
    trait_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// The instructions' text areas, by key, and the keys edited since the last save.
    instructions: HashMap<&'static str, (Entity<ui::TextareaState>, Subscription)>,
    edited: Vec<&'static str>,
    _instructions_save: Option<Task<()>>,
    /// The mode Hotkeys lists (`None`: the active one).
    hotkeys_mode: Option<crate::keymap::Mode>,
    /// ⌘? and `?`: Hotkeys lists only the keys that work with focus whose
    /// context stack this is (until Show all, or another category).
    hotkeys_here: Option<Vec<KeyContext>>,
    _subscription: Subscription,
}

impl SettingsDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings…"));
        let subscription = cx.subscribe(&query, |this: &mut Self, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                // `content.scrollTo(0, 0)` when the query changes.
                this.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }
        });
        SettingsDialog {
            focus_handle: cx.focus_handle(),
            category: Category::General,
            query,
            error: None,
            saved: false,
            embeddings_tick: false,
            drafts: HashMap::new(),
            drag: None,
            bounds: Rc::new(RefCell::new(HashMap::new())),
            select_keys: RefCell::new(Vec::new()),
            range_focus: HashMap::new(),
            creation: None,
            ribbon: None,
            drawer: None,
            scroll: ScrollHandle::new(),
            text_picker: None,
            text_popup: None,
            text_bounds: Rc::new(RefCell::new(HashMap::new())),
            trait_bounds: Rc::new(RefCell::new(HashMap::new())),
            instructions: HashMap::new(),
            edited: Vec::new(),
            _instructions_save: None,
            hotkeys_mode: None,
            hotkeys_here: None,
            _subscription: subscription,
        }
    }

    /// Scrolls the page to its end (verification runs: the scrollbar's
    /// thumb has to follow).
    pub fn scroll_to_end_for_test(&mut self, cx: &mut Context<Self>) {
        let max = self.scroll.max_offset();
        self.scroll.set_offset(point(px(0.), -max.y));
        cx.notify();
    }

    pub fn category(&self) -> Category {
        self.category
    }

    /// Settings → Ribbon, once shown, for verification runs.
    pub fn ribbon_builder(&self) -> Option<Entity<crate::workspace::ribbon::builder::RibbonBuilder>> {
        self.ribbon.as_ref().map(|(builder, _)| builder.clone())
    }

    /// Settings → Pane drawer, once shown, for verification runs.
    pub fn drawer_builder(&self) -> Option<Entity<crate::workspace::ribbon::builder::RibbonBuilder>> {
        self.drawer.as_ref().map(|(builder, _)| builder.clone())
    }

    /// Settings → Ribbon or Pane drawer: the builder, made on first use,
    /// told the search.
    fn builder_element(&mut self, drawer: bool, query: &str, cx: &mut Context<Self>) -> AnyElement {
        use crate::workspace::ribbon::builder::{BuilderEvent, RIBBON, RibbonBuilder};
        let slot = if drawer { &self.drawer } else { &self.ribbon };
        let builder = match slot {
            Some((builder, _)) => builder.clone(),
            None => {
                let catalog = if drawer { &crate::workspace::floats::CATALOG } else { &RIBBON };
                let builder = cx.new(|cx| RibbonBuilder::with(catalog, cx));
                let subscription = cx.subscribe(&builder, |this: &mut Self, _, event: &BuilderEvent, cx| {
                    let BuilderEvent::Saved(result) = event;
                    match result {
                        Ok(()) => {
                            this.error = None;
                            this.saved = true;
                        }
                        Err(error) => {
                            this.error = Some(error.clone());
                            this.saved = false;
                        }
                    }
                    cx.notify();
                });
                if drawer {
                    self.drawer = Some((builder.clone(), subscription));
                } else {
                    self.ribbon = Some((builder.clone(), subscription));
                }
                builder
            }
        };
        builder.update(cx, |builder, cx| builder.set_query(query, cx));
        builder.into_any_element()
    }

    /// Notes & templates' form, once shown, for verification runs.
    pub fn creation_form(&self) -> Option<Entity<crate::launcher::creation_settings::CreationSettingsForm>> {
        self.creation.clone()
    }

    pub fn set_category(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        self.category = category;
        self.hotkeys_here = None;
        self.query.update(cx, |state, cx| state.set_value("", window, cx));
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub fn set_query_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        cx.notify();
    }

    pub fn footer_for_test(&self) -> String {
        match (&self.error, self.saved) {
            (Some(error), _) => format!("Couldn’t save. {error} Try the control again."),
            (None, true) => "Changes saved".into(),
            (None, false) => "Changes save automatically".into(),
        }
    }

    /// The range being dragged and its value, for verification runs.
    pub fn drag_for_test(&self) -> Option<(&'static str, Option<f32>)> {
        self.drag.as_ref().map(|drag| (drag.key, self.drafts.get(drag.key).copied()))
    }

    /// The bounds of the control for `key` at the last paint (a range's
    /// track; window coordinates), for verification runs.
    pub fn bounds_for_test(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.bounds.borrow().get(key).copied()
    }

    /// The selects drawn since [`Self::forget_bounds_for_test`], with their
    /// bounds (verification runs: `floating_check`).
    pub fn selects_for_test(&self) -> Vec<(&'static str, Bounds<Pixels>)> {
        let bounds = self.bounds.borrow();
        let mut selects: Vec<_> = self.select_keys.borrow().iter().filter_map(|key| Some((*key, *bounds.get(key)?))).collect();
        selects.sort_by(|a, b| f32::from(a.1.origin.y).total_cmp(&f32::from(b.1.origin.y)));
        selects
    }

    pub fn forget_bounds_for_test(&self) {
        self.bounds.borrow_mut().clear();
        self.select_keys.borrow_mut().clear();
    }

    /// `save(patch)`: nothing when the value is unchanged; otherwise the
    /// footer says it saved or why it couldn't.
    pub fn save(&mut self, key: &'static str, value: SettingValue, cx: &mut Context<Self>) {
        if key == "shareElectronStorage" {
            // App-wide, in the support folder; never in the vault's settings.
            if let SettingValue::Bool(on) = value {
                crate::shared_prefs::set_write_back(on, cx);
            }
            self.error = None;
            self.saved = true;
            cx.refresh_windows();
            return;
        }
        if key == "tutorMode" {
            // The vault's Learn state, not its settings file.
            if let (SettingValue::Bool(on), Some(vault)) = (value, crate::appearance::vault(cx).map(std::path::Path::to_owned)) {
                crate::workspace::apply_tutor_mode(&vault, on, cx);
            }
            self.error = None;
            self.saved = true;
            cx.notify();
            return;
        }
        if key.starts_with("browser") && crate::browsing::settings::save(key, &value) {
            // App-wide, in the browser data store.
            self.error = None;
            self.saved = true;
            cx.refresh_windows();
            return;
        }
        if key.starts_with("keymap") {
            // App-wide (`crate::keymap`), never refused.
            match (key, &value) {
                ("keymapVimMode", SettingValue::Bool(on)) => {
                    crate::keymap::set_mode(if *on { crate::keymap::Mode::Vim } else { crate::keymap::Mode::Regular }, cx)
                }
                ("keymapShown", SettingValue::Id(id)) => self.hotkeys_mode = crate::keymap::Mode::from_id(id),
                _ => {}
            }
            self.error = None;
            self.saved = true;
            cx.notify();
            return;
        }
        if key.starts_with("web") {
            // App-wide, never refused.
            save_web(key, &value);
            self.error = None;
            self.saved = true;
            cx.refresh_windows();
            return;
        }
        let settings = crate::appearance::settings(cx);
        let unchanged = match (&value, key) {
            (SettingValue::Bool(v), key) => settings.boolean(key) == Some(*v),
            (SettingValue::Number(v), "fontSize") => (settings.font_size as f64 - v).abs() < 1e-6,
            (SettingValue::Number(v), "lineHeight") => (settings.line_height as f64 - v).abs() < 1e-6,
            (SettingValue::Number(v), "lineWidth") => (settings.line_width as f64 - v).abs() < 1e-6,
            (SettingValue::Id(id), "theme") => settings.theme.id() == *id,
            (SettingValue::Id(id), "fontFamily") => settings.font_family.id() == *id,
            (SettingValue::Id(id), "defaultMode") => settings.default_mode.id() == *id,
            (SettingValue::Id(id), "chatResponseStreaming") => settings.chat_response_streaming.id() == *id,
            (SettingValue::Id(id), "chatFollowUp") => settings.chat_follow_up.id() == *id,
            (SettingValue::Id(id), "chatTimestampFormat") => settings.chat_timestamps.id() == *id,
            (SettingValue::Id(id), "chatEffortDisplay") => settings.chat_effort_display.id() == *id,
            (SettingValue::Id(id), "chatSendShortcut") => settings.chat_send_shortcut.id() == *id,
            (SettingValue::Id(id), "chatWidth") => settings.chat_width.id() == *id,
            (SettingValue::Id(id), "chatNotifyMode") => settings.chat_notify_mode().id() == *id,
            (SettingValue::Id(id), "calendarWeekStart") => (if settings.calendar_monday { "monday" } else { "sunday" }) == *id,
            _ => false,
        };
        if unchanged {
            return;
        }
        self.error = None;
        self.saved = false;
        crate::organize::settings::saved(key, &value, cx);
        match crate::appearance::save(key, value, cx) {
            Ok(()) => self.saved = true,
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An open Text generation popup closes first (Escape).
        if self.text_popup.take().is_some() {
            self.close_text_picker(cx);
            cx.notify();
            return;
        }
        self.save_instructions(cx);
        close_in(window, cx);
    }

    fn commit_range(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if let Some(value) = self.drafts.remove(key) {
            self.save(key, SettingValue::Number(value as f64), cx);
        }
        cx.notify();
    }

    fn drag_to(&mut self, x: Pixels, control: &Control) {
        let (Some(drag), Control::Range { min, max, step, .. }) = (&self.drag, control) else { return };
        let value = range_value(f32::from(x - drag.track.left()), f32::from(drag.track.size.width), *min, *max, *step);
        self.drafts.insert(drag.key, value);
    }

    fn visible_rows(&self, cx: &App) -> (Vec<Row>, Vec<String>) {
        let hotkeys_mode = self.hotkeys_mode.unwrap_or(crate::keymap::mode(cx));
        let all = rows(crate::appearance::settings(cx), crate::appearance::vault(cx), hotkeys_mode, crate::keymap::mode(cx));
        let query = self.query.read(cx).value().to_string();
        let terms: Vec<String> = query.trim().to_lowercase().split_whitespace().map(str::to_owned).collect();
        let matches = |text: &str| {
            let text = text.to_lowercase();
            terms.iter().all(|term| text.contains(term.as_str()))
        };
        let mut visible: Vec<Row> = all
            .into_iter()
            .filter(|row| {
                if terms.is_empty() {
                    row.category == self.category
                } else {
                    matches(&format!("{} {} {}", row.title, row.description, row.category.label()))
                }
            })
            .collect();
        if !terms.is_empty() || self.category == Category::Hotkeys {
            for (row, words) in hotkey_rows_in(hotkeys_mode, self.hotkeys_here.as_deref(), cx) {
                if terms.is_empty() || matches(&words) {
                    visible.push(row);
                }
            }
        }
        (visible, terms)
    }
}

/// A popup with its top-right corner at `at`, drawn above the dialog: the dialog is itself deferred
/// at priority 3, above `ui::popover_at`'s 2 (as the Notes & templates
/// path list does).
fn above_dialog(at: Point<Pixels>, popup: impl IntoElement) -> AnyElement {
    deferred(anchored().anchor(Anchor::TopRight).position(at).snap_to_window_with_margin(px(8.)).child(popup))
        .with_priority(4)
        .into_any_element()
}

/// A model row's state now: the choice as chat settings (for its label and
/// traits), whether it is saved, the label when it follows another row's,
/// and the catalog it was read against.
#[derive(Clone)]
struct RowModel {
    settings: chat_model::ChatSettings,
    saved: bool,
    follows: Option<&'static str>,
    models: Vec<chat_model::ModelOption>,
}

impl RowModel {
    fn provider(&self) -> chat_model::ProviderId {
        self.settings.provider()
    }

    /// The model's id in the catalog (a Claude alias resolved), else as saved.
    fn model_id(&self) -> Option<String> {
        chat_model::models::chosen(&self.settings, &self.models).map(|m| m.id.clone()).or_else(|| self.settings.model.clone())
    }

    fn option(&self) -> Option<&chat_model::ModelOption> {
        let id = self.settings.model.as_deref();
        match id {
            Some(id) => chat_model::text_generation::find(self.provider(), id, &self.models),
            None => chat_model::models::chosen(&self.settings, &self.models),
        }
    }

    fn label(&self) -> String {
        self.option()
            .map(|m| m.label.clone())
            .or_else(|| self.settings.model.clone())
            .unwrap_or_else(|| format!("{}’s default", self.provider().name()))
    }
}

/// Settings → Chat's model rows and Text generation's (after T3 Code
/// `125b61954`'s Text generation section and its New threads → Model with
/// `TraitsPicker`, behaviour only): each is the chat's model dropup
/// (`chat::model_picker::ModelPicker`) and traits menu behind outline
/// triggers, with a reset; the instructions are the settings file's texts.
/// A chat's rows take every trait (effort, thinking, the context window,
/// fast mode); a one-shot run's take effort alone.
impl SettingsDialog {
    /// The chat hub whose providers list the models (opened if needed).
    fn text_hub(cx: &mut App) -> Option<Entity<crate::chat::ChatHub>> {
        let vault = crate::appearance::vault(cx)?.to_owned();
        crate::chat::hub(&vault, cx)
    }

    fn row_model(row: ModelRow, cx: &mut App) -> Option<RowModel> {
        use crate::chat::model_picker::{self, TextFeature};
        let hub = Self::text_hub(cx)?;
        let (settings, saved, follows) = match row {
            ModelRow::Text(feature) => {
                let saved = model_picker::text_model_setting(feature).is_some();
                let follows = (feature == TextFeature::Suggestions && !saved).then_some("Same as text generation");
                (model_picker::text_model(feature, cx).settings(), saved, follows)
            }
            ModelRow::NewChats => (
                model_picker::new_chat_model().settings(chat_model::RuntimeMode::default()),
                model_picker::new_chat_setting().is_some(),
                None,
            ),
            ModelRow::Tutor => {
                let saved = model_picker::tutor_setting().is_some();
                (model_picker::tutor_model().settings(chat_model::RuntimeMode::default()), saved, (!saved).then_some("Same as new chats"))
            }
        };
        let models = hub.read(cx).service.status(settings.provider()).models.clone();
        Some(RowModel { settings, saved, follows, models })
    }

    /// The row's traits: a one-shot run's effort, or all of a chat's.
    fn row_traits(row: ModelRow, model: &RowModel) -> Vec<chat_model::models::Trait> {
        if model.follows.is_some() {
            return Vec::new();
        }
        match row {
            ModelRow::Text(_) => {
                let choice = chat_model::text_generation::TextModel {
                    provider: model.provider(),
                    model: model.settings.model.clone().unwrap_or_default(),
                    effort: model.settings.effort.clone(),
                };
                chat_model::text_generation::traits(&choice, &model.models)
            }
            ModelRow::NewChats | ModelRow::Tutor => chat_model::models::traits(model.provider(), &model.settings, model.option()),
        }
    }

    /// Saves a chat row's choice (`None`: Automatic, or the same as new chats).
    fn save_chat_row(row: ModelRow, choice: Option<crate::chat::model_picker::ModelChoice>) {
        match row {
            ModelRow::NewChats => crate::chat::model_picker::set_new_chat_setting(choice),
            ModelRow::Tutor => crate::chat::model_picker::set_tutor_setting(choice),
            ModelRow::Text(_) => {}
        }
    }

    /// The dropup, made on first use; its choice saves for the open row.
    fn text_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<crate::chat::model_picker::ModelPicker>> {
        use crate::chat::model_picker::{ModelChoice, ModelPicker, PickerEvent};
        if let Some((picker, _)) = &self.text_picker {
            return Some(picker.clone());
        }
        let hub = Self::text_hub(cx)?;
        let picker = cx.new(|cx| ModelPicker::new(hub, window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this: &mut Self, _, event: &PickerEvent, window, cx| {
            if let (PickerEvent::Choose(provider, model), Some((row, TextPart::Model, _))) = (event, this.text_popup) {
                match row {
                    ModelRow::Text(feature) => crate::chat::model_picker::set_text_model_setting(
                        feature,
                        Some(chat_model::text_generation::TextModel::chosen(*provider, model)),
                    ),
                    ModelRow::NewChats | ModelRow::Tutor => Self::save_chat_row(row, Some(ModelChoice::chosen(*provider, model))),
                }
                this.error = None;
                this.saved = true;
            }
            this.text_popup = None;
            window.focus(&this.focus_handle, cx);
            cx.notify();
        });
        self.text_picker = Some((picker.clone(), subscription));
        Some(picker)
    }

    fn close_text_picker(&mut self, cx: &mut Context<Self>) {
        if let Some((picker, _)) = &self.text_picker {
            picker.update(cx, |picker, cx| picker.close(cx));
        }
    }

    /// Opens `part`'s popup for `row` under its trigger, or closes it.
    pub fn toggle_text_popup(&mut self, row: impl Into<ModelRow>, part: TextPart, window: &mut Window, cx: &mut Context<Self>) {
        let row = row.into();
        let open = self.text_popup.map(|(r, p, _)| (r, p));
        self.close_text_picker(cx);
        self.text_popup = None;
        if open != Some((row, part)) {
            let bounds = self.text_bounds.borrow().get(&(row, part)).copied().unwrap_or_default();
            // Its top-right corner under the trigger's right end: the row's controls end at the dialog's edge.
            let at = point(bounds.right(), bounds.bottom() + px(4.));
            if part == TextPart::Model {
                let state = Self::row_model(row, cx);
                if let (Some(picker), Some(state)) = (self.text_picker(window, cx), state) {
                    let (provider, model) = (state.provider(), state.model_id());
                    picker.update(cx, |picker, cx| picker.open(provider, model, false, window, cx));
                    self.text_popup = Some((row, part, at));
                }
            } else {
                self.text_popup = Some((row, part, at));
            }
        }
        cx.notify();
    }

    /// Saves `feature`'s choice (`None`: its default) and closes the popup.
    pub fn set_text_model(
        &mut self,
        feature: crate::text_models::TextFeature,
        choice: Option<chat_model::text_generation::TextModel>,
        cx: &mut Context<Self>,
    ) {
        crate::chat::model_picker::set_text_model_setting(feature, choice);
        self.row_saved(cx);
    }

    /// Saves a chat row's choice (`None`: its default) and closes the popup.
    pub fn set_chat_model(&mut self, row: ModelRow, choice: Option<crate::chat::model_picker::ModelChoice>, cx: &mut Context<Self>) {
        Self::save_chat_row(row, choice);
        self.row_saved(cx);
    }

    fn row_saved(&mut self, cx: &mut Context<Self>) {
        self.text_popup = None;
        self.close_text_picker(cx);
        self.error = None;
        self.saved = true;
        cx.notify();
    }

    /// The trigger's bounds at the last paint (window coordinates), for verification runs.
    pub fn text_bounds_for_test(&self, row: impl Into<ModelRow>, part: TextPart) -> Option<Bounds<Pixels>> {
        self.text_bounds.borrow().get(&(row.into(), part)).copied()
    }

    /// The effort menu's choice `id` at the last paint, for verification runs.
    pub fn trait_bounds_for_test(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.trait_bounds.borrow().get(id).copied()
    }

    /// The open popup, for verification runs.
    pub fn text_popup_for_test(&self) -> Option<(ModelRow, TextPart)> {
        self.text_popup.map(|(row, part, _)| (row, part))
    }

    /// The dropup, once made, for verification runs.
    pub fn text_picker_for_test(&self) -> Option<Entity<crate::chat::model_picker::ModelPicker>> {
        self.text_picker.as_ref().map(|(picker, _)| picker.clone())
    }

    /// An instructions text area, once shown, for verification runs.
    pub fn instructions_for_test(&self, key: &str) -> Option<Entity<ui::TextareaState>> {
        self.instructions.get(key).map(|(state, _)| state.clone())
    }

    /// A model row's control: the model trigger (the provider's mark and
    /// the model; "Automatic · …", or what it follows), the traits trigger
    /// when the model has any, and a reset when something is chosen.
    fn text_model_control(&mut self, row: ModelRow, pal: ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = Self::row_model(row, cx) else {
            return div().text_style(ui::Type::Small).child("Open a vault to choose a model.").into_any_element();
        };
        let traits = Self::row_traits(row, &state);
        let muted = state.follows.is_some() || (row == ModelRow::NewChats && !state.saved);
        let label = match (state.follows, row) {
            (Some(follows), _) => follows.to_owned(),
            (None, ModelRow::NewChats) if !state.saved => format!("Automatic · {}", state.label()),
            _ => state.label(),
        };
        let key = row.key();
        let measure = |part: TextPart| {
            let bounds = self.text_bounds.clone();
            canvas(
                move |b, _, _| {
                    bounds.borrow_mut().insert((row, part), b);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let model_button = ui::Button::new(SharedString::from(format!("settings-text-model-{key}")))
            .outline()
            .small()
            .bg(pal.background)
            .trailing_icon("chevron-down")
            .accessibility_label(label.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .child(crate::chat::model_picker::provider_icon(state.provider(), 13., pal.foreground))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(200.))
                            .truncate()
                            .text_color(if muted { pal.muted_foreground } else { pal.foreground })
                            .child(label),
                    ),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if ui::press::reopens_click(&format!("settings-model-picker-{key}"), event) {
                    return;
                }
                this.toggle_text_popup(row, TextPart::Model, window, cx);
            }));
        let mut controls = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(6.))
            .child(div().relative().child(model_button).child(measure(TextPart::Model)));
        if let Some(effort) = traits.first() {
            let fast = traits.iter().any(|t| t.kind == chat_model::models::TraitKind::Fast && t.value == "on");
            let traits_button = ui::Button::new(SharedString::from(format!("settings-text-traits-{key}")))
                .outline()
                .small()
                .bg(pal.background)
                .trailing_icon("chevron-down")
                .child(div().text_color(pal.foreground).child(if fast {
                    format!("{} · Fast", chat_model::models::traits_label(&traits))
                } else {
                    chat_model::models::traits_label(&traits)
                }))
                .accessibility_label(format!("{} {}", effort.label, effort.value_label()))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if ui::press::reopens_click(&format!("settings-model-traits-{key}"), event) {
                        return;
                    }
                    this.toggle_text_popup(row, TextPart::Traits, window, cx);
                }));
            controls = controls.child(div().relative().child(traits_button).child(measure(TextPart::Traits)));
        }
        if state.saved {
            let tip = match row {
                ModelRow::Text(crate::text_models::TextFeature::Suggestions) => "Use the text generation model",
                ModelRow::Text(_) => "Reset to the default",
                ModelRow::NewChats => "Back to Automatic",
                ModelRow::Tutor => "Use the model for new chats",
            };
            let reset = ui::Button::new(SharedString::from(format!("settings-text-reset-{key}")))
                .icon("rotate-ccw")
                .quiet()
                .small()
                .tooltip(tip)
                .accessibility_label(tip)
                .on_click(cx.listener(move |this, _, _, cx| match row {
                    ModelRow::Text(feature) => this.set_text_model(feature, None, cx),
                    ModelRow::NewChats | ModelRow::Tutor => this.set_chat_model(row, None, cx),
                }));
            controls = controls.child(div().relative().child(reset).child(measure(TextPart::Reset)));
        }
        controls.into_any_element()
    }

    /// The open model row popup: the dropup, or the traits menu.
    fn text_popup_element(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (row, part, at) = self.text_popup?;
        let key = row.key();
        let weak = cx.entity().downgrade();
        let close = move |_: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                this.text_popup = None;
                this.close_text_picker(cx);
                cx.notify();
            });
        };
        match part {
            TextPart::Model => {
                let picker = self.text_picker.as_ref()?.0.clone();
                Some(above_dialog(
                    at,
                    div()
                        .close_on_press_outside(format!("settings-model-picker-{key}"), move |_, window, cx| close(window, cx))
                        .child(picker),
                ))
            }
            TextPart::Traits => {
                let state = Self::row_model(row, cx)?;
                let traits = Self::row_traits(row, &state);
                let entity = cx.entity();
                self.trait_bounds.borrow_mut().clear();
                let rows = crate::chat::model_picker::trait_rows(
                    "settings-text-trait",
                    &traits,
                    self.trait_bounds.clone(),
                    cx,
                    move |patch, _, cx| match row {
                        ModelRow::Text(feature) => {
                            let mut next = chat_model::text_generation::TextModel {
                                provider: state.provider(),
                                model: state.settings.model.clone().unwrap_or_default(),
                                effort: state.settings.effort.clone(),
                            };
                            if let Some(effort) = patch.effort {
                                next.effort = effort;
                            }
                            entity.update(cx, |this, cx| this.set_text_model(feature, Some(next), cx));
                        }
                        ModelRow::NewChats | ModelRow::Tutor => {
                            // A trait chosen on Automatic keeps that model (T3 saves the shown selection).
                            let mut next = crate::chat::model_picker::ModelChoice::of(&state.settings).with(&patch);
                            next.model = state.model_id();
                            entity.update(cx, |this, cx| this.set_chat_model(row, Some(next), cx));
                        }
                    },
                );
                let menu = ui::Panel::popover().min_w(px(200.)).p(px(4.)).children(rows);
                Some(above_dialog(
                    at,
                    div()
                        .close_on_press_outside(format!("settings-model-traits-{key}"), move |_, window, cx| close(window, cx))
                        .child(menu),
                ))
            }
            TextPart::Reset => None,
        }
    }

    /// An instructions text area, made on first use with the settings
    /// file's text; edits save half a second after the last key, and on close.
    fn instructions_field(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Entity<ui::TextareaState> {
        if let Some((state, _)) = self.instructions.get(key) {
            return state.clone();
        }
        let vault = crate::appearance::vault(cx).map(std::path::Path::to_owned);
        let current = vault
            .as_deref()
            .and_then(|vault| match key {
                "chatTitleInstructions" => chat_store::notes::NoteSettings::read(vault).title_instructions,
                _ => crate::note_suggest::instructions(vault),
            })
            .unwrap_or_default();
        let placeholder = match key {
            "chatTitleInstructions" => "For example: Use sentence case. Name the place or person when there is one.",
            _ => "For example: Prefer the vault’s existing tags. Never suggest #inbox.",
        };
        let state = cx.new(|cx| ui::TextareaState::new(window, cx).auto_grow(3, 10).placeholder(placeholder));
        state.update(cx, |state, cx| state.set_value(current, window, cx));
        let subscription = cx.subscribe(&state, move |this: &mut Self, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                if !this.edited.contains(&key) {
                    this.edited.push(key);
                }
                this._instructions_save = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                    let _ = this.update(cx, |this, cx| this.save_instructions(cx));
                }));
            }
        });
        self.instructions.insert(key, (state.clone(), subscription));
        state
    }

    /// Writes the edited instructions to the settings file.
    pub fn save_instructions(&mut self, cx: &mut Context<Self>) {
        for key in std::mem::take(&mut self.edited) {
            let Some((state, _)) = self.instructions.get(key) else { continue };
            let text = state.read(cx).value().trim().to_owned();
            self.save(key, SettingValue::Text(text), cx);
        }
    }
}

/// Chromium's dark-scheme range colours (the native control, not theme
/// roles): the unfilled track and its border, and the disabled fill.
const TRACK: u32 = 0x3b3b3b;
const TRACK_BORDER: u32 = 0x858585;
const DISABLED_TRACK: u32 = 0x363636;
const DISABLED_BORDER: u32 = 0x626262;
const DISABLED_FILL: u32 = 0x757575;

impl SettingsDialog {
    /// A select: `choices` are labels and whether each is chosen.
    fn select(
        &self,
        key: &'static str,
        _label: SharedString,
        choices: Vec<(SharedString, bool)>,
        pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let bounds = self.bounds.clone();
        if !self.select_keys.borrow().contains(&key) {
            self.select_keys.borrow_mut().push(key);
        }
        let selected = choices.iter().position(|(_, chosen)| *chosen);
        let select = ui::Select::new(SharedString::from(format!("settings-select-{key}")))
            .options(choices.into_iter().map(|(label, _)| label))
            .selected(selected)
            .w(px(200.))
            .on_change(move |ix, window, cx| pick(*ix, window, cx));
        div()
            .relative()
            .child(select)
            .child(
                canvas(
                    move |b, _, _| {
                        bounds.borrow_mut().insert(key, b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    fn render_control(&mut self, control: &Control, pal: ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        match control.clone() {
            Control::Toggle { key, value } => {
                let bounds = self.bounds.clone();
                div()
                    .relative()
                    .child(
                        ui::Switch::new(SharedString::from(format!("settings-toggle-{key}")))
                            .checked(value)
                            .accessibility_label(key)
                            .on_change(cx.listener(move |this, on: &bool, _, cx| this.save(key, SettingValue::Bool(*on), cx))),
                    )
                    .child(
                        canvas(
                            move |b, _, _| {
                                bounds.borrow_mut().insert(key, b);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .into_any_element()
            }
            Control::Select { key, options, current } => {
                let label = options.iter().find(|(id, _)| *id == current).map(|(_, label)| *label).unwrap_or(current);
                let entity = cx.entity();
                let choices = options.iter().map(|(id, label)| (SharedString::from(*label), *id == current)).collect();
                self.select(key, label.into(), choices, move |ix, _, cx| {
                    entity.update(cx, |this, cx| this.save(key, SettingValue::Id(options[ix].0), cx));
                })
            }
            Control::ChatMode => {
                let current = crate::chat::model_picker::new_chat_mode();
                let modes = chat_model::RuntimeMode::ALL;
                let entity = cx.entity();
                let items = modes.iter().map(|mode| (SharedString::from(mode.label()), *mode == current)).collect();
                self.select("chatNewChatMode", current.label().into(), items, move |ix, _, cx| {
                    crate::chat::model_picker::set_new_chat_mode(modes[ix]);
                    entity.update(cx, |this, cx| {
                        this.error = None;
                        this.saved = true;
                        cx.notify();
                    });
                })
            }
            Control::Model(row) => self.text_model_control(row, pal, cx),
            Control::Embeddings => {
                if crate::embeddings::busy(cx) && !self.embeddings_tick {
                    self.embeddings_tick = true;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                        let _ = this.update(cx, |this, cx| {
                            this.embeddings_tick = false;
                            cx.notify();
                        });
                    })
                    .detach();
                }
                crate::embeddings::control(cx)
            }
            Control::Instructions(key) => {
                let state = self.instructions_field(key, window, cx);
                let bounds = self.bounds.clone();
                div()
                    .relative()
                    .w_full()
                    .child(ui::TextArea::new(&state).w_full())
                    .child(
                        canvas(
                            move |b, _, _| {
                                bounds.borrow_mut().insert(key, b);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .into_any_element()
            }
            Control::Range { key, value, min, max, step, unit, disabled } => {
                let draft = self.drafts.get(key).copied().unwrap_or(value);
                let registry = self.bounds.clone();
                let slider = ui::Slider::new(SharedString::from(format!("settings-range-{key}")), draft)
                    .range(min, max)
                    .step(step)
                    .disabled(disabled)
                    .w(px(132.))
                    .on_change(cx.listener(move |this, next: &f32, _, cx| {
                        let track = this.bounds.borrow().get(key).copied().unwrap_or_default();
                        this.drag = Some(Drag { key, track });
                        this.drafts.insert(key, *next);
                        cx.notify();
                    }))
                    .on_commit(cx.listener(move |this, next: &f32, _, cx| {
                        this.drag = None;
                        this.drafts.insert(key, *next);
                        this.commit_range(key, cx);
                    }));
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w(px(200.))
                    .child(
                        div().relative().child(slider).child(
                            canvas(
                                move |bounds, _, _| {
                                    registry.borrow_mut().insert(key, bounds);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        ),
                    )
                    .child(div().min_w(px(50.)).text_right().text_style(ui::Type::Small).child(range_text(draft, unit)))
                    .into_any_element()
            }
            Control::Value(text) => div().text_style(ui::Type::Small).child(text).into_any_element(),
            Control::Vault(name) => div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_style(ui::Type::Small)
                .whitespace_nowrap()
                .child(ui::Icon::new("folder").size(ui::IconSize::Sm))
                .child(div().min_w_0().truncate().child(name.clone()))
                .child(ui::Button::new("change-vault").label("Change…").outline().small().on_click(|_, window, cx| {
                    close_in(window, cx);
                    window.dispatch_action(Box::new(crate::appearance::OpenVault), cx);
                }))
                .into_any_element(),
            Control::Fixed(text) => div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_style(ui::Type::Small)
                .whitespace_nowrap()
                .child(ui::Icon::new("check").size(ui::IconSize::Sm).color(pal.success))
                .child(text)
                .into_any_element(),
            Control::Creation => crate::launcher::creation_settings::form(&mut self.creation, window, cx).into_any_element(),
            Control::CodeFolder => crate::code::settings::folder_control(window, cx),
            Control::LanguageServers => crate::code::settings::servers_control(cx),
            Control::Organize(id, _) => crate::organize::settings::control(id, window, cx),
            Control::Browsing(id) => crate::browsing::settings::control(id, close_in, window, cx),
            Control::Keys(keys) => div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(6.))
                .children(keys.iter().map(|(label, bound)| div().when(!bound, |d| d.opacity(0.45)).child(ui::Kbd::new(label.clone()))))
                .into_any_element(),
            Control::KeymapFile => div()
                .flex()
                .gap(px(8.))
                .child(
                    ui::Button::new("keymap-open")
                        .label("Open keymap.json")
                        .outline()
                        .small()
                        .on_click(|_, _, cx| crate::keymap::open_keymap_file(cx)),
                )
                .child(ui::Button::new("keymap-reload").label("Reload").outline().small().on_click(cx.listener(|_, _, _, cx| {
                    crate::keymap::reload(cx);
                    cx.notify();
                })))
                .into_any_element(),
        }
    }

    fn render_preview(&self, pal: ui::Colors, cx: &App) -> AnyElement {
        let settings = crate::appearance::settings(cx);
        let family = crate::editor::theme::body_family(settings.font_family);
        let (size, line) = (settings.font_size, settings.font_size * settings.line_height);
        // `.settings-preview p` sets the note font on every paragraph,
        // `.settings-help`'s included (it only keeps the muted colour).
        let paragraph = |text: &'static str| div().font_family(family.clone()).text_size(px(size)).line_height(px(line)).child(text);
        div()
            .mt(px(28.))
            .text_color(pal.document_foreground)
            .child(
                div()
                    .font_family(::ui::FONT)
                    .text_size(px(14.))
                    .line_height(px(14. * 1.4))
                    .font_weight(FontWeight::MEDIUM)
                    .mb(px(16.))
                    .child("Note preview"),
            )
            .child(
                div()
                    .font_family(family.clone())
                    .text_size(px(size * 1.15))
                    .line_height(px(size * 1.15 * 1.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mt(px(12.))
                    .mb(px(8.))
                    .child("A little room for your thoughts"),
            )
            .child(paragraph(
                "Collect an idea, follow a connection, and leave space for the next one. Your notes should feel comfortable to read.",
            ))
            .child(
                paragraph("Live-preview headings stay compact while you write. Reading view keeps the full heading hierarchy.")
                    .text_color(pal.muted_foreground)
                    .pt(px(14.)),
            )
            .into_any_element()
    }
}

impl Focusable for SettingsDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = *ui::colors(cx);
        let viewport = window.viewport_size();
        // `width: min(980px, calc(100vw - 48px)); height: min(710px, calc(100vh - 64px))`.
        let width = px(980.).min(viewport.width - px(48.)).max(px(0.));
        let height = px(710.).min(viewport.height - px(64.)).max(px(0.));
        let (rows, terms) = self.visible_rows(cx);
        let searching = !terms.is_empty();
        // Text generation's triggers measure themselves as they paint.
        self.text_bounds.borrow_mut().clear();
        let query = self.query.read(cx).value().to_string();
        // `ribbonMatches`: the ribbon's icons count as matches.
        let builder_matches = |catalog: &crate::workspace::ribbon::builder::Catalog, category: Category| {
            if searching || self.category == category {
                crate::workspace::ribbon::builder::RibbonBuilder::match_count(catalog, if searching { &query } else { "" }, cx)
            } else {
                0
            }
        };
        let ribbon_matches = builder_matches(&crate::workspace::ribbon::builder::RIBBON, Category::Ribbon);
        let drawer_matches = builder_matches(&crate::workspace::floats::CATALOG, Category::PaneDrawer);
        let match_count = rows.len() + ribbon_matches + drawer_matches;

        let nav = div().id("settings-nav").flex_1().overflow_y_scroll().flex().flex_col().gap(px(4.)).min_h_0().children(
            Category::ALL.into_iter().map(|category| {
                let current = !searching && category == self.category;
                ui::ListItem::new(SharedString::from(format!("settings-category-{}", category.label())), category.label())
                    .icon(category.icon())
                    .with_size(ui::Size::Lg)
                    .selected(current)
                    .flex_shrink_0()
                    .on_click(cx.listener(move |this, _, window, cx| this.set_category(category, window, cx)))
            }),
        );
        let vault = crate::appearance::vault(cx).and_then(|v| v.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let sidebar = div()
            .flex()
            .flex_col()
            .w(px(220.))
            .h_full()
            .flex_shrink_0()
            .pt(px(28.))
            .px(px(14.))
            .pb(px(18.))
            .bg(pal.background)
            .border_r_1()
            .border_color(pal.border)
            .child(div().mx(px(12.)).mb(px(20.)).text_style(ui::Type::Heading).child("Settings"))
            .child(ui::TextField::new(&self.query).with_size(ui::Size::Lg).leading_icon("search").mb(px(16.)).when(
                !query.is_empty(),
                |field| {
                    field.trailing(ui::Button::new("settings-search-clear").icon("x").quiet().xsmall().tooltip("Clear search").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.query.update(cx, |state, cx| state.set_value("", window, cx));
                            cx.notify();
                        }),
                    ))
                },
            ))
            .child(nav)
            .child(
                div()
                    .mt_auto()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .pt(px(18.))
                    .px(px(12.))
                    .min_w_0()
                    .text_color(pal.muted_foreground)
                    .child(ui::Icon::new("folder"))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_style(ui::Type::Body)
                            .child(div().truncate().text_color(pal.foreground).child(vault))
                            .child(div().text_style(ui::Type::Caption).child("Vault preferences")),
                    ),
            );

        let current = self.category;
        let (title, subtitle) = if searching {
            let trimmed = query.trim();
            ("Search settings".to_owned(), format!("{match_count} {} for “{trimmed}”", if match_count == 1 { "match" } else { "matches" }))
        } else {
            (current.label().to_owned(), current.description().to_owned())
        };
        let header = div()
            .flex()
            .justify_between()
            .items_start()
            .gap(px(16.))
            .pt(px(30.))
            .px(px(30.))
            .pb(px(20.))
            .flex_shrink_0()
            .child(
                div()
                    .min_w_0()
                    .child(div().mb(px(6.)).text_style(ui::Type::Display).child(title))
                    .child(div().text_style(ui::Type::Body).text_color(pal.muted_foreground).child(subtitle)),
            )
            .child(
                ui::Button::new("settings-close")
                    .icon("x")
                    .quiet()
                    .flex_shrink_0()
                    .mt(px(-6.))
                    .mr(px(-10.))
                    .tooltip_with(::ui::Tip::new("Close settings").shortcut("Esc"))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );

        let mut content_children: Vec<AnyElement> = Vec::new();
        for (builder, _) in self.ribbon.iter().chain(self.drawer.iter()) {
            let query = if searching { query.clone() } else { String::new() };
            builder.update(cx, |builder, cx| builder.set_query(&query, cx));
        }
        for (drawer, matches) in [(false, ribbon_matches), (true, drawer_matches)] {
            if matches > 0 {
                let element = self.builder_element(drawer, if searching { &query } else { "" }, cx);
                content_children.push(div().pb(px(20.)).child(element).into_any_element());
            }
        }
        for row in &rows {
            let control = self.render_control(&row.control, pal, window, cx);
            let shortcut = matches!(row.control, Control::Keys(_));
            let copy = div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .when(searching, |c| c.child(ui::Badge::new(row.category.label()).tone(ui::Tone::Accent).self_start().mb(px(6.))))
                .child(div().text_style(ui::Type::Large).font_weight(FontWeight::MEDIUM).child(row.title))
                .child(
                    div()
                        .mt(px(4.))
                        .text_style(if shortcut { ui::Type::Caption } else { ui::Type::Small })
                        .text_color(pal.muted_foreground)
                        .child(row.description.clone()),
                );
            // Notes & templates' row is a block: its form below the copy.
            let block = matches!(row.control, Control::Creation | Control::Organize(_, true) | Control::Instructions(_));
            content_children.push(
                div()
                    .flex()
                    .when(block, |row| row.flex_col().items_start().gap(px(16.)))
                    .when(!block, |row| row.items_center().justify_between().gap(px(24.)))
                    .py(px(20.))
                    .border_b_1()
                    .border_color(pal.border)
                    .child(copy)
                    .child(if block {
                        div().w_full().child(control)
                    } else {
                        div().flex_none().max_w(relative(0.48)).text_color(pal.muted_foreground).child(control)
                    })
                    .into_any_element(),
            );
        }
        if !searching && current == Category::Appearance {
            content_children.push(self.render_preview(pal, cx));
        }
        if let Some(popup) = self.text_popup_element(cx) {
            content_children.push(popup);
        }
        if !searching && current == Category::Hotkeys {
            let errors = crate::keymap::errors(cx);
            if !errors.is_empty() {
                // keymap.json's mistakes, each naming what is supported.
                content_children.insert(
                    3.min(content_children.len()),
                    ui::Callout::new(format!("keymap.json: {}", errors.join(" "))).tone(ui::Tone::Danger).mt(px(16.)).into_any_element(),
                );
            }
            if self.hotkeys_here.is_some() {
                content_children.insert(
                    3.min(content_children.len()),
                    ui::Callout::new("Only the keys that work where focus was (⌘? or ? in Vim mode).")
                        .tone(ui::Tone::Accent)
                        .action(ui::Button::new("hotkeys-show-all").label("Show all").outline().small().on_click(cx.listener(
                            |this, _, _, cx| {
                                this.hotkeys_here = None;
                                cx.notify();
                            },
                        )))
                        .mt(px(16.))
                        .into_any_element(),
                );
            }
            content_children.push(
                ui::Callout::new("Every key comes from the shortcut registry (docs/keymaps.md). Vim mode’s keys work in normal mode only, never while you type.").tone(ui::Tone::Neutral).mt(px(16.)).into_any_element(),
            );
        }
        if match_count == 0 {
            content_children.push(
                ui::EmptyState::new("No settings found")
                    .icon("search")
                    .description("Try “font”, “inbox”, or “keyboard”.")
                    .action(ui::Button::new("settings-clear-search").label("Clear search").outline().small().on_click(cx.listener(
                        |this, _, window, cx| {
                            this.query.update(cx, |state, cx| state.set_value("", window, cx));
                            cx.notify();
                        },
                    )))
                    .py(px(60.))
                    .into_any_element(),
            );
        }
        // The scrollbar goes on a frame that doesn't scroll: inside the
        // scrolling area its track moved with the content, so the thumb
        // looked stuck.
        let content = div()
            .id("settings-content-frame")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("settings-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // The thin scrollbar's gutter is kept at the right.
                    .pl(px(30.))
                    .pr(px(30.) + GUTTER)
                    .pb(px(28.))
                    .children(content_children),
            )
            .vertical_scrollbar(&self.scroll);
        // `dialog p { font-size: 13px }` (the global dialog rule) with
        // `.settings-footer p`'s line height; the version keeps 11px.
        let status: AnyElement = match &self.error {
            Some(error) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(pal.danger)
                .child(ui::Icon::new("circle-alert").size(ui::IconSize::Sm).color(pal.danger))
                .child(div().min_w_0().child(format!("Couldn’t save. {error} Try the control again.")))
                .into_any_element(),
            None if self.saved => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(ui::Icon::new("check").size(ui::IconSize::Sm).color(pal.success))
                .child("Changes saved")
                .into_any_element(),
            None if self.category == Category::Notes => div().child("Use Save note settings to apply changes").into_any_element(),
            None => div().child("Changes save automatically").into_any_element(),
        };
        let status = div().min_w_0().text_style(ui::Type::Body).child(status);
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .min_h(px(46.))
            .py(px(13.))
            .px(px(30.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(pal.border)
            .text_color(pal.muted_foreground)
            .text_style(ui::Type::Caption)
            .child(status)
            .child(div().flex_none().whitespace_nowrap().child(format!("Notolibra · {}", env!("CARGO_PKG_VERSION"))));

        let main = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(header)
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(content))
            .child(footer);

        // The floating material, as every dialog's (`ui::Dialog`): the
        // floating panes' opacity, a blur under it (`ui::modal_frame`), and
        // no shadow while translucent (it would show through). Macklin,
        // October 31, 2026: the pane settings are "definitely followed for
        // floating/popover/dialogs/etc".
        let opacity = ui::dialog_opacity();
        let translucent = opacity < 0.999;
        let panel = div()
            .id("settings-dialog")
            .relative()
            .flex()
            .w(width)
            .h(height)
            .overflow_hidden()
            .border_1()
            .border_color(pal.border)
            .rounded(ui::radius::XL)
            .bg(pal.surface_sunken)
            .text_color(pal.foreground)
            .font_family(ui::FONT)
            .text_style(ui::Type::Body)
            .when(!translucent, |d| d.shadow(ui::Elevation::Lg.shadows()))
            .when(translucent, |d| d.opacity(opacity))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(ui::modal_frame(MODAL_KEY, ui::radius::XL))
            .child(sidebar)
            .child(main);

        div()
            .id("settings-backdrop")
            .key_context("SettingsDialog")
            .track_focus(&self.focus_handle)
            .occlude()
            .size_full()
            // `.settings-dialog::backdrop { background: #0009 }`, in every
            // theme; clear while dialogs are translucent, as every modal's
            // (`ui::modal_scrim`).
            .bg(if translucent { gpui_kit::transparent_black() } else { rgba(0x00000099).into() })
            .flex()
            .items_center()
            .justify_center()
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| this.close(window, cx)))
            .capture_action(cx.listener(|this, _: &InputEscape, window, cx| {
                // An open suggestion list (Notes & templates) takes Escape first,
                // and the model dropup's search (it closes itself).
                if this.creation.as_ref().is_some_and(|form| form.read(cx).picker_open())
                    || matches!(this.text_popup, Some((_, TextPart::Model, _)))
                {
                    return;
                }
                cx.stop_propagation();
                this.close(window, cx);
            }))
            // A click on the backdrop closes (`event.target === event.currentTarget`).
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would shadow the standard one.
    use super::{Category, Control, range_text, range_value, rows};
    use note_model::settings::Settings;

    #[test]
    fn ranges_snap_to_their_steps() {
        assert_eq!(range_value(8., 132., 12., 24., 1.), 12.);
        assert_eq!(range_value(124., 132., 12., 24., 1.), 24.);
        assert_eq!(range_value(66., 132., 12., 24., 1.), 18.);
        assert!((range_value(66., 132., 1.2, 2., 0.1) - 1.6).abs() < 1e-5);
        assert_eq!(range_value(-50., 132., 480., 1100., 20.), 480.);
        assert_eq!(range_text(16., " px"), "16 px");
        assert_eq!(range_text(1.2 + 0.1 * 5., ""), "1.7");
        assert_eq!(range_text(2., ""), "2");
    }

    #[test]
    fn rows_cover_the_honoured_settings() {
        let settings = Settings { readable_width: false, ..Settings::default() };
        let rows = rows(&settings, Some(std::path::Path::new("/tmp/Notes")), crate::keymap::Mode::Regular, crate::keymap::Mode::Regular);
        let width = rows.iter().find(|r| r.id == "width").unwrap();
        assert!(matches!(width.control, Control::Range { disabled: true, .. }));
        assert_eq!(rows.iter().filter(|r| r.category == Category::Math).count(), 12);
        assert_eq!(rows.iter().find(|r| r.id == "vault").unwrap().control, Control::Vault("Notes".into()));
        for category in Category::ALL {
            // Hotkeys', Ribbon's and Pane drawer's content isn't rows.
            assert!(
                matches!(category, Category::Hotkeys | Category::Ribbon | Category::PaneDrawer)
                    || rows.iter().any(|r| r.category == category),
                "{category:?}"
            );
        }
    }
}
