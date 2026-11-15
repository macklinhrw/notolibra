// Not `super::*` alone: gpui's `test` attribute would replace the standard one.
use super::command;
use super::table::{Focus, Table, Token, classify, keys_label, token_of_key, tokens_of};
use crate::keymap::{Mode, Registry, plan, user};
use editor_core::vim::Key;
use gpui_kit::KeyContext;

fn table() -> Table {
    table_with("[]")
}

fn table_with(keymap_json: &str) -> Table {
    let registry = Registry::defaults();
    let user = user::parse(keymap_json, &registry);
    assert!(user.errors.is_empty(), "{:?}", user.errors);
    Table::new(&plan(&registry, Mode::Vim, &user), &registry)
}

/// A context stack, outermost first: `["PaneWorkspace", "Explorer"]`.
fn stack(contexts: &[&str]) -> Vec<KeyContext> {
    contexts.iter().map(|c| KeyContext::parse(c).unwrap()).collect()
}

fn t(keys: &str) -> Vec<Token> {
    tokens_of(keys)
}

/// The id `keys` run with focus on `contexts` (classified as the app does).
fn runs(table: &Table, contexts: &[&str], keys: &str) -> Option<&'static str> {
    let contexts = stack(contexts);
    let lookup = table.lookup(&t(keys), &contexts, classify(&contexts));
    lookup.exact.and_then(|e| e.id)
}

const FILES: &[&str] = &["Root", "PaneWorkspace", "Explorer"];
const NOTE_NORMAL: &[&str] = &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=normal"];
const CODE_NORMAL: &[&str] = &["Root", "PaneWorkspace", "CodePane", "CodeEditor vim_mode=normal"];
const DRAWING: &[&str] = &["Root", "PaneWorkspace", "DrawingCanvas"];

/// Focus that takes typed text: insert mode in each editor, fields, the
/// terminal, pages, a canvas's text, and the palette (outside the panes).
const TEXT_STACKS: &[&[&str]] = &[
    &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=insert"],
    &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=replace"],
    &["Root", "PaneWorkspace", "ChatPane", "NotolibraEditor vim_mode=insert"],
    &["Root", "PaneWorkspace", "CodePane", "CodeEditor vim_mode=insert"],
    &["Root", "PaneWorkspace", "LearnPane", "NotolibraEditor vim_mode=insert"],
    &["Root", "PaneWorkspace", "Explorer", "Input"],
    &["Root", "PaneWorkspace", "TerminalPane"],
    // A page whose field has focus, or in passthrough (`browser_pane::vim`).
    &["Root", "PaneWorkspace", "BrowserPane VimText"],
    &["Root", "PaneWorkspace", "LearnPane", "ChatPane", "NotolibraEditor vim_mode=insert"],
    &["Root", "PaneWorkspace", "DrawingCanvas VimText"],
    &["Root", "PaneWorkspace", "Artboard VimText"],
    &["Root", "SearchPalette", "Input"],
    // An editor without an engine is a text editor (Vim mode off).
    &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor"],
];

#[test]
fn no_vim_key_fires_in_an_insert_context() {
    let table = table();
    assert!(table.entries().len() > 150, "{}", table.entries().len());
    for contexts in TEXT_STACKS {
        let contexts = stack(contexts);
        assert_eq!(classify(&contexts), Focus::Text, "{contexts:?}");
        for entry in table.entries() {
            for n in 1..=entry.tokens.len() {
                let lookup = table.lookup(&entry.tokens[..n], &contexts, classify(&contexts));
                assert!(lookup.is_empty(), "{} fires in {contexts:?}", keys_label(&entry.tokens.join(" ")));
            }
        }
    }
    // Space types a space in insert mode: it is nobody's key there.
    let insert = stack(TEXT_STACKS[0]);
    assert!(table.lookup(&t("space"), &insert, classify(&insert)).is_empty());
    // Outside the pane workspace (a dialog) nothing fires either.
    let dialog = stack(&["Root", "SettingsDialog"]);
    assert!(table.lookup(&t("x"), &dialog, classify(&dialog)).is_empty());
}

#[test]
fn every_vim_key_is_plain_and_none_is_a_command_key() {
    // ⌘ keys belong in `.keys(..)`: the ⌘ layer is the same in both modes.
    for entry in table().entries() {
        assert!(!entry.tokens.iter().any(|t| t.starts_with("cmd-")), "{:?} has a ⌘ key in the Vim layer", entry.id);
    }
}

#[test]
fn focus_is_decided_by_the_deepest_context() {
    assert_eq!(classify(&stack(FILES)), Focus::Normal);
    assert_eq!(classify(&stack(NOTE_NORMAL)), Focus::Normal);
    assert_eq!(classify(&stack(&["Root", "PaneWorkspace", "NotePane"])), Focus::Normal);
    assert_eq!(classify(&stack(&["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=read"])), Focus::Normal);
    assert_eq!(classify(&stack(DRAWING)), Focus::OwnKeys);
    assert_eq!(classify(&stack(&["Root", "PaneWorkspace", "FeedsPane"])), Focus::OwnKeys);
    // An answer box in Learn is a text editor, not Learn's letters.
    assert_eq!(classify(&stack(&["Root", "PaneWorkspace", "LearnPane", "NotolibraEditor vim_mode=normal"])), Focus::Normal);
}

