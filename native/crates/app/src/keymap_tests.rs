//! The shortcut registry's tests (`crate::keymap`, in `app_core`): here, in
//! the app crate, because they look up every registered action, and the
//! actions are declared across all the crates the app links.

// Not `crate::keymap::*` alone: gpui's `test` attribute would replace the standard one.
use crate::keymap::user::{self, UserKeymap};
use crate::keymap::{Layer, Mode, Registry, keys, plan, shown};
use std::collections::{HashMap, HashSet};

fn registry() -> Registry {
    // The canvases' keys, as their applets add them at startup.
    applet_artboard::register_keys();
    crate::drawing::register_keys();
    Registry::defaults()
}

fn keys_in(registry: &Registry, id: &str, context: Option<&str>) -> Vec<String> {
    let action = registry.get(id).unwrap_or_else(|| panic!("no {id}"));
    action
        .binds
        .iter()
        .filter(|b| b.context == context && b.layer != Layer::Vim && b.layer != Layer::Display)
        .map(|b| keys::normalize(b.keys))
        .collect()
}

/// Every key bound in `context` (both and regular layers), and what for.
fn bound_in(registry: &Registry, context: Option<&str>) -> HashMap<String, &'static str> {
    let mut out = HashMap::new();
    for action in &registry.actions {
        for bind in action.binds.iter().filter(|b| b.context == context && b.layer != Layer::Vim && b.layer != Layer::Display) {
            out.insert(keys::normalize(bind.keys), action.id);
        }
    }
    out
}

#[test]
fn every_action_has_an_id_a_title_and_a_real_gpui_action() {
    let registry = registry();
    let registered: HashSet<&str> = gpui_kit::generate_list_of_all_registered_actions().map(|a| a.name).collect();
    let mut ids = HashSet::new();
    for action in &registry.actions {
        assert!(ids.insert(action.id), "{} twice", action.id);
        let (namespace, name) = action.id.split_once("::").unwrap_or_else(|| panic!("{} isn't namespace::Name", action.id));
        assert!(!namespace.is_empty() && name.chars().next().is_some_and(char::is_uppercase), "{}", action.id);
        assert!(!action.title.trim().is_empty(), "{} has no title", action.id);
        assert!(
            action.display_only() || registered.contains(action.action),
            "{} dispatches {}, which no actions! declares",
            action.id,
            action.action
        );
    }
    assert!(registry.actions.len() > 300, "{}", registry.actions.len());
}

#[test]
fn every_key_and_context_parses() {
    let registry = registry();
    for action in &registry.actions {
        for bind in &action.binds {
            keys::check(bind.keys).unwrap_or_else(|e| panic!("{}: {e}", action.id));
            if let Some(context) = bind.context {
                gpui_kit::KeyBindingContextPredicate::parse(context).unwrap_or_else(|e| panic!("{}: {context}: {e}", action.id));
            }
        }
    }
    for release in &registry.releases {
        for k in release.keys {
            keys::check(k).unwrap();
        }
    }
}

#[test]
fn no_key_means_two_things_in_one_context_and_mode() {
    let registry = registry();
    for mode in Mode::ALL {
        let mut seen: HashMap<(String, Option<&str>), &str> = HashMap::new();
        for action in &registry.actions {
            // A view's own keys are its registry's to keep apart.
            for bind in action.binds.iter().filter(|b| b.layer.listed_in(mode) && b.layer != Layer::Display) {
                let key = (keys::normalize(bind.keys), bind.context);
                if let Some(other) = seen.insert(key.clone(), action.id) {
                    assert_eq!(other, action.id, "{:?} {} is both {other} and {} ({mode:?})", key.1, key.0, action.id);
                }
            }
        }
    }
}

#[test]
fn releases_name_keys_their_context_doesnt_bind() {
    let registry = registry();
    for release in &registry.releases {
        let bound = bound_in(&registry, Some(release.context));
        for k in release.keys {
            assert!(!bound.contains_key(&keys::normalize(k)), "{} releases {k}, which it binds", release.context);
        }
    }
}

