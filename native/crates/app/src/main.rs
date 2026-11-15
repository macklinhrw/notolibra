//! Notolibra native prototype: a GPUI (Rust) window with a Markdown note pane
//! and a browser pane (our own Chromium, NotolibraEngine) side by side.
//!
//! Environment:
//! - `NOTOLIBRA_VAULT`: folder of Markdown notes (default: the vault opened
//!   last, remembered by `vaults`, else the bundled demo vault).
//! - `NOTOLIBRA_SUPPORT_DIR`: where the last vault is remembered and layouts
//!   are saved (default: the app's support folder; the temporary profile
//!   in verification runs).
//! - `NOTOLIBRA_URL`: the browser's first page.
//! - `NOTOLIBRA_BACKGROUND=1`: verification run. No Dock icon, no focus, the
//!   window is placed off-screen behind other windows, and Chromium keeps
//!   rendering while hidden.
//! - `NOTOLIBRA_CAPTURE=<file.png>`: after the page loads, raise a page alert
//!   (drawn by GPUI over the page), save a picture of the window and quit.
//! - With `NOTOLIBRA_CAPTURE`, `NOTOLIBRA_RESIZE_TEST=1` or `NOTOLIBRA_RESIZE_ANIMATE=1`
//!   save pictures at several window sizes or mid-resize instead.
//! - With `NOTOLIBRA_CAPTURE`, `NOTOLIBRA_MATH_TEST=<file>` paints each TeX
//!   formula in the file (one per line, `D:` for display) off-screen instead.

use app_core::app_theme;
use app_core::agent_tools;
use app_core::motion;
use app_core::board_commands;
use app_core::tool_panes;
use app_core::settings_rows;
use app_core::web_views;
use app_core::shared_prefs;
use applet_organize::task_notes;
use note_editor::message_markdown;
use app_core::attachments;
use app_core::clock;
use app_core::page_layers;
use app_core::text_models;
mod app_menus;
#[cfg(test)]
mod keymap_tests;
mod browser_import;
mod checks;
use app_core::host;
use app_core::backdrop;
use app_core::look;
// Creating and finding applet notes (artboards, libraries).
use app_core::applet_notes;
mod app_tools;
// The clipboard behind a seam test runs replace (`app_clipboard::use_test_clipboard`).
use app_core::app_clipboard;
// The Artboard applet (docs/artboard.md), hosted by note panes.
use applet_artboard::artboard;
use app_core::appearance;
use app_core::audio;
// Panics and native crashes, with the last log lines (`panics.log`).
use app_core::crash_log;
use applet_browser::ad_block;
// The browser pane's engine interface (NotolibraEngine: `engine_notolibra`).
use applet_browser::browser_engine;
use applet_browser::browser_pane;
// Browser history, bookmarks and importing from other browsers (`browser_data`).
use applet_browser::browsing;
mod capture;
mod cursor_probe;
// The Chat applet (`chat::ChatPane`; docs/native-chat.md).
use applet_chat::chat;
// The Code applet (`code::CodePane`) and the Terminal applet.
use applet_code::code;
use applet_browser::dark_mode;
mod dark_mode_check;
use applet_browser::dark_reader;
use applet_drawing::drawing;
use note_editor::editor;
use applet_browser::engine_notolibra;
mod edges_check;
mod flash_check;
mod web_pdf_check;
use applet_browser::site_styles;
mod site_styles_check;
mod player_check;
mod engine_ui_check;
#[cfg(target_os = "macos")]
mod hover_check;
#[cfg(target_os = "macos")]
mod ui_hover_check;
mod floating_check;
use applet_epub::epub;
use applet_files::explorer;
use applet_feeds::feeds;
// Opening files in the system's app, Finder, and the Reveal rows (`file_actions`).
use app_core::file_actions;
// The Vault graph applet (`graph::GraphPane`).
use applet_graph::graph;
use app_core::icons;
// Pictures on the GPU for the Artboard and Library (decoded levels, atlas residency).
use app_core::images;
use applet_chat::embeddings;
use app_core::index;
#[cfg(target_os = "macos")]
mod index_check;
mod source_dir;
use app_core::keymap;
use app_core::kind_notes;
mod launcher;
// `--learn-tools`: Learn's tool handlers run headless.
mod learn_tools_run;
// The Learn applet (docs/learn.md): lessons, skill and memory atoms, FSRS-7.
use applet_chat::learn;
// The Library applet (docs/library.md), hosted by note panes.
use applet_artboard::library;
// Artboards and libraries shown in note panes in place of the editor.
use app_core::note_applet;
use note_editor::note_pane;
use note_editor::note_suggest;
use applet_organize::organize;
use applet_browser::osr;
use applet_browser::web_view;
use applet_pdf::pdf;
use applet_piano::piano;
mod design_check;
mod design_debt;
use note_editor::properties;
use app_core::reference_index;
use applet_browser::save_page;
mod save_page_runs;
mod settings_dialog;
use applet_terminal::terminal;
use app_core::text_files;
mod tools;
use app_core::vaults;
use app_core::vim_layer;
use app_core::vim_mode;
use app_core::vim_app;
// `NOTOLIBRA_WINDOW_TEST`: resizing and zooming the window, main-thread stalls.
#[cfg(target_os = "macos")]
mod window_check;
mod workspace;
// `NOTOLIBRA_ZEN_TEST`: Zen mode (`workspace::zen`).
#[cfg(target_os = "macos")]
mod zen_check;