#[test]
fn panes_and_tabs_in_normal_mode() {
    let table = table();
    for contexts in [FILES, NOTE_NORMAL, CODE_NORMAL] {
        assert_eq!(runs(&table, contexts, "ctrl-w l"), Some("pane::FocusRight"), "{contexts:?}");
        assert_eq!(runs(&table, contexts, "ctrl-l"), Some("pane::FocusRight"));
        assert_eq!(runs(&table, contexts, "ctrl-h"), Some("pane::FocusLeft"));
        assert_eq!(runs(&table, contexts, "ctrl-w v"), Some("pane::SplitRight"));
        assert_eq!(runs(&table, contexts, "space w v"), Some("pane::SplitRight"));
        assert_eq!(runs(&table, contexts, "\\ w v"), Some("pane::SplitRight"));
        assert_eq!(runs(&table, contexts, "ctrl-w s"), Some("pane::SplitDown"));
        assert_eq!(runs(&table, contexts, "ctrl-w q"), Some("pane::CloseTab"));
        assert_eq!(runs(&table, contexts, "ctrl-w o"), Some("pane::ToggleMaximize"));
        assert_eq!(runs(&table, contexts, "ctrl-w w"), Some("pane::FocusNext"));
        assert_eq!(runs(&table, contexts, "ctrl-w shift-w"), Some("pane::FocusPrevious"));
        assert_eq!(runs(&table, contexts, "ctrl-w x"), Some("pane::SwapNext"));
        assert_eq!(runs(&table, contexts, "ctrl-w >"), Some("pane::Wider"));
        assert_eq!(runs(&table, contexts, "ctrl-w -"), Some("pane::Shorter"));
        assert_eq!(runs(&table, contexts, "space w r"), Some("vim::ResizeMode"));
        assert_eq!(runs(&table, contexts, "g t"), Some("pane::NextTab"));
        assert_eq!(runs(&table, contexts, "g shift-t"), Some("pane::PreviousTab"));
        assert_eq!(runs(&table, contexts, "] b"), Some("pane::NextTab"));
        assert_eq!(runs(&table, contexts, "2 g t"), Some("pane::ShowTab2"));
        assert_eq!(runs(&table, contexts, "space t 2"), Some("workspace::Show2"));
    }
    // `x` closes the tab in Files; in a note's normal mode the engine
    // keeps `x` (it never passes it), and Files keeps its own `j`.
    assert_eq!(runs(&table, FILES, "x"), Some("pane::CloseTab"));
    assert_eq!(runs(&table, FILES, "j"), Some("files::SelectNext"));
    assert_eq!(runs(&table, FILES, ":"), Some("vim::CommandLine"));
    assert_eq!(runs(&table, FILES, "?"), Some("app::KeysHere"));
    // The deeper context wins: Code's `space f s` saves the file.
    assert_eq!(runs(&table, CODE_NORMAL, "space f s"), Some("code::Save"));
    assert_eq!(runs(&table, NOTE_NORMAL, "space f s"), Some("notes::Save"));
    assert_eq!(runs(&table, &["Root", "PaneWorkspace", "NotePane"], "i"), Some("vim::EnterText"));
}

#[test]
fn canvases_keep_their_letters_and_space() {
    let table = table();
    let drawing = stack(DRAWING);
    let focus = classify(&drawing);
    // `x` is a tool there; Space (tapped: the canvas hands it over, since
    // holding it pans), `\`, ⌃W, ⌃hjkl and `:` work.
    assert!(super::table::taps_for_leader(&drawing));
    assert!(!table.lookup(&t("space"), &drawing, focus).next.is_empty());
    assert_eq!(runs(&table, DRAWING, "space w v"), Some("pane::SplitRight"));
    // Feeds and Learn: Space is the leader, as everywhere (November 3, 2026).
    for view in ["FeedsPane", "LearnPane", "Library"] {
        let contexts = stack(&["Root", "PaneWorkspace", view]);
        assert!(!super::table::taps_for_leader(&contexts));
        assert_eq!(runs(&table, &["Root", "PaneWorkspace", view], "space w v"), Some("pane::SplitRight"), "{view}");
    }
    assert!(table.lookup(&t("x"), &drawing, focus).is_empty());
    assert!(table.lookup(&t("g"), &drawing, focus).is_empty());
    assert!(!table.lookup(&t("\\"), &drawing, focus).next.is_empty());
    assert_eq!(runs(&table, DRAWING, "\\ w v"), Some("pane::SplitRight"));
    assert_eq!(runs(&table, DRAWING, "ctrl-w l"), Some("pane::FocusRight"));
    assert_eq!(runs(&table, DRAWING, "ctrl-l"), Some("pane::FocusRight"));
    assert_eq!(runs(&table, DRAWING, ":"), Some("vim::CommandLine"));
}

#[test]
fn which_key_groups_are_generated_and_named() {
    let table = table();
    let files = stack(FILES);
    let leader = table.lookup(&t("space"), &files, Focus::Normal);
    let next: Vec<&str> = leader.next.iter().map(|n| n.token.as_str()).collect();
    // Placed by reach: the home row first (docs/keymaps.md → Leader).
    for key in ["a", "d", "f", "g", "h", "j", "k", "l", "n", "q", "s", "t", "u", "w", "space", ",", "/", ";"] {
        assert!(next.contains(&key), "the leader lacks {key}: {next:?}");
    }
    for key in ["b", "o", "tab", "c"] {
        assert!(!next.contains(&key), "the leader still has {key}: {next:?}");
    }
    let d = leader.next.iter().find(|n| n.token == "d").unwrap();
    assert_eq!(d.group, Some("tabs"));
    let w = leader.next.iter().find(|n| n.token == "w").unwrap();
    assert_eq!(w.group, Some("panes"));
    assert!(w.members >= 10, "{}", w.members);
    // Every next key has a title: a command's, or its group's.
    for n in &leader.next {
        assert!(n.entry.and_then(|e| e.title).is_some() || n.group.is_some(), "{} has no title", n.token);
    }
    // Every named group has members somewhere.
    let stacks = [stack(FILES), stack(NOTE_NORMAL), stack(CODE_NORMAL), stack(&["Root", "PaneWorkspace", "ChatPane"])];
    for (prefix, name) in table.groups() {
        let found = stacks.iter().any(|s| !table.lookup(prefix, s, Focus::Normal).next.is_empty());
        assert!(found, "the group {name} ({}) has no keys", prefix.join(" "));
    }
    // The pane's own menu: a note's `Space m`.
    let m = table.lookup(&t("space e"), &stack(NOTE_NORMAL), Focus::Normal);
    assert!(m.next.iter().any(|n| n.entry.and_then(|e| e.id) == Some("editor::Bold")));
}