/// The decisions of November 3, 2026 (docs/product-design.md → Keymaps).
#[test]
fn the_decided_regular_keys() {
    let r = registry();
    let has = |id: &str, context: Option<&str>, k: &str| assert!(keys_in(&r, id, context).contains(&keys::normalize(k)), "{id} lacks {k}");
    let ws = Some("PaneWorkspace");
    has("palette::Open", None, "cmd-k");
    has("palette::Commands", None, "cmd-p");
    has("palette::Commands", None, "cmd-shift-p");
    has("palette::QuickOpen", None, "cmd-o");
    has("pane::ReopenClosedTab", ws, "cmd-shift-t");
    has("workspace::InsertTemplate", ws, "cmd-alt-shift-t");
    assert!(!keys_in(&r, "workspace::InsertTemplate", ws).contains(&keys::normalize("cmd-shift-t")));
    // Pages: ⌘L the address bar, ⇧⌘L add to chat, and the browser's keys.
    has("browser::FocusAddressBar", Some("BrowserPane"), "cmd-l");
    has("chat::AddToChat", Some("BrowserPane"), "cmd-shift-l");
    has("chat::AddToChat", ws, "cmd-l");
    for (id, k) in [
        ("browser::Back", "cmd-["),
        ("browser::Forward", "cmd-]"),
        ("browser::Reload", "cmd-r"),
        ("browser::Find", "cmd-f"),
        ("browser::ZoomIn", "cmd-="),
        ("browser::ZoomOut", "cmd--"),
        ("browser::ResetZoom", "cmd-0"),
    ] {
        has(id, Some("BrowserPane"), k);
    }
    // The terminal: ⌘K is the palette's, Clear is ⌥⌘K.
    has("terminal::Clear", Some("TerminalPane"), "cmd-alt-k");
    assert!(!bound_in(&r, Some("TerminalPane")).contains_key("cmd-k"));
    // ⇧⌘[ ⇧⌘] are tabs; chats are ⌥⌘[ ⌥⌘].
    has("pane::PreviousTab", ws, "cmd-shift-[");
    has("pane::NextTab", ws, "cmd-shift-]");
    has("chat::PreviousChat", Some("ChatPane"), "cmd-alt-[");
    has("chat::NextChat", Some("ChatPane"), "cmd-alt-]");
    assert!(!bound_in(&r, Some("ChatPane")).contains_key(&keys::normalize("cmd-shift-[")));
    // Panes: Ghostty's.
    for (id, k) in [
        ("pane::FocusLeft", "cmd-alt-left"),
        ("pane::FocusDown", "cmd-alt-down"),
        ("pane::Wider", "ctrl-cmd-right"),
        ("pane::Shorter", "ctrl-cmd-up"),
        ("pane::SwapUp", "cmd-alt-shift-up"),
        ("pane::SplitRight", "cmd-\\"),
        ("pane::SplitDown", "cmd-|"),
        ("pane::Close", "cmd-shift-w"),
        ("pane::FocusNext", "f6"),
    ] {
        has(id, ws, k);
    }
    // Code keeps ⌥⌘↑↓ for cursors, and no longer shadows Split down or Open tabs.
    has("code::AddCursorAbove", Some("CodeEditor"), "cmd-alt-up");
    let code = bound_in(&r, Some("CodeEditor"));
    for k in ["cmd-|", "cmd-shift-\\", "cmd-shift-k", "cmd-k", "cmd-p", "cmd-o"] {
        assert!(!code.contains_key(&keys::normalize(k)), "Code shadows {k} with {:?}", code.get(&keys::normalize(k)));
    }
    has("code::JumpToBracket", Some("CodeEditor"), "ctrl-m");
    has("code::DeleteLines", Some("CodeEditor"), "ctrl-shift-k");
    // Notes: ⌘B ⌘I, Insert link on ⌥⌘K, and no ⌃↑ ⌃↓ (Mission Control's).
    let notes = bound_in(&r, Some("NotolibraEditor"));
    assert_eq!(notes.get("cmd-b"), Some(&"editor::Bold"));
    assert_eq!(notes.get("cmd-i"), Some(&"editor::Italic"));
    assert_eq!(notes.get(&keys::normalize("cmd-alt-k")), Some(&"editor::InsertLink"));
    assert!(!notes.contains_key("ctrl-up") && !notes.contains_key("ctrl-down"));
    // Workspaces on ⌘1–9 (a WM's Super+N), tabs on ⌃1–9, ⌃⇧1–9 send the
    // tab to a workspace.
    has("workspace::Show1", None, "cmd-1");
    has("workspace::ShowLast", None, "cmd-9");
    has("pane::ShowTab1", Some("PaneWorkspace"), "ctrl-1");
    has("pane::ShowLastTab", Some("PaneWorkspace"), "ctrl-9");
    has("workspace::MoveTabTo1", None, "ctrl-shift-1");
}