use gpui_kit::*;
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    window_check::watch_main_thread();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format(|buf, record| {
            use std::io::Write as _;
            // gpui's `log_err` records carry no target (its crates live
            // outside a `crates/` folder), so say where they came from.
            let line = if record.target().is_empty() {
                let (file, line) = (record.file().unwrap_or("?"), record.line().unwrap_or(0));
                format!("[{} {:<5}] {} ({file}:{line})", buf.timestamp(), record.level(), record.args())
            } else {
                format!("[{} {:<5} {}] {}", buf.timestamp(), record.level(), record.target(), record.args())
            };
            let written = writeln!(buf, "{line}");
            // Kept for a crash record (`crash_log`).
            crash_log::remember(line);
            written
        })
        .init();
    let capture_path = std::env::var_os("NOTOLIBRA_CAPTURE").map(PathBuf::from);
    // A check without capture mode would start as an ordinary, visible copy
    // of the app on the user's real vault, profile and workspace beside the
    // copy in use (October 30, 2026: a hover check run without
    // NOTOLIBRA_CAPTURE did). Every check needs it; refuse instead.
    if capture_path.is_none() {
        let tests: Vec<String> = std::env::vars_os().filter_map(|(key, _)| key.into_string().ok()).filter(|key| key.starts_with("NOTOLIBRA_") && key.ends_with("_TEST")).collect();
        if !tests.is_empty() {
            eprintln!("notolibra: {} set without NOTOLIBRA_CAPTURE=<dir/native.png>. Checks run hidden, on scratch data, only in capture mode; not starting.", tests.join(", "));
            std::process::exit(2);
        }
    }
    // Every verification run is hidden: off screen, unfocused, no Dock icon.
    let background = std::env::var_os("NOTOLIBRA_BACKGROUND").is_some() || capture_path.is_some();
    let host_options = browser_engine::HostOptions { background };

    // Verification runs get their own profile, so they can run beside a copy in use.
    // One per process, so parallel runs don't collide; stale ones are removed.
    if capture_path.is_none() {
        migrate_support_folders();
    }
    let cache_root = if capture_path.is_some() {
        remove_stale_test_dirs();
        std::env::temp_dir().join(format!("notolibra-native-test-profile-{}", std::process::id()))
    } else {
        dirs_cache_root()
    };
    // The app's support folder: the remembered vault (`vaults`) and the
    // layouts. Verification runs keep both in their profile, or in
    // `NOTOLIBRA_SUPPORT_DIR`, never in the real one.
    let support_dir = std::env::var_os("NOTOLIBRA_SUPPORT_DIR").map(PathBuf::from).unwrap_or_else(|| {
        if capture_path.is_some() { cache_root.clone() } else { cache_root.parent().unwrap_or(&cache_root).to_owned() }
    });
    vaults::set_support_dir(support_dir.clone());
    // Learn's packs: their review kinds and renderers, and their data when installed.
    crate::learn::packs::install(Some(&support_dir));
    crash_log::install(support_dir.join("panics.log"));
    // `--learn-tools <vault> <calls.jsonl>`: no window, no engine (`learn_tools_run`).
    if let Some(run) = learn_tools_run::wanted() {
        return learn_tools_run::run(run.map_err(anyhow::Error::msg)?);
    }
    // Checks that a crash is recorded (verification runs only).
    if capture_path.is_some() {
        log::info!("crash test: the log line before the crash");
        match std::env::var("NOTOLIBRA_CRASH_TEST").as_deref() {
            // SAFETY: none; a deliberate bad write.
            Ok("segv") => unsafe { std::ptr::null_mut::<u8>().add(16).write_volatile(1) },
            Ok("abort") => std::process::abort(),
            Ok("panic") => panic!("crash test"),
            // After the engine has started (it may install handlers of its own).
            Ok("segv-later") => {
                std::thread::spawn(|| {
                    while !engine_notolibra::context_ready() {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    log::info!("crash test: crashing now, after the engine started");
                    // SAFETY: none; a deliberate bad write.
                    unsafe { std::ptr::null_mut::<u8>().add(16).write_volatile(1) }
                });
            }
            _ => {}
        }
    }
    let vault_test = capture_path.as_ref().and_then(|_| std::env::var("NOTOLIBRA_VAULT_TEST").ok());
    // Why the remembered vault didn't open, to show once the window is up.
    let mut launch_message = None;
    let vault = std::env::var_os("NOTOLIBRA_VAULT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // Editor verification runs get an empty vault of their own, so no
            // note opens over the test text and nothing real is ever saved.
            if std::env::var_os("NOTOLIBRA_EDITOR_TEST").is_some() {
                let dir = std::env::temp_dir().join(format!("notolibra-editor-test-{}", std::process::id()));
                let _ = std::fs::create_dir_all(&dir);
                // The note under test, so the pane opens exactly that text.
                let file = std::env::var("NOTOLIBRA_EDITOR_FILE").ok().map(PathBuf::from);
                let text = file
                    .as_ref()
                    .and_then(|file| std::fs::read_to_string(file).ok())
                    .unwrap_or_else(|| capture::EDITOR_TEST_NOTE.to_owned());
                let name = file
                    .as_ref()
                    .and_then(|file| file.file_name())
                    .map(|name| name.to_os_string())
                    .unwrap_or_else(|| "Test note.md".into());
                let _ = std::fs::write(dir.join(name), text);
                // The test note links here, so `[[w` has a match.
                if file.is_none() {
                    let _ = std::fs::write(dir.join("Wiki link.md"), "A linked note.\n");
                }
                dir
            } else if std::env::var_os("NOTOLIBRA_EXPLORER_TEST").is_some() {
                // The explorer check works on a scratch copy of its fixture.
                checks::explorer::test::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_PANES_TEST").is_some() {
                // So does the pane workspace's.
                workspace::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_SUGGEST_TEST").is_some() {
                // Note suggestions' (a unique note, tagged and linked notes; `checks::note_suggest`).
                checks::note_suggest::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_LAUNCHER_TEST").is_some() {
                // And the launcher's (templates and creation settings).
                workspace::launcher_check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_TOOLS_TEST").is_some() {
                // And the navigation tools' (a generated vault; `tools::check`).
                checks::tools::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_INDEX_TEST").is_some() {
                // The vault index's (links and live updates; `index_check`).
                index_check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_EPUB_TEST").is_some() {
                // And the reader's (a generated book, a books folder).
                checks::epub::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_PDF_TEST").is_some() {
                // And the PDF pane's (the Electron fixture, a linked copy).
                checks::pdf::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_CODE_TEST").is_some() {
                // The Code applet's (code files in several languages).
                checks::code::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_CHAT_TEST").is_some() {
                // The Chat applet's (a scratch vault, a scratch chat store, the fake Codex).
                checks::chat::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_TERMINAL_TEST").is_some() {
                // The Terminal applet's: shells start in this folder.
                checks::terminal::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_GRAPH_TEST").is_some() {
                // The Vault graph's (its fixture, or a generated vault; `graph::check`).
                checks::graph::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_DRAWING_TEST").is_some() {
                // The Drawing applet's (its fixture and generated drawings; `drawing::check`).
                checks::drawing::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_FEEDS_TEST").is_some() {
                // The Feeds applet's (an empty vault; feeds from a local server).
                checks::feeds::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_LEARN_TEST").is_some() {
                // The Learn applet's (an empty vault).
                checks::learn::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_PIANO_TEST").is_some() {
                // The Piano applet's (an empty vault; a virtual MIDI keyboard).
                checks::piano::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_SCORE_TEST").is_some() {
                // The Score applet's and live score embeds' (a note with a score).
                checks::score::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_DESIGN_TEST").is_some() {
                // The Design system gallery's (an empty vault).
                design_check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_AGENT_TOOLS_TEST").is_some() {
                // The app tools' (linked notes, a bookmark note).
                app_tools::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_ORGANIZE_TEST").is_some() {
                // The Organize applets' (task notes dated around today).
                checks::organize::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_BROWSING_TEST").is_some() {
                // History, bookmarks and importing (local pages, a synthetic Zen profile).
                checks::browsing::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_COOKIE_IMPORT_TEST").is_some() {
                // Importing sign-in state (a local site, a synthetic Zen profile).
                checks::browsing::cookie_check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_ARTBOARD_TEST").is_some() {
                // The Artboard's (procedural images; `artboard::check`).
                checks::artboard::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_LIBRARY_TEST").is_some() {
                // The Library's (procedural images, a synthetic Eagle library; `library::check`).
                checks::library::check::scratch_vault()
            } else if std::env::var_os("NOTOLIBRA_RIBBON_TEST").is_some() {
                // The ribbon's (a flow-map settings file, a due task).
                workspace::ribbon::check::scratch_vault()
            } else if let Some(step) = &vault_test {
                // The vault check's first vault, or (`restore`) the one its
                // last run remembered in `NOTOLIBRA_SUPPORT_DIR`.
                if step == "restore" {
                    let (vault, message) = vaults::at_launch(&support_dir, default_vault);
                    launch_message = message;
                    vault
                } else {
                    workspace::vault_check::scratch_vaults().0
                }
            } else if capture_path.is_some() {
                // Any other verification run works on a scratch copy of the
                // demo vault, never the folder it was started from or the
                // demo vault itself.
                capture_scratch_vault()
            } else {
                let (vault, message) = vaults::at_launch(&support_dir, default_vault);
                launch_message = message;
                vault
            }
        });
    let url = std::env::var("NOTOLIBRA_URL").unwrap_or_else(|_| {
        if capture_path.is_some() && std::env::var_os("NOTOLIBRA_DARK_TEST").is_some() {
            // The dark-mode check's first page: a light page from a file.
            dark_mode_check::first_page()
        } else if capture_path.is_some() && std::env::var_os("NOTOLIBRA_FLASH_TEST").is_some() {
            // The flash check's first page, from its own server.
            flash_check::first_page()
        } else if capture_path.is_some() {
            // Checks keep the page their pictures and coordinates expect.
            "https://en.wikipedia.org/wiki/Zettelkasten".to_string()
        } else {
            // Empty: new pages open the home page (Settings → Web pages).
            String::new()
        }
    });
    // Filter lists are shared by every run; site exceptions belong to the profile.
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    // The ad-block check adds a rule for its test page.
    let test_rules = (capture_path.is_some()
        && std::env::var_os("NOTOLIBRA_ADBLOCK_TEST").is_some())
    .then(|| capture::ADBLOCK_TEST_FILTERS.to_owned());
    // `NOTOLIBRA_AD_BLOCK=off` and `NOTOLIBRA_DARK_READER=off` leave either
    // out of a run, to tell whether one breaks a page.
    let off = |name: &str| std::env::var(name).as_deref() == Ok("off");
    if !off("NOTOLIBRA_AD_BLOCK") {
        ad_block::start(
            home.join("Library/Caches/Notolibra/filter-lists"),
            &support_dir,
            test_rules,
        );
    }
    // Dark mode for web pages: app-wide settings beside `vault.json`.
    if !off("NOTOLIBRA_DARK_READER") {
        dark_mode::start(&support_dir);
    }

    // The whole Lucide icon set (about 1 MB), not just gpui-kit's defaults:
    // the browser toolbar's shield icons aren't among those.
    // (`icons::Assets` draws them at the Electron app's stroke width.)
    // The window check's restored session: written, then the next run opens it.
    #[cfg(target_os = "macos")]
    if std::env::var("NOTOLIBRA_WINDOW_TEST").as_deref() == Ok("session")
        && let Some(dir) = std::env::var_os("NOTOLIBRA_LAYOUT_DIR")
    {
        let file = window_check::write_session(&vault, std::path::Path::new(&dir))?;
        log::info!("window: session written to {}", file.display());
        return Ok(());
    }
    // Vault indexes opened before the browser engine has started wait for
    // it (`vault_index::hold`).
    vault_index::hold();
    let app = gpui_kit::application().with_assets(icons::Assets);
    app.run(move |cx| {
        gpui_kit::init(cx);
        // The vault's theme and note typography (`.second-brain/settings.md`).
        app_menus::register_actions(cx);
        host::set_menu_installer(app_menus::install_menus, cx);
        // Search by meaning follows its setting.
        appearance::set_follower(follow_settings);
        appearance::init(&vault, cx);
        // What the applets ask of the app: agent strips, live web pages.
        host::set_agent_strip(app_tools::agent_control::strip, cx);
        web_views::set_factory(web_view::open_page, cx);
        chat::workspace_api::set_book_reader(app_tools::readers::book_place);
        agent_tools::set_catalogue(app_tools::catalogue);
        web_views::set_live_site_icons(browsing::live_site_icon);
        agent_tools::set_session_tools(app_tools::session_tools);
        // The applets that show notes in place of the editor (`note_applet`).
        // (Each also registers its record format, new note and keys.)
        applet_artboard::init(cx);
        note_applet::register("drawing", drawing::DrawingView::new, cx);
        // Pages take the theme's colours, and follow its changes.
        dark_mode::sync_colors(cx);
        cx.observe_global::<appearance::Appearance>(|cx| dark_mode::sync_colors(cx)).detach();
        // The Code applet's language servers follow their setting.
        cx.observe_global::<appearance::Appearance>(code::service::sync).detach();
        // Notebooks merge by cell.
        code::init();
        // New tabs' Applets launcher and note creation's shared state.
        launcher::init(cx);
        // Search, the ⌘K palette, Bookmarks, Recent, Activity, Outline, Calendar.
        tools::init(cx);
        // History, bookmarks and imports: `<support>/browser-data.sqlite`.
        browsing::init(&support_dir, cx);
        // Tasks, Schedule, Pomodoro and Timer: their state and scheduler for the vault.
        organize::init(cx);
        feeds::store::init(cx);
        editor::init(cx);
        drawing::init(cx);
        chat::init(cx);
        // Every key, from the shortcut registry (`keymap`), once every
        // module's actions exist; it installs the menus again, since AppKit
        // takes each item's shortcut from the keymap as the menus are set
        // (View → Zen Mode's ⌃⌘Z).
        keymap::init(cx);
        vim_mode::init(cx);
        if background {
            cx.set_activation_policy(ActivationPolicy::Accessory);
        }
        // The browser engine's work runs on gpui's main thread (`browser_engine`).
        // Its profile is `<support>/engine` (a verification run's: inside its
        // temporary profile).
        let engine_root = if capture_path.is_some() { cache_root.join("engine") } else { cache_root.clone() };
        // Without the engine (no NotolibraEngine.framework) the app still
        // runs; browser panes stay empty.
        if let Err(error) = browser_engine::initialize(host_options, &engine_root, cx) {
            log::error!("browser engine: {error:#}");
        }
        // `NOTOLIBRA_IMPORT_ZEN=1`: Zen's cookies and site data, once (browsing::import).
        browsing::import::import_at_launch(host_options.background || capture_path.is_some());
        vault_index::release();
        // Code files save (unless the quit prompt's Don't Save dropped
        // their edits), and language servers stop, when the app quits.
        cx.on_app_quit(|cx| {
            code::service::save_on_quit(cx);
            code::service::dispose(cx);
            // Visits waiting to be written.
            browsing::flush();
            async {}
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1400.), px(860.)),
                cx,
            ))),
            focus: !background,
            // The tab rows share the titlebar, as the Electron app's
            // `titleBarStyle: 'hiddenInset'` window does (`workspace`'s ribbon
            // and header insets make room for the controls).
            titlebar: Some(TitlebarOptions {
                title: Some("Notolibra (native prototype)".into()),
                appears_transparent: std::env::var_os("NOTOLIBRA_OPAQUE_TITLEBAR").is_none(),
                traffic_light_position: Some(point(px(workspace::TRAFFIC_LIGHTS.0), px(workspace::TRAFFIC_LIGHTS.1))),
            }),
            // Tabs in the titlebar take their own presses; only its empty
            // space moves the window (`workspace::render::titlebar_press`).
            app_owns_titlebar_drag: std::env::var_os("NOTOLIBRA_OPAQUE_TITLEBAR").is_none(),
            // An inactive window draws at most 30 frames a second; the pane
            // checks' hidden window is never active, and they measure every
            // frame of their motion (`workspace::check`).
            inactive_frame_interval: if std::env::var_os("NOTOLIBRA_PANES_TEST").is_some() || std::env::var_os("NOTOLIBRA_GRAPH_TEST").is_some() || std::env::var_os("NOTOLIBRA_DRAWING_TEST").is_some()
                || std::env::var_os("NOTOLIBRA_ARTBOARD_TEST").is_some()
                || std::env::var_os("NOTOLIBRA_LIBRARY_TEST").is_some()
            {
                None
            } else {
                WindowOptions::default().inactive_frame_interval
            },
            ..Default::default()
        };
        // Tabs, groups and splits (`workspace`). Each vault's layout is saved
        // under the profile: verification runs keep theirs in the temporary
        // one (or `NOTOLIBRA_LAYOUT_DIR`), never beside a real layout.
        let layout_dir = std::env::var_os("NOTOLIBRA_LAYOUT_DIR").map(PathBuf::from).unwrap_or_else(|| support_dir.join("workspaces"));
        let (window, workspace) = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| workspace::PaneWorkspace::new(vault.clone(), &layout_dir, &url, window, cx))
        })
        .expect("open the main window");
        if let Some(message) = launch_message.take() {
            workspace.update(cx, |workspace, cx| workspace.show_status(message, cx));
        }
        // File → Open Vault… and Settings' Change… button. Deferred: the
        // action can arrive while the window is being updated.
        let vault_workspace = workspace.downgrade();
        cx.on_action(move |_: &appearance::OpenVault, cx| {
            let workspace = vault_workspace.clone();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    if let Some(workspace) = workspace.upgrade() {
                        workspace.update(cx, |workspace, cx| workspace.choose_vault(window, cx));
                    }
                });
            });
        });
        // ⌃⌥Q, ⌃⌥E and ⌃1–⌃9 when the window's dispatch doesn't reach the
        // workspace (focus on a view it no longer draws; `workspace::spaces`).
        workspace::install_workspace_keys(workspace.downgrade(), window.into(), cx);
        // View → Zen Mode when the window's own dispatch doesn't reach the
        // workspace (focus outside it, or no key window).
        let zen_workspace = workspace.downgrade();
        cx.on_action(move |_: &workspace::ToggleZenMode, cx| {
            let workspace = zen_workspace.clone();
            cx.defer(move |cx| {
                if let Some(workspace) = workspace.upgrade() {
                    workspace.update(cx, |workspace, cx| workspace.set_zen_mode(!workspace.zen_mode(), cx));
                }
            });
        });
        if background {
            let _ = window.update(cx, |_, window, _| capture::move_offscreen(window));
        }
        if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_MATH_TEST").is_some()
        {
            // Math rendering check: see capture::math_test.
            let workspace_window = window.into();
            cx.spawn(async move |cx| {
                capture::math_test(workspace_window, path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_EXPLORER_TEST").is_some()
        {
            // File explorer check: see explorer::test.
            let (notes, files) = (workspace.read(cx).first_note().expect("a note pane"), workspace.read(cx).first_files().expect("a Files pane"));
            let panes = workspace.clone();
            cx.spawn(async move |cx| {
                checks::explorer::test::run(notes, files, panes, window.into(), &path, cx).await;
                let _ = std::fs::remove_dir_all(checks::explorer::test::scratch_dir());
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_EDITOR_TEST").is_some()
        {
            let notes = workspace.read(cx).first_note().expect("a note pane");
            let browser = workspace.read(cx).first_browser();
            cx.spawn(async move |cx| {
                if std::env::var_os("NOTOLIBRA_PROPERTIES_TEST").is_some() {
                    capture::properties_test(notes, window, &path, cx).await;
                } else if std::env::var_os("NOTOLIBRA_SETTINGS_TEST").is_some() {
                    capture::settings_test(notes, browser, window, &path, cx).await;
                } else if std::env::var_os("NOTOLIBRA_THEME_TEST").is_some() {
                    capture::theme_test(notes, window, &path, cx).await;
                } else if std::env::var_os("NOTOLIBRA_MENTIONS_TEST").is_some() {
                    capture::mentions_test(notes, window, &path, cx).await;
                } else if std::env::var_os("NOTOLIBRA_EDITOR_LATENCY").is_some() {
                    capture::editor_latency(notes, window, &path, cx).await;
                } else {
                    let editor = cx.update(|cx| notes.read(cx).editor());
                    capture::editor_test(editor, window, &path, cx).await;
                }
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && vault_test.is_some()
        {
            // Vault switching checks: see workspace::vault_check.
            cx.spawn(async move |cx| {
                workspace::vault_check::run(workspace, window, &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_AUDIO_TEST").is_some()
        {
            // The audio control system: see workspace::audio_check.
            cx.spawn(async move |cx| {
                workspace::audio_check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_PDF_TEST").is_some()
        {
            // The PDF pane: see pdf::check.
            cx.spawn(async move |cx| {
                checks::pdf::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if capture_path.is_some() && std::env::var_os("NOTOLIBRA_FLOATING_TEST").is_some() {
            // Floating surfaces' material: see floating_check.
            cx.spawn(async move |cx| {
                floating_check::run(workspace, window.into(), cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if capture_path.is_some() && std::env::var_os("NOTOLIBRA_UI_HOVER_TEST").is_some() {
            // Hovering the interface: see ui_hover_check.
            cx.spawn(async move |cx| {
                ui_hover_check::run(workspace, window.into(), cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_CODE_TEST").is_some()
        {
            // The Code applet: see code::check.
            cx.spawn(async move |cx| {
                checks::code::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_CHAT_TEST").is_some()
        {
            // The Chat applet: see chat::check.
            cx.spawn(async move |cx| {
                checks::chat::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_TERMINAL_TEST").is_some()
        {
            // The Terminal applet: see terminal::check.
            cx.spawn(async move |cx| {
                checks::terminal::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_DRAWING_TEST").is_some()
        {
            // The Drawing applet: see drawing::check.
            cx.spawn(async move |cx| {
                checks::drawing::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_GRAPH_TEST").is_some()
        {
            // The Vault graph: see graph::check.
            cx.spawn(async move |cx| {
                checks::graph::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_FEEDS_TEST").is_some()
        {
            // The Feeds applet: see feeds::check.
            cx.spawn(async move |cx| {
                checks::feeds::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_DESIGN_TEST").is_some()
        {
            // The Design system gallery: see design_check.
            cx.spawn(async move |cx| {
                design_check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if std::env::var_os("NOTOLIBRA_CURSOR_PROBE").is_some() {
            // Where gpui would show a resize cursor: see cursor_probe.
            let window: AnyWindowHandle = window.into();
            let _ = &workspace;
            cx.spawn(async move |cx| {
                cursor_probe::run(window, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_LEARN_PERF").is_some()
        {
            // A lesson's responsiveness in Learn: see learn::perf.
            cx.spawn(async move |cx| {
                checks::learn::perf::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_LEARN_TEST").is_some()
        {
            // The Learn applet: see learn::check.
            cx.spawn(async move |cx| {
                checks::learn::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_SCORE_TEST").is_some()
        {
            // The Score applet and live score embeds: see score::check.
            cx.spawn(async move |cx| {
                checks::score::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_PIANO_TEST").is_some()
        {
            // The Piano applet: see piano::check.
            cx.spawn(async move |cx| {
                checks::piano::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_AGENT_TOOLS_TEST").is_some()
        {
            // The app tools and the Agent tools screen: see app_tools::check.
            cx.spawn(async move |cx| {
                app_tools::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_ORGANIZE_TEST").is_some()
        {
            // The Organize applets: see organize::check.
            cx.spawn(async move |cx| {
                checks::organize::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_BROWSING_TEST").is_some()
        {
            // History, bookmarks and importing: see browsing::check.
            cx.spawn(async move |cx| {
                checks::browsing::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_COOKIE_IMPORT_TEST").is_some()
        {
            // Cookies and local storage from Zen: see browsing::cookie_check.
            cx.spawn(async move |cx| {
                checks::browsing::cookie_check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_RIBBON_TEST").is_some()
        {
            // The ribbon and Settings → Ribbon: see workspace::ribbon::check.
            cx.spawn(async move |cx| {
                workspace::ribbon::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_SUGGEST_TEST").is_some()
        {
            // Note suggestions: see checks::note_suggest.
            cx.spawn(async move |cx| {
                checks::note_suggest::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_LAUNCHER_TEST").is_some()
        {
            // The launcher and note creation: see workspace::launcher_check.
            cx.spawn(async move |cx| {
                workspace::launcher_check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_INDEX_TEST").is_some()
        {
            // The vault index: see index_check.
            cx.spawn(async move |cx| {
                index_check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_TOOLS_TEST").is_some()
        {
            // The navigation tools: see tools::check.
            cx.spawn(async move |cx| {
                checks::tools::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_EPUB_TEST").is_some()
        {
            // The EPUB reader: see epub::check.
            cx.spawn(async move |cx| {
                checks::epub::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && std::env::var_os("NOTOLIBRA_PANES_TEST").is_some()
        {
            // Pane workspace checks: see workspace::check.
            cx.spawn(async move |cx| {
                workspace::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone()
            && cfg!(target_os = "macos")
            && std::env::var_os("NOTOLIBRA_ZEN_TEST").is_some()
        {
            // Zen mode: see zen_check.
            #[cfg(target_os = "macos")]
            cx.spawn(async move |cx| {
                zen_check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
            #[cfg(not(target_os = "macos"))]
            let _ = path;
        } else if let Some(path) = capture_path.clone()
            && cfg!(target_os = "macos")
            && std::env::var_os("NOTOLIBRA_ARTBOARD_TEST").is_some()
        {
            // The Artboard: see artboard::check.
            #[cfg(target_os = "macos")]
            cx.spawn(async move |cx| {
                checks::artboard::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
            #[cfg(not(target_os = "macos"))]
            let _ = path;
        } else if let Some(path) = capture_path.clone()
            && cfg!(target_os = "macos")
            && std::env::var_os("NOTOLIBRA_LIBRARY_TEST").is_some()
        {
            // The Library: see library::check.
            #[cfg(target_os = "macos")]
            cx.spawn(async move |cx| {
                checks::library::check::run(workspace, window.into(), &path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
            #[cfg(not(target_os = "macos"))]
            let _ = path;
        } else if let Some(path) = capture_path.clone()
            && cfg!(target_os = "macos")
            && std::env::var_os("NOTOLIBRA_IMAGES_TEST").is_some()
        {
            // The image painter: see checks::images.
            #[cfg(target_os = "macos")]
            cx.spawn(async move |cx| {
                checks::images::run(&path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
            #[cfg(not(target_os = "macos"))]
            let _ = path;
        } else if capture_path.is_some()
            && cfg!(target_os = "macos")
            && std::env::var_os("NOTOLIBRA_WINDOW_TEST").is_some()
        {
            // Resizing and zooming the window: see window_check.
            #[cfg(target_os = "macos")]
            cx.spawn(async move |cx| {
                window_check::run(workspace, window.into(), cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(path) = capture_path.clone() {
            let browser = workspace.read(cx).first_browser().expect("a browser pane");
            cx.spawn(async move |cx| {
                capture::after_page_load(browser, window, path, cx).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        }
        // Closing the app's window quits; a window never shown (an agent's view) closing doesn't.
        cx.on_window_closed(|cx, window| {
            if !crate::learn::explainer::agent::closed_hidden(window, cx) {
                cx.quit();
            }
        })
        .detach();
    });
    Ok(())
}

/// A scratch copy of the demo vault for a verification run (its notes, not
/// its subfolders' attachments beyond the first level), under the temporary
/// folder; empty apart from a welcome note when there's no demo vault.
fn capture_scratch_vault() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("notolibra-capture-vault-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let demo = default_vault();
    let mut copied = false;
    if demo.ends_with("demo-vault")
        && let Ok(entries) = std::fs::read_dir(&demo)
    {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_file()) && std::fs::copy(entry.path(), dir.join(entry.file_name())).is_ok() {
                copied = true;
            }
        }
    }
    if !copied {
        let _ = std::fs::write(dir.join("Welcome.md"), "# Welcome\n");
    }
    dir
}

fn default_vault() -> PathBuf {
    // The demo vault next to the workspace (native/demo-vault), found from the executable or cwd.
    let candidates = [
        std::env::current_dir()
            .ok()
            .map(|dir| dir.join("demo-vault")),
        std::env::current_exe().ok().and_then(|exe| {
            exe.ancestors()
                .find(|dir| dir.join("demo-vault").is_dir())
                .map(|dir| dir.join("demo-vault"))
        }),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|dir| dir.is_dir())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Removes test profiles and vaults left by verification runs that have
/// exited (`notolibra-native-test-profile-<pid>`, `notolibra-editor-test-<pid>`,
/// `notolibra-explorer-test-<pid>`).
fn remove_stale_test_dirs() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let pid = ["notolibra-native-test-profile-", "notolibra-editor-test-", "notolibra-explorer-test-", "notolibra-panes-test-", "notolibra-vault-test-", "notolibra-dark-test-", "notolibra-launcher-test-", "notolibra-epub-test-", "notolibra-pdf-test-", "notolibra-tools-test-", "notolibra-code-test-", "notolibra-terminal-test-", "notolibra-graph-test-", "notolibra-capture-vault-", "notolibra-browsing-test-", "notolibra-import-home-", "notolibra-web-pdf-"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .and_then(|pid| pid.parse::<i32>().ok());
        // SAFETY: signal 0 only checks that the process exists.
        if let Some(pid) = pid
            && unsafe { libc::kill(pid, 0) } != 0
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn dirs_cache_root() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    // The browser engine's profile. (CEF's, until October 18, 2026, was
    // `…/cef` beside it; it is left as it was.)
    home.join("Library/Application Support/Notolibra/engine")
}

/// The support and cache folders were named "Notolibra Native Prototype"
/// until the public release: each moves once to its new name, before
/// anything opens it. A failed move leaves the old folder (and a fresh
/// profile) and logs why.
fn migrate_support_folders() {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return };
    for parent in ["Library/Application Support", "Library/Caches"] {
        let (old, new) = (home.join(parent).join("Notolibra Native Prototype"), home.join(parent).join("Notolibra"));
        if old.is_dir() && !new.exists() {
            match std::fs::rename(&old, &new) {
                Ok(()) => log::info!("moved {} to {}", old.display(), new.display()),
                Err(error) => log::warn!("couldn't move {} to {}: {error}", old.display(), new.display()),
            }
        }
    }
}

/// What follows the settings as they're applied: search by meaning, and
/// what plays scores.
fn follow_settings(cx: &App) {
    embeddings::sync(cx);
    workspace::score_host::follow_settings(cx);
}