#[test]
fn no_vim_key_is_both_a_command_and_the_start_of_another_in_one_context() {
    let table = table();
    for a in table.entries().iter().filter(|e| !e.from_user) {
        for b in table.entries().iter().filter(|e| !e.from_user && e.context == a.context) {
            let prefix = b.tokens.len() > a.tokens.len() && b.tokens[..a.tokens.len()] == a.tokens[..];
            assert!(!prefix, "{:?}: {} ({:?}) begins {} ({:?})", a.context, a.tokens.join(" "), a.id, b.tokens.join(" "), b.id);
        }
    }
}

#[test]
fn keymap_json_vim_sections_join_the_layer() {
    let table = table_with(r#"[{ "mode": "vim", "context": "Explorer", "bindings": { "x": null, "g x": "pane::SplitRight" } }]"#);
    // The deeper `null` unbinds `x` in Files only.
    assert_eq!(runs(&table, FILES, "x"), None);
    assert_eq!(runs(&table, &["Root", "PaneWorkspace", "OutlineTree"], "x"), Some("pane::CloseTab"));
    assert_eq!(runs(&table, FILES, "g x"), Some("pane::SplitRight"));
    // And never in insert mode.
    let insert = stack(&["Root", "PaneWorkspace", "Explorer", "Input"]);
    assert!(table.lookup(&t("g x"), &insert, classify(&insert)).is_empty());
}

#[test]
fn tokens_and_labels() {
    assert_eq!(tokens_of("ctrl-w shift-h"), vec!["ctrl-w", "H"]);
    assert_eq!(tokens_of("space w shift-left"), vec!["space", "w", "shift-left"]);
    assert_eq!(tokens_of("g shift-t"), vec!["g", "T"]);
    assert_eq!(tokens_of("space |"), vec!["space", "|"]);
    assert_eq!(token_of_key(&Key::char('T')).as_deref(), Some("T"));
    assert_eq!(token_of_key(&Key::ctrl('w')).as_deref(), Some("ctrl-w"));
    assert_eq!(token_of_key(&Key::char(' ')).as_deref(), Some("space"));
    assert_eq!(token_of_key(&Key::esc()).as_deref(), Some("escape"));
    assert_eq!(keys_label("space w v"), "Space w v");
    assert_eq!(keys_label("ctrl-w h"), "⌃W h");
    assert_eq!(keys_label("g shift-t"), "g T");
    assert_eq!(keys_label("space t 1"), "Space t 1");
}

#[test]
fn the_command_line_runs_app_commands() {
    let r = Registry::defaults();
    assert_eq!(command::resolve("split", &r).unwrap(), vec!["pane::SplitDown"]);
    assert_eq!(command::resolve(":vs", &r).unwrap(), vec!["pane::SplitRight"]);
    assert_eq!(command::resolve("q", &r).unwrap(), vec!["pane::CloseTab"]);
    assert_eq!(command::resolve("tabnew", &r).unwrap(), vec!["pane::NewTab"]);
    assert_eq!(command::resolve("pane::SplitRight", &r).unwrap(), vec!["pane::SplitRight"]);
    assert_eq!(command::resolve("Split right", &r).unwrap(), vec!["pane::SplitRight"]);
    let error = command::resolve("frobnicate", &r).unwrap_err();
    assert!(error.contains("frobnicate") && error.contains(":split") && error.contains("docs/keymaps.md"), "{error}");
    // Every Vim name runs a real id.
    for line in
        ["sp", "vs", "q", "qa", "only", "tabnew", "tabn", "tabp", "tabfirst", "tablast", "w", "e", "help", "Explore", "terminal", "tabmove"]
    {
        for id in command::resolve(line, &r).unwrap() {
            assert!(r.get(id).is_some(), ":{line} runs {id}, which isn't in the registry");
        }
    }
    // An editor's `:` keeps the engine's commands.
    assert!(command::for_editor("split", &r).is_some());
    assert!(command::for_editor("tabnew", &r).is_some());
    for engine in ["w", "q", "wq", "s/a/b/", "%s/a/b/g", "set number", "42", "noh", "frobnicate"] {
        assert!(command::for_editor(engine, &r).is_none(), ":{engine}");
    }
}

const PAGE: &[&str] = &["Root", "PaneWorkspace", "BrowserPane"];

#[test]
fn a_page_in_normal_mode_has_vimiums_keys() {
    let table = table();
    assert_eq!(classify(&stack(PAGE)), Focus::Normal);
    for (keys, id) in [
        ("j", "browser::ScrollDown"),
        ("k", "browser::ScrollUp"),
        ("h", "browser::ScrollLeft"),
        ("l", "browser::ScrollRight"),
        ("d", "browser::HalfPageDown"),
        ("u", "browser::HalfPageUp"),
        ("g g", "browser::ScrollToTop"),
        ("shift-g", "browser::ScrollToBottom"),
        ("f", "browser::LinkHints"),
        ("shift-f", "browser::LinkHintsNewTab"),
        ("y y", "browser::CopyUrl"),
        ("g i", "browser::FocusFirstInput"),
        ("i", "browser::Passthrough"),
        ("/", "browser::Find"),
        ("o", "browser::FocusAddressBar"),
        ("t", "pane::NewTab"),
        ("x", "pane::CloseTab"),
        ("shift-x", "pane::ReopenClosedTab"),
        ("r", "browser::Reload"),
        ("shift-h", "browser::Back"),
        ("shift-l", "browser::Forward"),
        ("g t", "pane::NextTab"),
        ("ctrl-w =", "pane::Equalize"),
        ("space w v", "pane::SplitRight"),
        ("space e d", "browser::Bookmark"),
    ] {
        assert_eq!(runs(&table, PAGE, keys), Some(id), "{keys}");
    }
    // A focused field or passthrough: the page's, every key.
    let text = stack(&["Root", "PaneWorkspace", "BrowserPane VimText"]);
    for keys in ["f", "j", "i", "space", "ctrl-w"] {
        assert!(table.lookup(&t(keys), &text, classify(&text)).is_empty(), "{keys}");
    }
}

#[test]
fn readers_lists_and_panes_have_their_keys() {
    let table = table();
    let pdf: &[&str] = &["Root", "PaneWorkspace", "PdfPane"];
    let epub: &[&str] = &["Root", "PaneWorkspace", "EpubPane"];
    for (contexts, keys, id) in [
        (pdf, "shift-j", "pdf::NextPage"),
        (pdf, "shift-k", "pdf::PreviousPage"),
        (pdf, "j", "pdf::LineDown"),
        (pdf, "h", "pdf::ScrollLeft"),
        (pdf, "g g", "pdf::Top"),
        (pdf, "/", "pdf::Find"),
        (pdf, "z i", "pdf::ZoomIn"),
        (pdf, "+", "pdf::ZoomIn"),
        (pdf, "-", "pdf::ZoomOut"),
        (pdf, "=", "pdf::ActualSize"),
        (pdf, "z 0", "pdf::ActualSize"),
        (pdf, "space e c", "pdf::ToggleDark"),
        (pdf, "space e h", "pdf::HighlightSelection"),
        (pdf, "shift-h", "pane::GoBack"),
        (epub, "shift-j", "epub::NextPage"),
        (epub, "k", "epub::PreviousPage"),
        (epub, "] ]", "epub::NextChapter"),
        (epub, "shift-g", "epub::End"),
        (epub, "space e t", "epub::ShowContents"),
        (&["Root", "PaneWorkspace"], "space g v", "workspace::OpenCode"),
        (FILES, "l", "files::OpenOrExpand"),
        (FILES, "/", "files::FocusFilter"),
        (FILES, "d", "files::NewFolder"),
        (FILES, "shift-r", "files::Rename"),
        (FILES, "ctrl-w =", "pane::Equalize"),
        (FILES, "space w =", "pane::Equalize"),
        (&["Root", "PaneWorkspace", "GraphPane", "GraphStage"], "h", "graph::PanLeft"),
        (&["Root", "PaneWorkspace", "GraphPane", "GraphStage"], "z i", "graph::ZoomIn"),
        (&["Root", "PaneWorkspace", "GraphPane", "GraphStage"], "z o", "graph::ZoomOut"),
        (&["Root", "PaneWorkspace", "GraphPane", "GraphStage"], "z 0", "graph::Fit"),
        (&["Root", "PaneWorkspace", "TasksPane"], "o", "tasks::NewTask"),
        (&["Root", "PaneWorkspace", "CalendarGrid"], "t", "calendar::Today"),
        (&["Root", "PaneWorkspace", "Launcher"], "/", "launcher::FocusSearch"),
    ] {
        assert_eq!(runs(&table, contexts, keys), Some(id), "{contexts:?} {keys}");
    }
    // In the terminal (always insert; terminal-normal is the pane's own) nothing fires.
    let terminal = stack(&["Root", "PaneWorkspace", "TerminalPane"]);
    for keys in ["j", "space", "ctrl-w", "ctrl-\\", ":"] {
        assert!(table.lookup(&t(keys), &terminal, classify(&terminal)).is_empty(), "{keys}");
    }
}

#[test]
fn the_chat_timeline_has_the_same_keys_wherever_it_is_embedded() {
    let table = table();
    let chat: &[&str] = &["Root", "PaneWorkspace", "ChatPane"];
    let tutor: &[&str] = &["Root", "PaneWorkspace", "LearnPane", "ChatPane"];
    for contexts in [chat, tutor] {
        assert_eq!(classify(&stack(contexts)), Focus::Normal, "{contexts:?}");
        assert_eq!(runs(&table, contexts, "j"), Some("chat::ScrollDown"));
        assert_eq!(runs(&table, contexts, "k"), Some("chat::ScrollUp"));
        assert_eq!(runs(&table, contexts, "d"), Some("chat::HalfPageDown"));
        assert_eq!(runs(&table, contexts, "u"), Some("chat::HalfPageUp"));
        assert_eq!(runs(&table, contexts, "] m"), Some("chat::NextMessage"));
        assert_eq!(runs(&table, contexts, "[ m"), Some("chat::PreviousMessage"));
        assert_eq!(runs(&table, contexts, "g g"), Some("chat::FirstMessage"));
        assert_eq!(runs(&table, contexts, "shift-g"), Some("chat::LastMessage"));
        assert_eq!(runs(&table, contexts, "y y"), Some("chat::CopyMessage"));
        assert_eq!(runs(&table, contexts, "i"), Some("vim::EnterText"));
        assert_eq!(runs(&table, contexts, "/"), Some("chat::Find"));
        assert_eq!(runs(&table, contexts, "space a n"), Some("chat::NewChat"));
    }
    // The chat list's rows move through the chats; its search takes text.
    for contexts in
        [&["Root", "PaneWorkspace", "ChatPane", "ChatList"][..], &["Root", "PaneWorkspace", "LearnPane", "ChatPane", "ChatList"]]
    {
        assert_eq!(classify(&stack(contexts)), Focus::Normal, "{contexts:?}");
        assert_eq!(runs(&table, contexts, "j"), Some("chat::ListDown"));
        assert_eq!(runs(&table, contexts, "k"), Some("chat::ListUp"));
        assert_eq!(runs(&table, contexts, "g g"), Some("chat::ListFirst"));
        assert_eq!(runs(&table, contexts, "shift-g"), Some("chat::ListLast"));
        assert_eq!(runs(&table, contexts, "/"), Some("chat::ListSearch"));
    }
    let search = stack(&["Root", "PaneWorkspace", "ChatPane", "ChatList", "Input"]);
    assert_eq!(classify(&search), Focus::Text);
    // The composer's normal mode keeps its own: the timeline's keys stay out.
    let composer = &["Root", "PaneWorkspace", "LearnPane", "ChatPane", "NotolibraEditor vim_mode=normal"];
    assert_eq!(runs(&table, composer, "] m"), None);
    assert_eq!(runs(&table, composer, "y y"), None);
    // Learn's own letters elsewhere in Learn.
    assert_eq!(classify(&stack(&["Root", "PaneWorkspace", "LearnPane"])), Focus::OwnKeys);
}

/// The reader's drawer and settings take the list keys from its page, and
/// the Books library is a shelf with a cursor (docs/keymaps.md → Readers,
/// Books).
#[test]
fn books_and_the_readers_panels_are_navigable() {
    let table = table();
    let page: &[&str] = &["Root", "PaneWorkspace", "EpubPane"];
    let drawer: &[&str] = &["Root", "PaneWorkspace", "EpubPane EpubPanel EpubDrawer"];
    let settings: &[&str] = &["Root", "PaneWorkspace", "EpubPane EpubPanel EpubSettings"];
    let books: &[&str] = &["Root", "PaneWorkspace", "BooksPane"];
    for (contexts, keys, id) in [
        (page, "j", "epub::NextPage"),
        (page, "g g", "epub::Start"),
        (page, "f", "epub::Hints"),
        (page, "space e ,", "epub::Settings"),
        (page, "space e r", "epub::ReadAloud"),
        (page, "space e h", "epub::OpenHighlightsNote"),
        (drawer, "j", "epub::DrawerDown"),
        (drawer, "k", "epub::DrawerUp"),
        (drawer, "g g", "epub::DrawerFirst"),
        (drawer, "shift-g", "epub::DrawerLast"),
        (drawer, "l", "epub::DrawerNextTab"),
        (drawer, "h", "epub::DrawerPreviousTab"),
        (drawer, "shift-d", "epub::DrawerRemove"),
        (drawer, "o", "epub::DrawerShowInNote"),
        // ⇥ still closes the drawer; find and zoom still work under it.
        (drawer, "tab", "epub::ShowContents"),
        (drawer, "/", "epub::Find"),
        (drawer, "f", "epub::Hints"),
        (settings, "j", "epub::SettingDown"),
        (settings, "k", "epub::SettingUp"),
        (settings, "h", "epub::SettingLess"),
        (settings, "l", "epub::SettingMore"),
        (books, "h", "books::Left"),
        (books, "j", "books::Down"),
        (books, "k", "books::Up"),
        (books, "l", "books::Right"),
        (books, "g g", "books::First"),
        (books, "shift-g", "books::Last"),
        (books, "v", "books::OpenBeside"),
        (books, "-", "books::Parent"),
        (books, "/", "books::Search"),
        (books, "ctrl-f", "books::NextPage"),
        (books, "ctrl-b", "books::PreviousPage"),
        (books, "f", "books::Hints"),
        (books, "space e o", "books::CycleOrder"),
        (books, "space e l", "books::ToggleLayout"),
        (books, "space e s", "books::ToggleNested"),
        (books, "space e t", "books::ToggleFolders"),
        (books, "space e g", "books::GoToFolder"),
        // The workspace's keys still reach the library.
        (books, "shift-h", "pane::GoBack"),
    ] {
        assert_eq!(runs(&table, contexts, keys), Some(id), "{keys} in {contexts:?}");
    }
    // The page's keys stand aside while a panel is open.
    for keys in ["j", "k", "shift-j", "shift-k", "g g", "shift-g"] {
        assert!(
            !runs(&table, drawer, keys)
                .is_some_and(|id| ["epub::NextPage", "epub::PreviousPage", "epub::Start", "epub::End"].contains(&id)),
            "{keys} in the drawer"
        );
        assert!(
            !runs(&table, settings, keys)
                .is_some_and(|id| ["epub::NextPage", "epub::PreviousPage", "epub::Start", "epub::End"].contains(&id)),
            "{keys} in settings"
        );
    }
}

#[test]
fn the_rest_of_section_5_has_its_keys_where_they_belong() {
    let table = table();
    let pdf: &[&str] = &["Root", "PaneWorkspace", "PdfPane"];
    let epub: &[&str] = &["Root", "PaneWorkspace", "EpubPane"];
    let tasks: &[&str] = &["Root", "PaneWorkspace", "TasksPane"];
    let graph: &[&str] = &["Root", "PaneWorkspace", "GraphPane", "GraphStage"];
    let outline: &[&str] = &["Root", "PaneWorkspace", "OutlineTree"];
    let chat: &[&str] = &["Root", "PaneWorkspace", "ChatPane"];
    let composer: &[&str] = &["Root", "PaneWorkspace", "ChatPane", "NotolibraEditor vim_mode=normal"];
    for (contexts, keys, id) in [
        (PAGE, "shift-r", "browser::HardReload"),
        (PAGE, "ctrl-c", "browser::Stop"),
        (PAGE, "shift-o", "workspace::OpenWebPage"),
        (PAGE, "y f", "browser::CopyLinkHint"),
        (PAGE, "y m", "browser::CopyMarkdownLink"),
        (PAGE, "shift-p", "browser::OpenCopiedUrlInNewTab"),
        (PAGE, "] ]", "browser::NextPageLink"),
        (PAGE, "[ [", "browser::PreviousPageLink"),
        (PAGE, "g u", "browser::UpUrl"),
        (PAGE, "space e m", "browser::MarkArea"),
        // `[b` `]b` stay the tabs' beside the pages' `[[` `]]`.
        (PAGE, "] b", "pane::NextTab"),
        (pdf, "f", "pdf::LinkHints"),
        (pdf, "tab", "pdf::ToggleOutline"),
        (pdf, "v", "pdf::VisualMode"),
        (pdf, "y", "pdf::Copy"),
        (pdf, "shift-g", "pdf::Bottom"),
        (epub, "tab", "epub::ShowContents"),
        (epub, "/", "epub::Find"),
        (epub, "n", "epub::FindNext"),
        (epub, "shift-n", "epub::FindPrevious"),
        (epub, "z i", "epub::ZoomIn"),
        (epub, "z o", "epub::ZoomOut"),
        (epub, "z 0", "epub::ZoomReset"),
        // Books keep a history now, through the workspace's Back.
        (epub, "shift-h", "pane::GoBack"),
        (epub, "ctrl-i", "pane::GoForward"),
        (FILES, "v", "files::OpenSplitRight"),
        (FILES, "o", "files::OpenSplitDown"),
        (outline, "-", "outline::Parent"),
        (outline, "h", "outline::Collapse"),
        (tasks, "j", "tasks::CursorDown"),
        (tasks, "k", "tasks::CursorUp"),
        // Deeper than the panes' `x` (Close tab).
        (tasks, "x", "tasks::ToggleDone"),
        (tasks, "enter", "tasks::Open"),
        (graph, "f", "graph::NodeHints"),
        (chat, "ctrl-c", "chat::Stop"),
        (chat, "space e q", "chat::EditQueued"),
        // The composer passes ⌃C on in normal mode (`editor::view::vim`).
        (composer, "ctrl-c", "chat::Stop"),
        (composer, "space e q", "chat::EditQueued"),
    ] {
        assert_eq!(runs(&table, contexts, keys), Some(id), "{contexts:?} {keys}");
    }
    // Elsewhere they are not theirs: `x` still closes a tab outside Tasks,
    // `f` in Files is nothing, ⌃C in a note is nobody's.
    assert_eq!(runs(&table, FILES, "x"), Some("pane::CloseTab"));
    assert_eq!(runs(&table, FILES, "f"), None);
    assert_eq!(runs(&table, NOTE_NORMAL, "ctrl-c"), None);
    assert_eq!(runs(&table, FILES, "y m"), None);
    // A page's field, and the composer's insert mode, keep every one of them.
    for contexts in [
        &["Root", "PaneWorkspace", "BrowserPane VimText PageField"][..],
        &["Root", "PaneWorkspace", "ChatPane", "NotolibraEditor vim_mode=insert"][..],
    ] {
        let contexts = stack(contexts);
        for keys in ["ctrl-c", "y m", "shift-r", "] ]", "space e q"] {
            assert!(table.lookup(&t(keys), &contexts, classify(&contexts)).is_empty(), "{keys} in {contexts:?}");
        }
    }
}

/// The keys built on November 3, 2026 (the third pass: docs/keymaps.md →
/// What shipped): each where it belongs and nowhere else.
#[test]
fn the_third_pass_keys_are_scoped() {
    let table = table();
    let note = &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=normal"];
    let visual = &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=visual"];
    let composer = &["Root", "PaneWorkspace", "ChatPane", "NotolibraEditor vim_mode=normal"];
    let reading = &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=read"];
    // Notes: tasks, moved lines, folds and comments, but not in the composer.
    for (keys, id) in [
        ("space e x", "editor::ToggleTask"),
        ("] e", "editor::MoveLineDown"),
        ("[ e", "editor::MoveLineUp"),
        ("z c", "editor::Fold"),
        ("z o", "editor::Unfold"),
        ("z a", "editor::ToggleFold"),
        ("z shift-m", "editor::FoldAll"),
        ("z shift-r", "editor::UnfoldAll"),
        ("g c c", "editor::ToggleComment"),
    ] {
        assert_eq!(runs(&table, note, keys), Some(id), "{keys}");
        assert_ne!(runs(&table, composer, keys), Some(id), "{keys} in the composer");
    }
    assert_eq!(runs(&table, visual, "g c"), Some("editor::ToggleComment"));
    assert_eq!(runs(&table, note, "g c"), None, "`gc` waits for its `c` in normal mode");
    // Reading view scrolls; a note in normal mode keeps its engine's keys.
    for (keys, id) in [
        ("j", "editor::ReadingDown"),
        ("k", "editor::ReadingUp"),
        ("d", "editor::ReadingHalfDown"),
        ("u", "editor::ReadingHalfUp"),
        ("g g", "editor::ReadingTop"),
        ("shift-g", "editor::ReadingBottom"),
        ("/", "editor::Find"),
    ] {
        assert_eq!(runs(&table, reading, keys), Some(id), "{keys}");
    }
    assert_ne!(runs(&table, note, "j"), Some("editor::ReadingDown"));
    // Back and forward: the chat's timeline (and the Learn tutor's), Learn's
    // pages, and Code through the workspace's ⌃O past the engine's list.
    let timeline: &[&str] = &["Root", "PaneWorkspace", "ChatPane"];
    let tutor: &[&str] = &["Root", "PaneWorkspace", "LearnPane", "ChatPane"];
    for stack in [timeline, tutor] {
        assert_eq!(runs(&table, stack, "shift-h"), Some("chat::Back"));
        assert_eq!(runs(&table, stack, "ctrl-o"), Some("chat::Back"));
        assert_eq!(runs(&table, stack, "ctrl-i"), Some("chat::Forward"));
    }
    assert_eq!(runs(&table, &["Root", "PaneWorkspace", "LearnPane"], "ctrl-o"), Some("learn::Back"));
    assert_eq!(runs(&table, &["Root", "PaneWorkspace", "CodePane", "CodeEditor vim_mode=normal"], "ctrl-o"), Some("pane::GoBack"));
    // Recently closed, the Artboard's commands on `:`, the Library's grid.
    assert_eq!(runs(&table, FILES, "space d shift-u"), Some("palette::RecentlyClosed"));
    assert_eq!(runs(&table, &["Root", "PaneWorkspace", "NotePane", "Artboard"], ":"), Some("palette::BoardCommands"));
    assert_eq!(runs(&table, &["Root", "PaneWorkspace", "DrawingCanvas"], ":"), Some("vim::CommandLine"));
    for (keys, id) in [("h", "library::GridLeft"), ("j", "library::GridDown"), ("k", "library::GridUp"), ("l", "library::GridRight")] {
        assert_eq!(runs(&table, &["Root", "PaneWorkspace", "LibraryPane", "Library"], keys), Some(id));
    }
}

#[test]
fn the_canvases_own_keys_are_listed_and_never_bound() {
    let registry = Registry::defaults();
    let shown: Vec<&crate::keymap::Action> = registry.actions.iter().filter(|a| a.display_only()).collect();
    assert!(shown.iter().any(|a| a.context == Some("Artboard")) && shown.iter().any(|a| a.context == Some("DrawingCanvas")));
    for mode in Mode::ALL {
        let planned = plan(&registry, mode, &user::UserKeymap::default());
        assert!(
            planned.iter().all(|p| p.id.is_none_or(|id| !id.starts_with("board::") && !id.starts_with("drawing::"))),
            "{mode:?} binds a canvas's own key"
        );
    }
    // `?` on a board lists them; a note doesn't.
    let board = stack(&["Root", "PaneWorkspace", "NotePane", "Artboard"]);
    let note = stack(&["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=normal"]);
    let duplicate = registry.get("board::Duplicate").expect("the Artboard's Duplicate");
    assert!(crate::keymap::works_in(duplicate, Mode::Vim, &board) && crate::keymap::works_in(duplicate, Mode::Regular, &board));
    assert!(!crate::keymap::works_in(duplicate, Mode::Vim, &note));
    // keymap.json can't bind them: they are their views' own.
    let user = user::parse(r#"[{ "bindings": { "cmd-y": "board::Duplicate" } }]"#, &registry);
    assert!(user.errors.iter().any(|e| e.contains("reads itself")), "{:?}", user.errors);
}

#[test]
fn the_pane_keys_run_from_insert_mode_when_passed() {
    let table = table();
    for contexts in [
        &["Root", "PaneWorkspace", "ChatPane", "NotolibraEditor vim_mode=insert"][..],
        &["Root", "PaneWorkspace", "NotePane", "NotolibraEditor vim_mode=insert"][..],
        &["Root", "PaneWorkspace", "CodePane", "CodeEditor vim_mode=insert"][..],
    ] {
        let found = table.lookup(&t("ctrl-l"), &stack(contexts), Focus::Normal);
        assert!(!found.is_empty(), "{contexts:?}");
    }
}

#[test]
fn a_notebooks_command_mode_has_jupyters_keys_and_its_cells_keep_their_own() {
    let table = table();
    let command: &[&str] = &["Root", "PaneWorkspace", "PaneGroup", "Notebook"];
    let cell: &[&str] = &["Root", "PaneWorkspace", "PaneGroup", "Notebook", "CodeEditor NotebookCell vim_mode=normal"];
    assert_eq!(classify(&stack(command)), Focus::Normal);
    for (keys, id) in [
        ("j", "notebook::SelectNext"),
        ("k", "notebook::SelectPrevious"),
        ("g g", "notebook::SelectFirst"),
        ("shift-g", "notebook::SelectLast"),
        ("shift-j", "notebook::ExtendDown"),
        ("shift-k", "notebook::ExtendUp"),
        ("i", "notebook::EditCellInsert"),
        ("a", "notebook::InsertAbove"),
        ("b", "notebook::InsertBelow"),
        ("d d", "notebook::DeleteCells"),
        ("z", "notebook::UndoCells"),
        ("u", "notebook::UndoCells"),
        // Jupyter's cut beats the workspace's `x` (close the tab) here.
        ("x", "notebook::CutCells"),
        ("c", "notebook::CopyCells"),
        ("v", "notebook::PasteBelow"),
        ("shift-v", "notebook::PasteAbove"),
        ("[ e", "notebook::MoveCellsUp"),
        ("] e", "notebook::MoveCellsDown"),
        ("m", "notebook::MakeMarkdown"),
        ("y", "notebook::MakeCode"),
        ("r", "notebook::MakeRaw"),
        ("shift-m", "notebook::MergeCells"),
        ("o", "notebook::ToggleOutput"),
        ("shift-o", "notebook::ToggleOutputScrolling"),
        ("0 0", "notebook::RestartKernel"),
        ("ctrl-c", "notebook::InterruptKernel"),
        ("space e r", "notebook::RunCell"),
        ("space e a", "notebook::RunAll"),
        ("space e shift-r", "notebook::RestartKernel"),
        ("space e c", "notebook::ClearOutputs"),
    ] {
        assert_eq!(runs(&table, command, keys), Some(id), "{keys}");
        // Each runs at once: nothing longer starts with the same keys.
        let contexts = stack(command);
        let lookup = table.lookup(&t(keys), &contexts, classify(&contexts));
        assert!(lookup.next.is_empty(), "{keys} also begins {:?}", lookup.next.iter().map(|n| n.token.clone()).collect::<Vec<_>>());
    }
    // The pane keys and the leader stay.
    assert_eq!(runs(&table, command, "ctrl-w v"), Some("pane::SplitRight"));
    // A cell's normal mode passes only what its engine doesn't own: the
    // leader's notebook menu reaches it, Jupyter's letters don't.
    assert_eq!(runs(&table, cell, "space e r"), Some("notebook::RunCell"));
    assert_eq!(runs(&table, cell, "space e a"), Some("notebook::RunAll"));
    for keys in ["a", "b", "x", "m", "o", "d d", "j", "shift-j", "0 0", "ctrl-c"] {
        assert!(!runs(&table, cell, keys).is_some_and(|id| id.starts_with("notebook::")), "{keys} in a cell");
    }
    // Insert mode: nothing.
    assert_eq!(runs(&table, &["Root", "PaneWorkspace", "Notebook", "CodeEditor NotebookCell vim_mode=insert"], "space e r"), None);
}

#[test]
fn learn_is_usable_by_keyboard_and_keeps_its_own_letters() {
    let table = table();
    let page: &[&str] = &["Root", "PaneWorkspace", "LearnPane"];
    let map: &[&str] = &["Root", "PaneWorkspace", "LearnPane LearnMap"];
    let hinting: &[&str] = &["Root", "PaneWorkspace", "LearnPane LearnHints"];
    let answer: &[&str] = &["Root", "PaneWorkspace", "LearnPane", "NotolibraEditor vim_mode=normal"];
    let code: &[&str] = &["Root", "PaneWorkspace", "LearnPane", "CodeEditor vim_mode=normal"];
    let tutor: &[&str] = &["Root", "PaneWorkspace", "LearnPane", "ChatPane"];
    for (keys, id) in [
        ("f", "learn::Hints"),
        ("g i", "learn::FocusText"),
        ("j", "learn::ScrollDown"),
        ("k", "learn::ScrollUp"),
        ("ctrl-e", "learn::ScrollDown"),
        ("ctrl-d", "learn::HalfPageDown"),
        ("ctrl-u", "learn::HalfPageUp"),
        ("g g", "learn::ScrollToTop"),
        ("shift-g", "learn::ScrollToBottom"),
        ("] ]", "learn::NextPart"),
        ("[ [", "learn::PreviousPart"),
        ("n", "learn::NextPart"),
        ("shift-n", "learn::PreviousPart"),
        ("i", "learn::TypeAnswer"),
        ("shift-h", "learn::Back"),
        ("shift-l", "learn::Forward"),
    ] {
        assert_eq!(runs(&table, page, keys), Some(id), "{keys}");
        assert_eq!(runs(&table, map, keys), Some(id), "{keys} on the map");
    }
    // `h` `l` pan the map only: elsewhere `h` is an assignment's Hand in.
    assert_eq!(runs(&table, map, "h"), Some("learn::PanLeft"));
    assert_eq!(runs(&table, map, "l"), Some("learn::PanRight"));
    assert_eq!(runs(&table, page, "h"), None);
    // The map zooms as the Vault graph does, and as the readers' `zi` `zo` `z0`.
    for (keys, id) in [
        ("+", "learn::ZoomIn"),
        ("=", "learn::ZoomIn"),
        ("z i", "learn::ZoomIn"),
        ("-", "learn::ZoomOut"),
        ("z o", "learn::ZoomOut"),
        ("0", "learn::FitMap"),
        ("z 0", "learn::FitMap"),
    ] {
        assert_eq!(runs(&table, map, keys), Some(id), "{keys} on the map");
        assert_eq!(runs(&table, page, keys), None, "{keys} off the map");
    }
    // Learn's own letters stay its own: a test's `d`, a study step's `b` `p` `q`,
    // a skill page's `s` `t`, an assignment's `r` `o`, a review's digits.
    for key in ["d", "b", "p", "q", "s", "t", "r", "o", "1", "4"] {
        assert!(table.lookup(&t(key), &stack(page), classify(&stack(page))).is_empty(), "{key} is Learn's own");
    }
    // While hints show, every letter is theirs (the leader still works).
    for key in ["f", "j", "k", "g", "s", "a", "d", "l", "h"] {
        assert!(table.lookup(&t(key), &stack(hinting), classify(&stack(hinting))).is_empty(), "{key} while hinting");
    }
    assert_eq!(runs(&table, hinting, "space w v"), Some("pane::SplitRight"));
    // An answer box's or a code question's normal mode, and the tutor, keep their own `j` `f` `gg`.
    for stack_ in [answer, code] {
        for keys in ["f", "j", "g g", "] ]"] {
            assert_ne!(runs(&table, stack_, keys).map(|id| id.starts_with("learn::")), Some(true), "{keys} in {stack_:?}");
        }
    }
    // A box's normal mode: Tab and ⇧Tab go on to the next box (the page's Tab
    // and ⌘↵ are bound in both modes, so gpui's keymap has them, not this
    // table); in insert mode and in the tutor Tab stays the editor's.
    let typing: &[&str] = &["Root", "PaneWorkspace", "LearnPane", "NotolibraEditor vim_mode=insert"];
    assert_eq!(runs(&table, answer, "tab"), Some("learn::NextField"));
    assert_eq!(runs(&table, answer, "shift-tab"), Some("learn::PreviousField"));
    assert_eq!(runs(&table, typing, "tab"), None);
    assert_eq!(runs(&table, tutor, "tab"), None);
    assert_eq!(runs(&table, tutor, "j"), Some("chat::ScrollDown"));
    assert_eq!(runs(&table, tutor, "f"), None);
}

#[test]
fn space_v_is_media_mode_everywhere_and_its_keys_reach_the_registry() {
    let table = table();
    for contexts in [FILES, NOTE_NORMAL, CODE_NORMAL, DRAWING, &["Root", "PaneWorkspace", "BrowserPane"][..]] {
        assert_eq!(runs(&table, contexts, "space v"), Some("vim::MediaMode"), "{contexts:?}");
    }
    use super::view::{MediaKey, media_key_action};
    for (key, id) in [
        ("k", "audio::PaneVolumeUp"),
        ("j", "audio::PaneVolumeDown"),
        ("l", "audio::FasterPlayback"),
        ("h", "audio::SlowerPlayback"),
        ("=", "audio::NormalPlayback"),
    ] {
        assert_eq!(media_key_action(key), Some(MediaKey::Run(id, false)), "{key}");
        // Each is an action the registry knows, so `run_first` can find it.
        assert!(crate::keymap::defaults::actions().iter().any(|a| a.id == id), "{id}");
    }
    assert_eq!(media_key_action("m"), Some(MediaKey::Run("audio::TogglePaneMute", true)));
    for key in ["escape", "enter", "q"] {
        assert_eq!(media_key_action(key), Some(MediaKey::Leave));
    }
    assert_eq!(media_key_action("x"), None);
}

#[test]
fn speed_messages() {
    assert_eq!(crate::audio::speed_said(1.), "Normal speed");
    assert_eq!(crate::audio::speed_said(1.5), "Speed 1.5×");
    assert_eq!(crate::audio::speed_said(0.25), "Speed 0.25×");
    assert_eq!(crate::audio::speed_said(2.), "Speed 2×");
}