/// No Hyper chord, and no new ⌥-letter key: the few that exist are in the
/// Commands palette too (a window manager may take them).
#[test]
fn window_manager_keys_stay_free() {
    let r = registry();
    let existing = ["alt-z", "alt-l", "alt-shift-f", "alt-shift-i"];
    for action in &r.actions {
        // Not the canvases' own keys, which their registries keep.
        for bind in action.binds.iter().filter(|b| b.layer != Layer::Vim && b.layer != Layer::Display) {
            for stroke in keys::normalize(bind.keys).split(' ') {
                let parts: Vec<&str> = stroke.split('-').collect();
                let has = |m: &str| parts[..parts.len() - 1].contains(&m);
                assert!(!(has("ctrl") && has("alt") && has("shift") && has("cmd")), "{} uses Hyper: {}", action.id, bind.keys);
                let key = parts[parts.len() - 1];
                let alt_letter =
                    has("alt") && !has("cmd") && !has("ctrl") && key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric());
                if alt_letter {
                    assert!(existing.contains(&stroke), "{} adds an ⌥-letter key: {}", action.id, bind.keys);
                    assert!(action.palette, "{} has only an ⌥-letter key and isn't in the palette", action.id);
                }
            }
        }
    }
}

#[test]
fn context_less_bindings_come_first_and_the_users_last() {
    let r = registry();
    let user = user::parse(r#"[{ "context": "PaneWorkspace", "bindings": { "cmd-y": "pane::SplitRight" } }]"#, &r);
    assert!(user.errors.is_empty(), "{:?}", user.errors);
    let planned = plan(&r, Mode::Regular, &user);
    let first_contextual = planned.iter().position(|p| p.context.is_some()).unwrap();
    assert!(
        planned[first_contextual..].iter().filter(|p| !p.from_user).all(|p| p.context.is_some()),
        "a context-less default after a contextual one"
    );
    let last = planned.last().unwrap();
    assert!(last.from_user && last.keys == "cmd-y" && last.action.as_deref() == Some("pane_workspace::SplitRight"));
    // Notebook cells' ⌘↵ after the code editor's; Learn's Esc after the editor's.
    let at = |action: &str, k: &str| planned.iter().position(|p| p.action.as_deref() == Some(action) && p.keys == k).unwrap();
    assert!(at("notebook::RunCell", "cmd-enter") > at("code_editor::InsertLineBelow", "cmd-enter"));
    assert!(at("learn::LeaveLearnBox", "escape") > at("note_editor::SimplifySelection", "escape"));
    // Vim's recorded keys aren't bound yet.
    assert!(!planned.iter().any(|p| p.keys == "ctrl-w v"));
}

#[test]
fn shown_keys_follow_the_users_file() {
    let r = registry();
    let user = user::parse(
        r#"[
        { "bindings": { "ctrl-alt-e": null } },
        { "context": "PaneWorkspace", "bindings": { "cmd-y": "pane::SplitRight", "cmd-\\": "pane::SplitDown" } }
    ]"#,
        &r,
    );
    assert!(user.errors.is_empty(), "{:?}", user.errors);
    let shown = shown(&plan(&r, Mode::Regular, &user));
    assert_eq!(shown.get("pane::SplitRight").unwrap(), &vec!["cmd-y".to_owned()]);
    assert_eq!(shown.get("pane::SplitDown").unwrap()[0], "cmd-\\");
    assert!(shown.get("workspace::Next").is_none_or(|k| k.is_empty()));
    assert_eq!(shown.get("palette::Open").unwrap(), &vec!["cmd-k".to_owned()]);
}

