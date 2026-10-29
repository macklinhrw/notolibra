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

use crate::icons;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape as InputEscape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::{ThemeId, Var};
use note_model::settings::{SettingValue, Settings};

/// The thin scrollbar's gutter (`scrollbar-gutter: stable`).
const GUTTER: Pixels = px(11.);

/// `font: 13px/1.5 -apple-system` on the root, which the dialog inherits.
const UI_FONT: &str = ".SystemUIFont";

actions!(settings_dialog, [CloseSettings]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    General,
    /// The ribbon's arrangement (`crate::workspace::ribbon::builder`).
    Ribbon,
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
    Appearance,
    Files,
    /// Dark mode for web pages (`dark_mode`): app-wide, not the vault's.
    WebPages,
    /// The Code applet's (`crate::code::settings`).
    Code,
    Hotkeys,
}

impl Category {
    /// The Electron dialog's order.
    /// Web pages is the native app's own (the Electron app has no browser).
    pub const ALL: [Category; 15] = [Category::General, Category::Ribbon, Category::Editor, Category::Math, Category::Notes, Category::Calendar, Category::Notifications, Category::Tasks, Category::Pomodoro, Category::Chat, Category::Appearance, Category::Code, Category::Files, Category::WebPages, Category::Hotkeys];

    pub fn label(self) -> &'static str {
        match self {
            Category::General => "General",
            Category::Ribbon => "Ribbon",
            Category::Editor => "Editor",
            Category::Math => "Math",
            Category::Notes => "Notes & templates",
            Category::Calendar => "Calendar",
            Category::Notifications => "Notifications",
            Category::Tasks => "Tasks",
            Category::Pomodoro => "Pomodoro",
            Category::Chat => "Chat",
            Category::Appearance => "Appearance",
            Category::Files => "Files & links",
            Category::WebPages => "Web pages",
            Category::Code => "Code",
            Category::Hotkeys => "Hotkeys",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Category::General => "Your vault, your files, your workspace.",
            Category::Ribbon => "Choose your shortcuts and put them in reach.",
            Category::Editor => "Make writing feel right.",
            Category::Math => "Render equations and type LaTeX with fewer keystrokes.",
            Category::Notes => "Unique notes, templates, daily notes, and periodic reviews.",
            Category::Calendar => "Navigate your daily notes.",
            Category::Notifications => "Due tasks and reminders from your notes.",
            Category::Tasks => "The completion log, and syncing tasks with Macklin Life.",
            Category::Pomodoro => "Focus sessions, breaks and the focus log.",
            Category::Chat => "The model new chats start on, and when Claude compacts a long conversation.",
            Category::Appearance => "Adjust how your notes look and read.",
            Category::Files => "Choose how notes are created and opened.",
            Category::WebPages => "Home page, search engine, new tabs, dark mode, video letterboxing, history and importing for the pages you browse. Saved for the app, not this vault.",
            Category::Code => "The Code applet: which files it opens, where new ones go, and language servers.",
            Category::Hotkeys => "Keyboard shortcuts for moving around your workspace.",
        }
    }

    /// The Lucide icon (`Settings2`, `TextCursorInput`, …).
    fn icon(self) -> &'static str {
        match self {
            Category::General => "settings-2",
            Category::Ribbon => "panel-left",
            Category::Editor | Category::Math => "text-cursor-input",
            Category::Notes => "book-open",
            Category::Calendar => "calendar-days",
            Category::Notifications => "bell",
            Category::Tasks => "list-todo",
            Category::Pomodoro => "timer",
            Category::Chat => "message-square",
            Category::Appearance => "palette",
            Category::Files => "folder",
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
    /// A shortcut's `kbd` (Hotkeys).
    Keys(&'static str),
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub category: Category,
    pub title: &'static str,
    pub description: SharedString,
    pub control: Control,
}

/// The shortcuts the native app has, in the Electron list's order and
/// wording (`shortcuts` in SettingsDialog.tsx).
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Open settings", "Mod+,"),
    ("Save now / retry saving", "Mod+S"),
    ("Indent list item", "Tab"),
    ("Outdent list item", "Shift+Tab"),
    ("Line break within a list item", "Shift+Enter"),
    // The browser's (`crate::browsing`), Firefox's keys.
    ("Show browsing history", "Mod+Shift+H"),
    ("Show web bookmarks", "Mod+Shift+O"),
    ("Bookmark the page", "Mod+D"),
    // Zen mode (`crate::workspace::zen`).
    ("Toggle Zen mode", "Ctrl+Mod+Z"),
    // Workspaces (`crate::workspace::spaces`): Zen's and the Electron app's keys, and by place.
    ("Previous workspace", "Ctrl+Alt+Q"),
    ("Next workspace", "Ctrl+Alt+E"),
    ("Workspace by its place (9: the last)", "Ctrl+1…9"),
];

fn toggle(id: &'static str, category: Category, key: &'static str, title: &'static str, description: &'static str, settings: &Settings) -> Row {
    let value = settings.boolean(key).unwrap_or_default();
    Row { id, category, title, description: description.into(), control: Control::Toggle { key, value } }
}

/// The rows, in the Electron dialog's order, for the settings the native
/// app honours.
pub fn rows(settings: &Settings, vault: Option<&std::path::Path>) -> Vec<Row> {
    use Category::*;
    let math = |id, key, title, description| toggle(id, Math, key, title, description, settings);
    let mut rows = vec![
        math("mathRendering", "mathRendering", "Render LaTeX", "Show inline $\u{2026}$, in-text $$\u{2026}$$, and display equations in Write and Read. Click an equation to edit its source."),
        math("mathSnippets", "mathSnippets", "Math snippets", "Use familiar shortcuts such as @a for alpha, // for fractions, sq for roots, and pmat for a matrix. mk and dm start equations outside math."),
        math("mathAutoExpand", "mathAutoExpand", "Automatic snippet expansion", "Expand automatic shortcuts as you type. Turn off to expand with Tab. Pasting and IME composition never trigger expansion."),
        math("mathCompletion", "mathCompletion", "LaTeX command suggestions", "Suggest commands after a backslash inside equations. Choose with the arrow keys and Enter."),
        math("mathEditPreview", "mathEditPreview", "Preview while editing", "Show the current equation above the caret after a short typing pause. The popup does not move your text."),
        math("mathPairs", "mathPairs", "Pair math delimiters", "Close dollar signs and math brackets, skip closing delimiters, and delete empty pairs together."),
        math("mathAutoFraction", "mathAutoFraction", "Automatic fractions", "Type / after a number, variable, or bracketed expression to make it the numerator. Tab leaves the denominator."),
        math("mathAutoSubscript", "mathAutoSubscript", "Automatic numeric subscripts", "Turn x2 into x_{2} while typing in math. Text inside \\text{\u{2026}} stays literal."),
        math("mathMatrixShortcuts", "mathMatrixShortcuts", "Matrix shortcuts", "Inside matrices, cases, and aligned equations: Tab inserts a column separator; Enter inserts a new row. Snippet fields take precedence."),
        math("mathTabOut", "mathTabOut", "Tab out of brackets", "After completing snippet fields, Tab steps past a closing math bracket or dollar delimiter."),
        math("mathBracketMatching", "mathBracketMatching", "Highlight matching brackets", "Highlight matching brackets while writing formulas."),
        math("mathSelectionShortcuts", "mathSelectionShortcuts", "Selection shortcuts", "Select math, then type S for square root, C to cancel, U for underbrace, O for overbrace, or B to box it."),
    ];
    let vault_name = vault.and_then(|v| v.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let vault_path = vault.map(|v| v.display().to_string()).unwrap_or_default();
    rows.push(Row { id: "vault", category: General, title: "Current vault", description: vault_path.into(), control: Control::Vault(vault_name.into()) });
    rows.push(Row { id: "autosave", category: General, title: "Automatically save edits", description: "Your edits save as you write, including changes to properties and tables.".into(), control: Control::Fixed("Always on") });
    rows.push(Row {
        id: "storage",
        category: General,
        title: "Settings storage",
        description: "Preferences are saved for this vault in .second-brain/settings.md. Other properties and prose in that file are preserved.".into(),
        control: Control::Value("Local Markdown".into()),
    });
    // App-wide, in the chat store (`crate::chat::model_picker::new_chat_model`).
    rows.push(Row {
        id: "chatNewChatModel",
        category: Chat,
        title: "Model for new chats",
        description: "The model a new chat starts on. Automatic uses the model you last chose or sent with, and Claude’s default before that.".into(),
        control: Control::ChatModel,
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
        control: Control::Select { key: "defaultMode", options: vec![("write", "Write · live preview"), ("read", "Read")], current: settings.default_mode.id() },
    });
    rows.push(toggle("pair", Editor, "autoPair", "Auto-close formatting", "Add matching Markdown delimiters for emphasis, bold, strikethrough, and code, including in table cells.", settings));
    rows.push(toggle("guides", Editor, "indentationGuides", "Indentation guides", "Show the vertical lines connecting nested list items.", settings));
    rows.push(Row {
        id: "theme",
        category: Appearance,
        title: "Color theme",
        description: "Colors for notes, panes, and app controls. Saved for this vault.".into(),
        control: Control::Select { key: "theme", options: ThemeId::ALL.iter().map(|t| (t.id(), t.label())).collect(), current: settings.theme.id() },
    });
    rows.push(Row {
        id: "font",
        category: Appearance,
        title: "Note font",
        description: "Used for your notes. App controls keep their familiar typeface.".into(),
        control: Control::Select { key: "fontFamily", options: vec![("inter", "Inter"), ("system", "System"), ("serif", "Georgia")], current: settings.font_family.id() },
    });
    let range = |key, value, min, max, step, unit, disabled| Control::Range { key, value, min, max, step, unit, disabled };
    rows.push(Row { id: "font-size", category: Appearance, title: "Font size", description: "The base text size in Write and Read views.".into(), control: range("fontSize", settings.font_size, 12., 24., 1., " px", false) });
    rows.push(Row { id: "line-height", category: Appearance, title: "Line spacing", description: "Give the lines of your notes more or less breathing room.".into(), control: range("lineHeight", settings.line_height, 1.2, 2., 0.1, "", false) });
    rows.push(toggle("readable", Appearance, "readableWidth", "Readable line length", "Keep notes in a centered column. Turn off to use the available pane width.", settings));
    rows.push(Row {
        id: "width",
        category: Appearance,
        title: "Note width",
        description: "Maximum width of the reading column when readable line length is on.".into(),
        // `<fieldset disabled={!settings.readableWidth}>`.
        control: range("lineWidth", settings.line_width, 480., 1100., 20., " px", !settings.readable_width),
    });
    rows.push(toggle("extensions", Files, "showMarkdownExtensions", "Show Markdown extensions", "Display .md endings in the file sidebar.", settings));
    rows.push(toggle("auto-reveal", Files, "autoRevealFiles", "Auto-reveal current file", "Expand folders and scroll to notes when you open them. When off, use Reveal current file to locate a note.", settings));
    rows.push(toggle("icons", Files, "showMarkdownIcons", "Show Markdown file icons", "Display icons beside Markdown files. Other file types keep their icons.", settings));
    rows.push(toggle(
        "savedPageImages",
        Files,
        "savedPageImages",
        "Save images with saved pages",
        "The browser’s Save page downloads a page’s images into the vault, in an attachments folder beside the notes, so they last. When off, notes link to the images on the web.",
        settings,
    ));
    // Native only, and app-wide: off, the Electron app's lists are read and
    // this app's changes stay here (`crate::tools::prefs`).
    rows.push(Row {
        id: "share-electron",
        category: Files,
        title: "Share bookmarks and recent files with the Electron app",
        description: "Writes this app’s bookmarks and recent files into the Electron app’s local storage while it is closed, after copying it aside. Off, they are only read from it, and the Electron app’s data is never changed.".into(),
        control: Control::Toggle { key: "shareElectronStorage", value: crate::tools::prefs::write_back_enabled() },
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
        control: Control::Select { key: "calendarWeekStart", options: vec![("sunday", "Sunday"), ("monday", "Monday")], current: if settings.calendar_monday { "monday" } else { "sunday" } },
    });
    rows.push(toggle("calendarConfirmCreate", Calendar, "calendarConfirmCreate", "Confirm before creating a daily note", "Ask before creating a missing date. Use the daily note folder, filename format, and template from Notes & templates.", settings));
    rows.push(toggle("calendarNoteDots", Calendar, "calendarNoteDots", "Show daily note indicators", "A dot marks existing notes matching your daily note folder and filename format.", settings));
    crate::organize::settings_rows(&mut rows, settings);
    rows.push(toggle("openCodeInApplet", Code, "openCodeInApplet", "Open code files in the Code applet", "Links and Files open code files (.py, .ts, .go, .rs and others) in the Code applet. Turn off to open them in your computer’s default app instead.", settings));
    rows.push(Row { id: "codeFolder", category: Code, title: "Code folder", description: "Where the Code applet creates new files. Subfolders typed in a new file’s name go inside it.".into(), control: Control::CodeFolder });
    rows.push(Row { id: "languageServers", category: Code, title: "Language servers", description: "Completion, problems, hover and go to definition come from these. TypeScript and Pyright come with the Second Brain app; the others are used when installed.".into(), control: Control::LanguageServers });
    // The home page, search engine and new tabs (`crate::browsing::settings`).
    rows.extend(crate::browsing::settings::start_rows());
    rows.extend(web_rows(&crate::dark_mode::settings()));
    // History and importing (`crate::browsing::settings`).
    rows.extend(crate::browsing::settings::rows());
    rows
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
            control: Control::Range { key, value: dark.filter(filter) as f32, min: min as f32, max: max as f32, step: 1., unit: "%", disabled: false },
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
            deferred(anchored().position(point(px(0.), px(0.))).child(div().w(viewport.width).h(viewport.height).child(dialog))).with_priority(3)
        }))
    }
}