#[test]
fn a_mode_section_applies_in_its_mode_only() {
    let r = registry();
    let user = user::parse(r#"[{ "mode": "vim", "bindings": { "f13": "pane::SplitRight" } }]"#, &r);
    assert!(user.errors.is_empty(), "{:?}", user.errors);
    assert!(!plan(&r, Mode::Regular, &user).iter().any(|p| p.from_user));
    assert!(plan(&r, Mode::Vim, &user).iter().any(|p| p.from_user && p.keys == "f13"));
}

#[test]
fn keymap_json_reads_zeds_shape_with_comments() {
    let r = registry();
    let text = r#"// my keys
    [
      // panes
      { "context": "PaneWorkspace", "bindings": { "ctrl-w h": "pane::FocusLeft", "cmd-k": null } }, /* more */
      { "bindings": { "cmd-shift-p": "palette::Commands" }, "use_key_equivalents": true }
    ]"#;
    let parsed = user::parse(text, &r);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.sections.len(), 2);
    assert_eq!(parsed.sections[0].context.as_deref(), Some("PaneWorkspace"));
    assert!(parsed.sections[0].bindings.contains(&("ctrl-w h".into(), Some("pane::FocusLeft".into()))));
    assert!(parsed.sections[0].bindings.contains(&("cmd-k".into(), None)));
    assert_eq!(parsed.sections[1].context, None);
    // The starter file is valid and empty.
    assert_eq!(user::parse(user::STARTER, &r), UserKeymap::default());
}

#[test]
fn keymap_json_errors_name_what_is_supported_and_where() {
    let r = registry();
    let parsed = user::parse(
        r#"[{ "context": "PaneWorkspace", "bindings": { "cmd-y": "pane::SplitRigth", "hyper-k": "pane::SplitDown", "cmd-u": ["pane::SplitDown", {}], "cmd-j": "pane::SplitDown" } }]"#,
        &r,
    );
    assert_eq!(parsed.sections[0].bindings, vec![("cmd-j".into(), Some("pane::SplitDown".into()))], "the good binding stays");
    assert_eq!(parsed.errors.len(), 3, "{:?}", parsed.errors);
    let unknown = parsed.errors.iter().find(|e| e.contains("SplitRigth")).unwrap();
    assert!(
        unknown.contains("pane::SplitRight") && unknown.contains("docs/keymaps.md") && unknown.contains("Settings → Hotkeys"),
        "{unknown}"
    );
    let key = parsed.errors.iter().find(|e| e.contains("hyper")).unwrap();
    assert!(key.contains("cmd, ctrl, alt, shift") && key.contains("docs/keymaps.md"), "{key}");
    assert!(parsed.errors.iter().any(|e| e.contains("arguments")));
    // A section's own mistakes.
    let bad = user::parse(r#"[{ "context": "PaneWorkspace &&", "mode": "emacs", "colour": 1, "bindings": {} }, 3]"#, &r);
    assert!(bad.errors.iter().any(|e| e.contains("context predicate")), "{:?}", bad.errors);
    assert!(bad.errors.iter().any(|e| e.contains("\"regular\" or \"vim\"")));
    assert!(bad.errors.iter().any(|e| e.contains("unknown field “colour”")));
    assert!(bad.errors.iter().any(|e| e.contains("section 2")));
    // Not a list, or not JSON.
    assert!(user::parse(r#"{ "bindings": {} }"#, &r).errors[0].contains("list of sections"));
    assert!(user::parse("[{", &r).errors[0].contains("not valid JSON"));
}

#[test]
fn vim_keys_are_recorded_for_the_pane_layer() {
    let r = registry();
    let vim = |id: &str| r.get(id).unwrap().binds.iter().filter(|b| b.layer == Layer::Vim).map(|b| b.keys).collect::<Vec<_>>();
    assert!(vim("pane::FocusLeft").contains(&"ctrl-h"));
    assert!(vim("pane::FocusLeft").contains(&"ctrl-w h"));
    assert!(vim("pane::SplitRight").contains(&"ctrl-w v"));
    assert!(vim("palette::QuickOpen").contains(&"space space"));
}

/// What `install` does without an `App`: every planned binding builds its
/// action and parses as gpui loads it, in both modes.
#[test]
fn every_planned_binding_loads() {
    use gpui_kit::{DummyKeyboardMapper, KeyBinding, KeyBindingContextPredicate, NoAction};
    // Named, so the build's stray-binding rule (design_debt_rules.rs)
    // counts only the registry's own call.
    let load = KeyBinding::load;
    let r = registry();
    let builders: HashMap<&str, _> = gpui_kit::generate_list_of_all_registered_actions().map(|a| (a.name, a.build)).collect();
    for mode in Mode::ALL {
        for p in plan(&r, mode, &UserKeymap::default()) {
            let action: Box<dyn gpui_kit::Action> = match &p.action {
                Some(name) => (builders[name.as_str()])(serde_json::json!({})).unwrap_or_else(|e| panic!("{name}: {e}")),
                None => Box::new(NoAction),
            };
            let predicate = p.context.as_deref().map(|c| std::rc::Rc::new(KeyBindingContextPredicate::parse(c).unwrap()));
            load(&p.keys, action, predicate, false, None, &DummyKeyboardMapper).unwrap_or_else(|e| panic!("{}: {e}", p.keys));
        }
    }
}

#[test]
fn the_rest_of_section_5_has_its_regular_keys() {
    let registry = registry();
    let browser = Some("BrowserPane");
    assert_eq!(keys_in(&registry, "browser::HardReload", browser), ["cmd-shift-r"]);
    assert_eq!(keys_in(&registry, "browser::Stop", browser), ["cmd-."]);
    // ⌘← ⌘→ only where no field in the page has focus.
    assert_eq!(keys_in(&registry, "browser::Back", Some("BrowserPane && !PageField")), ["cmd-left"]);
    assert_eq!(keys_in(&registry, "browser::Forward", Some("BrowserPane && !PageField")), ["cmd-right"]);
    assert!(!bound_in(&registry, browser).contains_key("cmd-left"));
    assert_eq!(keys_in(&registry, "pdf::GoToPage", Some("PdfPane")), ["cmd-alt-g"]);
    assert_eq!(keys_in(&registry, "epub::GoToPage", Some("EpubPane")), ["cmd-alt-g"]);
    let epub = bound_in(&registry, Some("EpubPane"));
    for (key, id) in [
        ("cmd-f", "epub::Find"),
        ("cmd-g", "epub::FindNext"),
        ("cmd-shift-g", "epub::FindPrevious"),
        ("cmd-=", "epub::ZoomIn"),
        ("cmd--", "epub::ZoomOut"),
        ("cmd-0", "epub::ZoomReset"),
    ] {
        assert_eq!(epub.get(key), Some(&id), "{key}");
    }
    // The Books library and the reader's panels in regular mode.
    let books = bound_in(&registry, Some("BooksPane"));
    for (key, id) in [
        ("left", "books::Left"),
        ("right", "books::Right"),
        ("up", "books::Up"),
        ("down", "books::Down"),
        ("home", "books::First"),
        ("end", "books::Last"),
        ("enter", "books::Open"),
        ("space", "books::Open"),
        ("shift-enter", "books::OpenBeside"),
        ("cmd-up", "books::Parent"),
        ("cmd-f", "books::Search"),
        ("tab", "books::SwitchSide"),
        ("escape", "books::Back"),
        ("pagedown", "books::NextPage"),
    ] {
        assert_eq!(books.get(key), Some(&id), "{key}");
    }
    let drawer = bound_in(&registry, Some("EpubPane && EpubDrawer"));
    for (key, id) in [
        ("down", "epub::DrawerDown"),
        ("up", "epub::DrawerUp"),
        ("enter", "epub::DrawerOpen"),
        ("right", "epub::DrawerNextTab"),
        ("backspace", "epub::DrawerRemove"),
        ("cmd-enter", "epub::DrawerShowInNote"),
    ] {
        assert_eq!(drawer.get(key), Some(&id), "{key}");
    }
    let settings = bound_in(&registry, Some("EpubPane && EpubSettings"));
    for (key, id) in
        [("down", "epub::SettingDown"), ("left", "epub::SettingLess"), ("right", "epub::SettingMore"), ("enter", "epub::SettingPress")]
    {
        assert_eq!(settings.get(key), Some(&id), "{key}");
    }
    assert_eq!(epub.get("cmd-d"), Some(&"epub::ToggleBookmark"));
    assert_eq!(epub.get("tab"), Some(&"epub::ShowContents"));
    assert_eq!(keys_in(&registry, "epub::Start", Some("EpubPane && !EpubPanel")), ["home"]);
    assert_eq!(keys_in(&registry, "chat::Stop", Some("ChatPane")), ["cmd-."]);
    // Vim-only additions bind nothing in regular mode.
    for id in [
        "files::OpenSplitRight",
        "pdf::LinkHints",
        "pdf::VisualMode",
        "tasks::ToggleDone",
        "graph::NodeHints",
        "chat::EditQueued",
        "browser::CopyMarkdownLink",
    ] {
        let action = registry.get(id).unwrap_or_else(|| panic!("no {id}"));
        assert!(action.binds.iter().all(|b| b.layer == Layer::Vim), "{id}");
    }
}

/// A notebook's keys in regular mode (docs/code.md → Notebook keys):
/// Jupyter's letters in command mode only, never where a cell takes text,
/// and the run keys in both.
#[test]
fn a_notebooks_regular_keys_follow_jupyterlab_and_vs_code() {
    let r = registry();
    let has = |id: &str, context: Option<&str>, k: &str| assert!(keys_in(&r, id, context).contains(&keys::normalize(k)), "{id} lacks {k}");
    let command = Some("Notebook && !CodeEditor && !Input");
    let cell = Some("NotebookCell");
    for (id, k) in [
        ("notebook::EditCell", "enter"),
        ("notebook::EnterCommandMode", "escape"),
        ("notebook::SelectNext", "j"),
        ("notebook::SelectNext", "down"),
        ("notebook::SelectPrevious", "k"),
        ("notebook::ExtendDown", "shift-j"),
        ("notebook::InsertAbove", "a"),
        ("notebook::InsertBelow", "b"),
        ("notebook::DeleteCells", "d d"),
        ("notebook::UndoCells", "z"),
        ("notebook::RedoCells", "shift-z"),
        ("notebook::CutCells", "x"),
        ("notebook::CopyCells", "c"),
        ("notebook::PasteBelow", "v"),
        ("notebook::PasteAbove", "shift-v"),
        ("notebook::MoveCellsUp", "alt-up"),
        ("notebook::MoveCellsUp", "ctrl-shift-up"),
        ("notebook::MoveCellsDown", "alt-down"),
        ("notebook::MakeMarkdown", "m"),
        ("notebook::MakeCode", "y"),
        ("notebook::MakeRaw", "r"),
        ("notebook::MergeCells", "shift-m"),
        ("notebook::ToggleOutput", "o"),
        ("notebook::ToggleOutputScrolling", "shift-o"),
        ("notebook::InterruptKernel", "i i"),
        ("notebook::RestartKernel", "0 0"),
        ("notebook::RunCell", "cmd-enter"),
        ("notebook::RunCell", "ctrl-enter"),
        ("notebook::RunCellAndAdvance", "shift-enter"),
        ("notebook::RunCellAndInsert", "alt-enter"),
    ] {
        has(id, command, k);
    }
    for (id, k) in [
        ("notebook::RunCell", "cmd-enter"),
        ("notebook::RunCellAndAdvance", "shift-enter"),
        ("notebook::RunCellAndInsert", "alt-enter"),
        ("notebook::SplitCell", "ctrl-shift--"),
    ] {
        has(id, cell, k);
    }
    // No plain letter where a cell or the notebook as a whole has the keys.
    for context in [cell, Some("Notebook")] {
        let bound = bound_in(&r, context);
        for letter in ["a", "b", "x", "c", "v", "m", "y", "r", "o", "z", "j", "k", "d d", "i i", "0 0"] {
            assert!(!bound.contains_key(&keys::normalize(letter)), "{letter} bound in {context:?}");
        }
    }
}