/// Mounts the dialog's layer over every window; call before opening any.
pub fn register(cx: &mut App) {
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
    cx.bind_keys([KeyBinding::new("escape", CloseSettings, Some("SettingsDialog"))]);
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
    if let Some(layer) = layer(window, cx) {
        layer.update(cx, |layer, cx| {
            layer.dialog = None;
            cx.notify();
        });
    }
}

/// A range being dragged: its key and its track's bounds.
struct Drag {
    key: &'static str,
    track: Bounds<Pixels>,
}

pub struct SettingsDialog {
    focus_handle: FocusHandle,
    category: Category,
    query: Entity<InputState>,
    /// The footer's state: a save failed (`error`), or one succeeded.
    error: Option<String>,
    saved: bool,
    /// Ranges' values while dragged or stepped (`draft`), by key.
    drafts: HashMap<&'static str, f32>,
    drag: Option<Drag>,
    /// Each control's bounds at the last paint (a range's track), by key.
    bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    range_focus: HashMap<&'static str, FocusHandle>,
    /// Notes & templates' form, once shown.
    creation: Option<Entity<crate::launcher::creation_settings::CreationSettingsForm>>,
    /// Settings → Ribbon, once shown, and its saves (for the footer).
    ribbon: Option<(Entity<crate::workspace::ribbon::builder::RibbonBuilder>, Subscription)>,
    scroll: ScrollHandle,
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
            drafts: HashMap::new(),
            drag: None,
            bounds: Rc::new(RefCell::new(HashMap::new())),
            range_focus: HashMap::new(),
            creation: None,
            ribbon: None,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        }
    }

    pub fn category(&self) -> Category {
        self.category
    }

    /// Settings → Ribbon, once shown, for verification runs.
    pub fn ribbon_builder(&self) -> Option<Entity<crate::workspace::ribbon::builder::RibbonBuilder>> {
        self.ribbon.as_ref().map(|(builder, _)| builder.clone())
    }

    /// Settings → Ribbon: the builder, made on first use, told the search.
    fn ribbon_element(&mut self, query: &str, cx: &mut Context<Self>) -> AnyElement {
        use crate::workspace::ribbon::builder::{BuilderEvent, RibbonBuilder};
        let builder = match &self.ribbon {
            Some((builder, _)) => builder.clone(),
            None => {
                let builder = cx.new(RibbonBuilder::new);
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
                self.ribbon = Some((builder.clone(), subscription));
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

    /// `save(patch)`: nothing when the value is unchanged; otherwise the
    /// footer says it saved or why it couldn't.
    pub fn save(&mut self, key: &'static str, value: SettingValue, cx: &mut Context<Self>) {
        if key == "shareElectronStorage" {
            // App-wide, in the support folder; never in the vault's settings.
            if let SettingValue::Bool(on) = value {
                crate::tools::prefs::set_write_back(on, cx);
            }
            self.error = None;
            self.saved = true;
            cx.refresh_windows();
            return;
        }
        if key.starts_with("browser") && crate::browsing::settings::save(key, &value) {
            // App-wide, in the browser data store.
            self.error = None;
            self.saved = true;
            cx.refresh_windows();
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
        let all = rows(crate::appearance::settings(cx), crate::appearance::vault(cx));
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
        for (title, keys) in SHORTCUTS {
            let shown = if terms.is_empty() { self.category == Category::Hotkeys } else { matches(&format!("{title} {keys} hotkeys keyboard shortcuts")) };
            if shown {
                visible.push(Row { id: title, category: Category::Hotkeys, title, description: SharedString::default(), control: Control::Keys(keys) });
            }
        }
        (visible, terms)
    }
}

/// The palette roles the dialog uses, read as each render starts.
#[derive(Clone, Copy)]
struct Pal {
    sidebar: Hsla,
    window: Hsla,
    border: Hsla,
    text: Hsla,
    muted: Hsla,
    accent: Hsla,
    accent_soft: Hsla,
    accent_ink: Hsla,
    hover: Hsla,
    hover_text: Hsla,
    control_border: Hsla,
    note_link: Hsla,
    note_text: Hsla,
    green: Hsla,
    danger: Hsla,
    scrollbar: Hsla,
}

impl Pal {
    fn new(cx: &App) -> Pal {
        let c = crate::appearance::colors(cx);
        Pal {
            sidebar: c[Var::Sidebar],
            window: c[Var::Window],
            border: c[Var::Border],
            text: c[Var::Text],
            muted: c[Var::Muted],
            accent: c[Var::Accent],
            accent_soft: c[Var::AccentSoft],
            accent_ink: c[Var::AccentInk],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            control_border: c[Var::ControlBorder],
            note_link: c[Var::NoteLink],
            note_text: c[Var::NoteText],
            green: c[Var::Green],
            danger: c[Var::Danger],
            scrollbar: c[Var::Scrollbar],
        }
    }
}

/// `SettingsDialog.tsx` passes sizes from 14 to 24px, but `svg { width: 16px;
/// height: 16px }` overrides Lucide's attributes, so Electron draws every
/// icon here at 16px (`capture-electron-icons.mjs`); only the select's
/// arrow, Chromium's rather than an `svg`, keeps its own size.
fn icon(name: &str, color: Hsla) -> Svg {
    icons::icon(name, icons::DEFAULT, color)
}

/// Chromium's dark-scheme range colours (the native control, not theme
/// roles): the unfilled track and its border, and the disabled fill.
const TRACK: u32 = 0x3b3b3b;
const TRACK_BORDER: u32 = 0x858585;
const DISABLED_TRACK: u32 = 0x363636;
const DISABLED_BORDER: u32 = 0x626262;
const DISABLED_FILL: u32 = 0x757575;

impl SettingsDialog {
    /// A `<select>`: `choices` are labels and whether each is chosen.
    fn select(&self, key: &'static str, label: SharedString, choices: Vec<(SharedString, bool)>, pal: Pal, pick: impl Fn(usize, &mut Window, &mut App) + 'static) -> AnyElement {
        let bounds = self.bounds.clone();
        let pick = std::rc::Rc::new(pick);
        // `.setting-control select`: 175px, 7px 10px, `--window` on
        // `--control-border`, Chromium's menu-list arrow at the right.
        let select = Button::new(SharedString::from(format!("settings-select-{key}")))
            .ghost()
            .w(px(175.))
            .h(px(33.))
            // Chromium insets the text 5px more than the padding and
            // draws its arrow 4px from the edge.
            .pl(px(15.))
            .pr(px(4.))
            .bg(pal.window)
            .border_1()
            .border_color(pal.control_border)
            .rounded(px(5.))
            .text_color(pal.text)
            .text_size(px(13.))
            .child(div().flex().w_full().min_w_0().items_center().justify_between().child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label)).child(icons::icon("chevron-down", icons::NAV, pal.text)))
            .dropdown_menu(move |mut menu, _, _| {
                for (ix, (label, checked)) in choices.iter().cloned().enumerate() {
                    let pick = pick.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(move |_, window, cx| pick(ix, window, cx)));
                }
                menu
            })
            .into_any_element();
        div()
            .relative()
            .child(select)
            .child(canvas(move |b, _, _| { bounds.borrow_mut().insert(key, b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .into_any_element()
    }

    fn render_control(&mut self, control: &Control, pal: Pal, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match control.clone() {
            Control::Toggle { key, value } => {
                let bounds = self.bounds.clone();
                let focus = self.range_focus.entry(key).or_insert_with(|| cx.focus_handle()).clone();
                // `.settings-toggle`: 36×21, a 15px knob that slides 13px.
                div()
                    .id(SharedString::from(format!("settings-toggle-{key}")))
                    .track_focus(&focus)
                    .w(px(36.))
                    .h(px(21.))
                    .p(px(2.))
                    .border_1()
                    .rounded(px(12.))
                    .border_color(if value { pal.accent } else { pal.control_border })
                    .bg(if value { pal.accent } else { pal.hover })
                    .cursor_pointer()
                    .child(div().size(px(15.)).rounded_full().bg(if value { pal.accent_ink } else { pal.text }).when(value, |knob| knob.ml(px(13.))))
                    .child(canvas(move |b, _, _| { bounds.borrow_mut().insert(key, b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                    .on_click(cx.listener(move |this, _, _, cx| this.save(key, SettingValue::Bool(!value), cx)))
                    .into_any_element()
            }
            Control::Select { key, options, current } => {
                let label = options.iter().find(|(id, _)| *id == current).map(|(_, label)| *label).unwrap_or(current);
                let entity = cx.entity();
                let choices = options.iter().map(|(id, label)| (SharedString::from(*label), *id == current)).collect();
                self.select(key, label.into(), choices, pal, move |ix, _, cx| {
                    entity.update(cx, |this, cx| this.save(key, SettingValue::Id(options[ix].0), cx));
                })
            }
            Control::ChatModel => {
                let choices = crate::chat::model_picker::new_chat_choices(cx);
                let current = crate::chat::model_picker::new_chat_setting().and_then(|(provider, model)| Some((provider, model?)));
                let label = choices.iter().find(|(choice, _)| *choice == current).map(|(_, label)| label.clone()).unwrap_or_else(|| "Automatic".into());
                let entity = cx.entity();
                let items = choices.iter().map(|(choice, label)| (SharedString::from(label.clone()), *choice == current)).collect();
                self.select("chatNewChatModel", label.into(), items, pal, move |ix, _, cx| {
                    crate::chat::model_picker::set_new_chat_setting(choices[ix].0.clone());
                    entity.update(cx, |this, cx| {
                        this.error = None;
                        this.saved = true;
                        cx.notify();
                    });
                })
            }
            Control::Range { key, value, min, max, step, unit, disabled } => {
                let draft = self.drafts.get(key).copied().unwrap_or(value);
                let t = ((draft - min) / (max - min)).clamp(0., 1.);
                let focus = self.range_focus.entry(key).or_insert_with(|| cx.focus_handle()).clone();
                let registry = self.bounds.clone();
                let (fill, track, border) = if disabled {
                    (rgb(DISABLED_FILL).into(), rgb(DISABLED_TRACK).into(), rgb(DISABLED_BORDER).into())
                } else {
                    (pal.accent, Hsla::from(rgb(TRACK)), Hsla::from(rgb(TRACK_BORDER)))
                };
                let focused = focus.is_focused(window);
                let dragging = self.drag.as_ref().is_some_and(|drag| drag.key == key);
                let entity = cx.entity();
                let drag_control = control.clone();
                // `.settings-range`: 200px, a 132px track, the value in a 50px output.
                let slider = div()
                    .id(SharedString::from(format!("settings-range-{key}")))
                    .track_focus(&focus)
                    .relative()
                    .w(px(132.))
                    .h(px(18.))
                    .when(!disabled, |s| s.cursor_pointer())
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                registry.borrow_mut().insert(key, bounds);
                            },
                            move |bounds, _, window, _| {
                                // While dragged, the pointer is followed anywhere in the
                                // window until the button is up, as a native range does.
                                if dragging {
                                    let (moved, released) = (entity.clone(), entity.clone());
                                    let control = drag_control.clone();
                                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                        if phase == DispatchPhase::Capture {
                                            moved.update(cx, |this, cx| {
                                                this.drag_to(event.position.x, &control);
                                                cx.notify();
                                            });
                                        }
                                    });
                                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                        if phase == DispatchPhase::Capture {
                                            released.update(cx, |this, cx| {
                                                if let Some(drag) = this.drag.take() {
                                                    this.commit_range(drag.key, cx);
                                                }
                                            });
                                        }
                                    });
                                }
                                let thumb = px(16.);
                                let track_h = px(8.);
                                let top = bounds.top() + (bounds.size.height - track_h) / 2.;
                                let track_bounds = Bounds::new(point(bounds.left(), top), size(bounds.size.width, track_h));
                                window.paint_quad(quad(track_bounds, track_h / 2., track, px(1.), border, Default::default()));
                                let x = bounds.left() + thumb / 2. + (bounds.size.width - thumb) * t;
                                let filled = Bounds::new(point(bounds.left(), top), size(x - bounds.left(), track_h));
                                window.paint_quad(quad(filled, track_h / 2., fill, px(0.), transparent_black(), Default::default()));
                                let thumb_bounds = Bounds::new(point(x - thumb / 2., bounds.top() + (bounds.size.height - thumb) / 2.), size(thumb, thumb));
                                window.paint_quad(quad(thumb_bounds, thumb / 2., fill, px(0.), transparent_black(), Default::default()));
                                if focused {
                                    // `:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px }`.
                                    let ring = Bounds::new(thumb_bounds.origin - point(px(4.), px(4.)), thumb_bounds.size + size(px(8.), px(8.)));
                                    window.paint_quad(quad(ring, px(12.), transparent_black(), px(2.), fill, Default::default()));
                                }
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .when(!disabled, |s| {
                        let control = control.clone();
                        s.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                let Some(track) = this.bounds.borrow().get(key).copied() else { return };
                                this.drag = Some(Drag { key, track });
                                this.drag_to(event.position.x, &control);
                                window.focus(&this.range_focus[key], cx);
                                cx.notify();
                            }),
                        )
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                            let delta = match event.keystroke.key.as_str() {
                                "right" | "up" => step,
                                "left" | "down" => -step,
                                _ => return,
                            };
                            cx.stop_propagation();
                            let current = this.drafts.get(key).copied().unwrap_or(value);
                            let next = (((current + delta) / step).round() * step).clamp(min, max);
                            this.drafts.insert(key, next);
                            // `onKeyUp={commit}`: each step saves.
                            this.commit_range(key, cx);
                        }))
                    });
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w(px(200.))
                    .child(slider)
                    .child(div().min_w(px(50.)).text_right().text_size(px(12.)).child(range_text(draft, unit)))
                    .into_any_element()
            }
            Control::Value(text) => div().text_size(px(12.)).child(text).into_any_element(),
            Control::Vault(name) => div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(12.))
                .whitespace_nowrap()
                .child(name.clone())
                .child(
                    div()
                        .id("change-vault")
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(pal.control_border)
                        .cursor_pointer()
                        .hover(move |style| style.bg(pal.hover).text_color(pal.hover_text))
                        .child("Change…")
                        .on_click(|_, window, cx| {
                            close_in(window, cx);
                            window.dispatch_action(Box::new(crate::appearance::OpenVault), cx);
                        }),
                )
                .into_any_element(),
            Control::Fixed(text) => div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .whitespace_nowrap()
                .child(icon("check", pal.green))
                .child(text)
                .into_any_element(),
            Control::Creation => crate::launcher::creation_settings::form(&mut self.creation, window, cx).into_any_element(),
            Control::CodeFolder => crate::code::settings::folder_control(window, cx),
            Control::LanguageServers => crate::code::settings::servers_control(cx),
            Control::Organize(id, _) => crate::organize::settings::control(id, window, cx),
            Control::Browsing(id) => crate::browsing::settings::control(id, close_in, window, cx),
            Control::Keys(keys) => {
                let text = keys.replace("Mod", "⌘").replace('+', " + ");
                // `.settings-shortcut kbd`.
                div()
                    .whitespace_nowrap()
                    .text_size(px(12.))
                    .line_height(px(12. * 1.6))
                    .text_color(pal.muted)
                    .border_1()
                    .border_color(pal.control_border)
                    .rounded(px(4.))
                    .px(px(7.))
                    .py(px(2.))
                    .bg(pal.window)
                    .child(text)
                    .into_any_element()
            }
        }
    }

    fn render_preview(&self, pal: Pal, cx: &App) -> AnyElement {
        let settings = crate::appearance::settings(cx);
        let family = crate::editor::theme::body_family(settings.font_family);
        let (size, line) = (settings.font_size, settings.font_size * settings.line_height);
        // `.settings-preview p` sets the note font on every paragraph,
        // `.settings-help`'s included (it only keeps the muted colour).
        let paragraph = |text: &'static str| div().font_family(family.clone()).text_size(px(size)).line_height(px(line)).child(text);
        div()
            .mt(px(28.))
            .text_color(pal.note_text)
            .child(div().font_family(UI_FONT).text_size(px(14.)).line_height(px(14. * 1.4)).font_weight(FontWeight::MEDIUM).mb(px(16.)).child("Note preview"))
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
            .child(paragraph("Collect an idea, follow a connection, and leave space for the next one. Your notes should feel comfortable to read."))
            .child(paragraph("Live-preview headings stay compact while you write. Reading view keeps the full heading hierarchy.").text_color(pal.muted).pt(px(14.)))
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
        let pal = Pal::new(cx);
        let viewport = window.viewport_size();
        // `width: min(980px, calc(100vw - 48px)); height: min(710px, calc(100vh - 64px))`.
        let width = px(980.).min(viewport.width - px(48.)).max(px(0.));
        let height = px(710.).min(viewport.height - px(64.)).max(px(0.));
        let (rows, terms) = self.visible_rows(cx);
        let searching = !terms.is_empty();
        let query = self.query.read(cx).value().to_string();
        // `ribbonMatches`: the ribbon's icons count as matches.
        let ribbon_matches = if searching || self.category == Category::Ribbon {
            crate::workspace::ribbon::builder::RibbonBuilder::match_count(if searching { &query } else { "" }, cx)
        } else {
            0
        };
        let match_count = rows.len() + ribbon_matches;

        let nav = div().id("settings-nav").flex_1().overflow_y_scroll().flex().flex_col().gap(px(4.)).min_h_0().children(Category::ALL.into_iter().map(|category| {
            let current = !searching && category == self.category;
            div()
                .id(SharedString::from(format!("settings-category-{}", category.label())))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(13.))
                .line_height(px(19.5))
                .text_color(if current { pal.text } else { pal.muted })
                .when(current, |b| b.bg(pal.accent_soft))
                .when(!current, |b| b.hover(move |s| s.bg(pal.hover).text_color(pal.hover_text)))
                .child(icon(category.icon(), if current { pal.text } else { pal.muted }))
                .child(category.label())
                .on_click(cx.listener(move |this, _, window, cx| this.set_category(category, window, cx)))
        }));
        let vault = crate::appearance::vault(cx).and_then(|v| v.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let search_focused = self.query.read(cx).focus_handle(cx).is_focused(window);
        let sidebar = div()
            .flex()
            .flex_col()
            .w(px(220.))
            .h_full()
            .flex_shrink_0()
            .pt(px(28.))
            .px(px(14.))
            .pb(px(18.))
            .bg(pal.window)
            .border_r_1()
            .border_color(pal.border)
            .child(div().mx(px(12.)).mb(px(22.)).text_size(px(19.)).line_height(px(28.5)).font_weight(FontWeight::SEMIBOLD).child("Settings"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .mb(px(20.))
                    .px(px(9.))
                    .min_h(px(36.))
                    .border_1()
                    .border_color(if search_focused { pal.accent } else { pal.border })
                    .rounded(px(6.))
                    .text_color(pal.muted)
                    .child(icon("search", pal.muted))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.query).appearance(false).px_0().py_0().text_size(px(12.)).text_color(pal.text)))
                    .when(!query.is_empty(), |field| {
                        field.child(
                            div()
                                .id("settings-search-clear")
                                .w(px(20.))
                                .h(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(pal.hover))
                                .child(icon("x", pal.muted))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.query.update(cx, |state, cx| state.set_value("", window, cx));
                                    cx.notify();
                                })),
                        )
                    }),
            )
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
                    .text_color(pal.muted)
                    .child(icon("folder", pal.muted))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .child(div().truncate().child(vault))
                            .child(div().mt(px(3.)).text_size(px(11.)).line_height(px(16.5)).child("Vault preferences")),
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
                    .child(div().mb(px(8.)).text_size(px(23.)).line_height(px(23. * 1.25)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_size(px(13.)).line_height(px(19.5)).text_color(pal.muted).child(subtitle)),
            )
            .child(
                // `IconButton` (`.icon-button`: 30px, 5px padding, `--muted`).
                div()
                    .id("settings-close")
                    .flex_shrink_0()
                    .mt(px(-8.))
                    .mr(px(-12.))
                    .size(px(icons::boxes::ICON_BUTTON))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover))
                    .child(icon("x", pal.muted))
                    .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Close settings").key_binding(None).build(window, cx))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );

        let mut content_children: Vec<AnyElement> = Vec::new();
        if let Some((builder, _)) = &self.ribbon {
            let query = if searching { query.clone() } else { String::new() };
            builder.update(cx, |builder, cx| builder.set_query(&query, cx));
        }
        if ribbon_matches > 0 {
            let element = self.ribbon_element(if searching { &query } else { "" }, cx);
            content_children.push(div().pb(px(20.)).child(element).into_any_element());
        }
        for row in &rows {
            let control = self.render_control(&row.control, pal, window, cx);
            let shortcut = matches!(row.control, Control::Keys(_));
            let copy = div()
                .min_w_0()
                .flex_1()
                .when(searching, |c| {
                    c.child(div().mb(px(5.)).text_size(px(11.)).line_height(px(16.5)).text_color(pal.note_link).child(row.category.label()))
                })
                .child(div().text_size(px(14.)).line_height(px(14. * 1.4)).font_weight(FontWeight::MEDIUM).child(row.title))
                .when(!shortcut, |c| c.child(div().mt(px(5.)).text_size(px(12.)).line_height(px(12. * 1.6)).text_color(pal.muted).child(row.description.clone())));
            // Notes & templates' row is a block: its form below the copy.
            let block = matches!(row.control, Control::Creation | Control::Organize(_, true));
            content_children.push(
                div()
                    .flex()
                    .when(block, |row| row.flex_col().items_start().gap(px(16.)))
                    .when(!block, |row| row.items_center().justify_between().gap(px(24.)))
                    .py(px(20.))
                    .border_b_1()
                    .border_color(pal.border)
                    .child(copy)
                    .child(if block { div().w_full().child(control) } else { div().flex_none().max_w(relative(0.48)).text_color(pal.muted).child(control) })
                    .into_any_element(),
            );
        }
        if !searching && current == Category::Appearance {
            content_children.push(self.render_preview(pal, cx));
        }
        if !searching && current == Category::Hotkeys {
            content_children.push(
                // `.settings-help` under `dialog p { margin: 0 0 23px }`.
                div()
                    .pt(px(14.))
                    .mb(px(23.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(pal.muted)
                    .child("Shortcuts are shown for reference. These bindings aren’t customizable yet.")
                    .into_any_element(),
            );
        }
        if match_count == 0 {
            content_children.push(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .py(px(60.))
                    .text_color(pal.muted)
                    .child(icon("search", pal.muted))
                    .child(div().my(px(16.)).text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::BOLD).text_color(pal.text).child("No settings found"))
                    // `.settings-empty p` under `dialog p { line-height: 1.7; margin: 0 0 23px }`.
                    .child(div().mb(px(23.)).text_size(px(13.)).line_height(px(13. * 1.7)).child("Try “font”, “inbox”, or “keyboard”."))
                    .child(
                        div()
                            .id("settings-clear-search")
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_color(pal.text)
                            .hover(move |s| s.bg(pal.hover).text_color(pal.hover_text))
                            .child("Clear search")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.query.update(cx, |state, cx| state.set_value("", window, cx));
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        let content = div()
            .id("settings-content")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            // `padding: 0 30px 28px; scrollbar-gutter: stable`: the thin
            // scrollbar's 11px are kept at the right.
            .pl(px(30.))
            .pr(px(30.) + GUTTER)
            .pb(px(28.))
            .children(content_children);
        let scroll = self.scroll.clone();
        let thumb_color = pal.scrollbar;
        // Chromium's thin scrollbar: a 6px `--scrollbar` thumb centred in the gutter.
        let scrollbar = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let max = scroll.max_offset().y;
                if max <= px(0.) {
                    return;
                }
                let inset = px(3.);
                let track = bounds.size.height - inset * 2.;
                let length = (track * (f32::from(bounds.size.height) / f32::from(bounds.size.height + max))).max(px(24.));
                let offset = (-scroll.offset().y).clamp(px(0.), max);
                let top = bounds.top() + inset + (track - length) * (f32::from(offset) / f32::from(max));
                let thumb = Bounds::new(point(bounds.right() - GUTTER / 2. - px(3.), top), size(px(6.), length));
                window.paint_quad(quad(thumb, px(3.), thumb_color, px(0.), transparent_black(), Default::default()));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        // `dialog p { font-size: 13px }` (the global dialog rule) with
        // `.settings-footer p`'s line height; the version keeps 11px.
        let status: AnyElement = match &self.error {
            Some(error) => div().text_color(pal.danger).child(format!("Couldn’t save. {error} Try the control again.")).into_any_element(),
            None if self.saved => div().flex().items_center().gap(px(6.)).child(icon("check", pal.muted)).child("Changes saved").into_any_element(),
            None if self.category == Category::Notes => div().child("Use Save note settings to apply changes").into_any_element(),
            None => div().child("Changes save automatically").into_any_element(),
        };
        let status = div().text_size(px(13.)).line_height(px(19.5)).child(status);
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
            .text_color(pal.muted)
            .text_size(px(11.))
            .line_height(px(16.5))
            .child(status)
            .child(div().whitespace_nowrap().child(format!("Notolibra · {}", env!("CARGO_PKG_VERSION"))));

        let main = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(header)
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(content).child(scrollbar))
            .child(footer);

        let panel = div()
            .id("settings-dialog")
            .flex()
            .w(width)
            .h(height)
            .overflow_hidden()
            .border_1()
            .border_color(pal.border)
            .rounded(px(12.))
            .bg(pal.sidebar)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(px(19.5))
            // `box-shadow: 0 24px 80px #0008`, in every theme.
            .shadow(vec![BoxShadow::new(px(0.), px(24.), rgba(0x00000088).into()).blur_radius(px(80.))])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(sidebar)
            .child(main);

        div()
            .id("settings-backdrop")
            .key_context("SettingsDialog")
            .track_focus(&self.focus_handle)
            .occlude()
            .size_full()
            // `.settings-dialog::backdrop { background: #0009 }`, in every theme.
            .bg(rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| this.close(window, cx)))
            .capture_action(cx.listener(|this, _: &InputEscape, window, cx| {
                // An open suggestion list (Notes & templates) takes Escape first.
                if this.creation.as_ref().is_some_and(|form| form.read(cx).picker_open()) {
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
        let rows = rows(&settings, Some(std::path::Path::new("/tmp/Notes")));
        let width = rows.iter().find(|r| r.id == "width").unwrap();
        assert!(matches!(width.control, Control::Range { disabled: true, .. }));
        assert_eq!(rows.iter().filter(|r| r.category == Category::Math).count(), 12);
        assert_eq!(rows.iter().find(|r| r.id == "vault").unwrap().control, Control::Vault("Notes".into()));
        for category in Category::ALL {
            // Hotkeys' and Ribbon's content isn't rows.
            assert!(matches!(category, Category::Hotkeys | Category::Ribbon) || rows.iter().any(|r| r.category == category), "{category:?}");
        }
    }
}
