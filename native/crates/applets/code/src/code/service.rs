//! What every Code pane shares, as the Electron app's code host does for a
//! window (`electron/code/host.ts`, `src/code/client.ts`): the vault's
//! language servers, the open documents (two panes on one file edit one
//! document), the clipboard (a log in verification runs) and opening files
//! in the system's apps.

use super::document::CodeDocument;
use code_lsp::{Event, LanguageServers, Options, ServerInfo, Toolchain, ToolchainOptions};
use futures::StreamExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct CodeService {
    vault: PathBuf,
    languages: Option<LanguageServers>,
    /// Every open document, plain or full, by vault-relative path: one per
    /// file, shared by every editor on it.
    documents: HashMap<String, WeakEntity<CodeDocument>>,
    /// Settings → Code's list, once found.
    servers: Option<Vec<ServerInfo>>,
    finding: bool,
    /// The `codeLanguageServers` setting as last applied ([`sync`]).
    enabled: bool,
    /// Documents only a language server sees (a notebook's joined Python),
    /// by path: their owners hear the server's events for them, and when
    /// language servers are turned on or off.
    virtuals: HashMap<String, Virtual>,
}

/// A virtual document's owner ([`register_virtual`]).
#[derive(Clone)]
pub struct Virtual {
    pub on_event: std::rc::Rc<dyn Fn(Event, &mut App)>,
    /// Servers turned on (`true`: open the document again) or off.
    pub on_servers: std::rc::Rc<dyn Fn(bool, &mut App)>,
}

/// Routes a virtual document's server events (and the servers' switch) to its owner.
pub fn register_virtual(path: &str, owner: Virtual, cx: &mut App) {
    service(cx).virtuals.insert(path.to_owned(), owner);
}

pub fn unregister_virtual(path: &str, cx: &mut App) {
    if cx.has_global::<CodeService>() {
        cx.global_mut::<CodeService>().virtuals.remove(path);
    }
}

impl Global for CodeService {}

/// Copies and system opens in verification runs: written here instead of
/// the clipboard, Finder and other apps.
pub static TEST_LOG: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// Folders holding the app's own TypeScript and Pyright (`native/language-servers`,
/// whose `node_modules` the bundler installs and copies in): the packaged
/// app's `Contents/Resources/language-servers`, else, for a development build
/// run from inside the checkout, the checkout's `native/language-servers`, plus
/// `NOTOLIBRA_CODE_SERVERS`.
pub fn bundles() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::env::var("NOTOLIBRA_CODE_SERVERS")
        .ok()
        .map(|list| list.split(':').filter(|d| !d.is_empty()).map(PathBuf::from).collect())
        .unwrap_or_default();
    if let Ok(exe) = std::env::current_exe() {
        // `…/notolibra-native.app/Contents/MacOS/notolibra-native`.
        if let Some(contents) = exe.parent().and_then(Path::parent) {
            found.push(contents.join("Resources/language-servers"));
        }
        if let Some(checkout) = exe
            .ancestors()
            .map(|dir| dir.join("language-servers"))
            .find(|dir| dir.join("package.json").is_file() && dir.join("node_modules").is_dir())
        {
            found.push(checkout);
        }
    }
    found.retain(|dir| dir.join("node_modules").is_dir());
    found
}

fn service(cx: &mut App) -> &mut CodeService {
    if !cx.has_global::<CodeService>() {
        let enabled = enabled(cx);
        cx.set_global(CodeService {
            vault: PathBuf::new(),
            languages: None,
            documents: HashMap::new(),
            servers: None,
            finding: false,
            enabled,
            virtuals: HashMap::new(),
        });
    }
    cx.global_mut::<CodeService>()
}

/// Whether language servers are on (Settings → Code → Language servers; ⌥L).
pub fn enabled(cx: &App) -> bool {
    crate::appearance::settings(cx).code_language_servers
}

/// ⌥L and the status bar: language servers on or off.
pub fn toggle(cx: &mut App) {
    let on = !enabled(cx);
    if let Err(error) = crate::appearance::save("codeLanguageServers", note_model::settings::SettingValue::Bool(on), cx) {
        log::warn!("code: cannot save the language server setting: {error}");
    }
    sync(cx);
    cx.refresh_windows();
}

/// Whether suggestions open by themselves while typing (Settings → Code →
/// Suggestions as you type): the server's, or with servers off the
/// file's own words. Off, ⌃Space still opens them.
pub fn suggestions_enabled(cx: &App) -> bool {
    crate::appearance::settings(cx).code_suggestions
}

/// The language menu: suggestions as you type on or off.
pub fn toggle_suggestions(cx: &mut App) {
    let on = !suggestions_enabled(cx);
    if let Err(error) = crate::appearance::save("codeSuggestions", note_model::settings::SettingValue::Bool(on), cx) {
        log::warn!("code: cannot save the suggestions setting: {error}");
    }
    cx.refresh_windows();
}

/// The language menu, for the Code status bar and the notebook toolbar: a
/// button labelled with the server (`ty`, `Language servers off`, `ty not
/// installed`) whose menu turns language servers (⌥L) and suggestions as
/// you type on or off, and opens Settings → Code.
/// `compact`: the status bar's size; else a toolbar's.
pub fn language_menu(
    id: &'static str,
    label: String,
    trouble: bool,
    compact: bool,
    open_settings: std::rc::Rc<dyn Fn(&mut Window, &mut App)>,
    cx: &App,
) -> AnyElement {
    use ::ui::menu::{DropdownMenu as _, MenuItem};
    let c = *::ui::colors(cx);
    let (servers, suggestions) = (enabled(cx), suggestions_enabled(cx));
    ::ui::Button::new(id)
        .label(label)
        .trailing_icon("chevron-down")
        .ghost()
        .when(compact, |b| b.xsmall().text_size(px(11.5)))
        .when(!compact, |b| b.small())
        .when(trouble, |b| b.text_color(c.warning))
        .tooltip("Language servers (⌥L) and suggestions as you type")
        .dropdown_menu(move |menu, _, _| {
            let open_settings = open_settings.clone();
            menu.item(MenuItem::new("Language servers").checked(servers).on_click(|_, _, cx| toggle(cx)))
                .item(MenuItem::new("Suggestions as you type").checked(suggestions).on_click(|_, _, cx| toggle_suggestions(cx)))
                .separator()
                .item(MenuItem::new("Language server settings…").on_click(move |_, window, cx| open_settings(window, cx)))
        })
        .into_any_element()
}

/// Follows the setting (on every settings change): off stops every server
/// and clears open files' completion and problems; on starts them again for
/// the open Code files.
pub fn sync(cx: &mut App) {
    if !cx.has_global::<CodeService>() {
        return;
    }
    // Settings → Code's server choices: documents move to their new servers.
    if let Some(languages) = cx.global::<CodeService>().languages.clone() {
        languages.set_choices(code_lsp::ServerChoices::parse(&crate::appearance::settings(cx).code_servers));
    }
    let on = enabled(cx);
    let state = cx.global_mut::<CodeService>();
    if state.enabled == on {
        return;
    }
    state.enabled = on;
    let documents: Vec<Entity<CodeDocument>> = state.documents.values().filter_map(WeakEntity::upgrade).collect();
    let virtuals: Vec<Virtual> = state.virtuals.values().cloned().collect();
    if on {
        for document in documents {
            document.update(cx, |document, cx| document.attach_server(cx));
        }
        for owner in virtuals {
            (owner.on_servers)(true, cx);
        }
    } else {
        for document in documents {
            document.update(cx, |document, cx| document.detach_server(cx));
        }
        for owner in virtuals {
            (owner.on_servers)(false, cx);
        }
        let state = cx.global_mut::<CodeService>();
        state.servers = None;
        if let Some(old) = state.languages.take() {
            std::thread::spawn(move || old.dispose());
        }
    }
}

/// The language servers for `vault`, started on first use (`None` while
/// they are turned off). Opening another vault stops the old one's.
pub fn languages(vault: &Path, cx: &mut App) -> Option<LanguageServers> {
    if !service(cx).enabled {
        return None;
    }
    let current = service(cx);
    if current.vault == vault
        && let Some(languages) = &current.languages
    {
        return Some(languages.clone());
    }
    if let Some(old) = current.languages.take() {
        std::thread::spawn(move || old.dispose());
    }
    current.vault = vault.to_owned();
    // Documents stay listed (a plain one opened before any server must be
    // found by the first Code pane); lookups check the vault, and dropped
    // ones are pruned.
    current.documents.retain(|_, d| d.upgrade().is_some());
    current.servers = None;
    let (sender, mut receiver) = futures::channel::mpsc::unbounded::<Event>();
    let toolchain = Arc::new(Toolchain::new(ToolchainOptions { login_shell: true, bundles: bundles() }));
    let data =
        crate::vaults::support_dir().map_or_else(|| std::env::temp_dir().join("notolibra-code-servers"), |dir| dir.join("code-servers"));
    let options = Options::new(
        vault.to_owned(),
        data,
        toolchain,
        Arc::new(move |event| {
            let _ = sender.unbounded_send(event);
        }),
    );
    let languages = LanguageServers::new(options);
    languages.set_choices(code_lsp::ServerChoices::parse(&crate::appearance::settings(cx).code_servers));
    service(cx).languages = Some(languages.clone());
    // Events reach the documents on the UI thread.
    cx.spawn(async move |cx| {
        while let Some(event) = receiver.next().await {
            cx.update(|cx| {
                let path = match &event {
                    Event::Diagnostics { path, .. } | Event::State { path, .. } => path.clone(),
                };
                if let Some(owner) = cx.global::<CodeService>().virtuals.get(&path).cloned() {
                    (owner.on_event)(event, cx);
                    return;
                }
                let Some(document) = cx.global::<CodeService>().documents.get(&path).and_then(WeakEntity::upgrade) else { return };
                if document.read(cx).languages().is_none() {
                    return;
                }
                document.update(cx, |document, cx| match event {
                    Event::Diagnostics { version, diagnostics, .. } => document.set_problems(version, diagnostics, cx),
                    Event::State { state, .. } => document.set_server(state, cx),
                });
            });
        }
    })
    .detach();
    Some(languages)
}

/// The open document for `path` in `vault`, if any.
fn open_document(vault: &Path, path: &str, cx: &mut App) -> Option<Entity<CodeDocument>> {
    let document = service(cx).documents.get(path).and_then(WeakEntity::upgrade)?;
    (document.read(cx).vault == vault).then_some(document)
}

/// The open document for a vault file (made full if only plain editors had
/// it), or a newly opened one.
pub fn document(vault: &Path, path: &str, cx: &mut App) -> Result<Entity<CodeDocument>, String> {
    document_with(vault, path, true, cx)
}

/// [`document`] for a Code pane, with a language server only if `server`
/// (off for a tab opened from Learn, which shows no language features).
pub fn document_with(vault: &Path, path: &str, server: bool, cx: &mut App) -> Result<Entity<CodeDocument>, String> {
    // The home page's Recent.
    super::start::record_open(vault, path);
    if let Some(document) = open_document(vault, path, cx) {
        document.update(cx, |document, cx| document.make_full(server, cx));
        return Ok(document);
    }
    if !server {
        let (absolute, raw) = super::document::read(vault, path)?;
        let (owned, relative) = (vault.to_owned(), path.to_owned());
        let document = cx.new(|cx| {
            let mut document = CodeDocument::with_mode(owned, relative, absolute, raw, super::document::Mode::Plain, cx);
            document.make_full(false, cx);
            document
        });
        service(cx).documents.insert(path.to_owned(), document.downgrade());
        return Ok(document);
    }
    languages(vault, cx);
    let (absolute, raw) = super::document::read(vault, path)?;
    let (vault, relative) = (vault.to_owned(), path.to_owned());
    let document = cx.new(|cx| CodeDocument::new(vault, relative, absolute, raw, cx));
    service(cx).documents.insert(path.to_owned(), document.downgrade());
    Ok(document)
}

/// The document for a plain editor (`CodeEditor::plain`, which shows no
/// problems or completion): the open one, shared with any Code pane on the
/// file, or a new one in plain mode (no language server) until a Code pane
/// opens it too.
pub fn plain_document(vault: &Path, path: &str, cx: &mut App) -> Result<Entity<CodeDocument>, String> {
    if let Some(document) = open_document(vault, path, cx) {
        return Ok(document);
    }
    let (absolute, raw) = super::document::read(vault, path)?;
    let (owned, relative) = (vault.to_owned(), path.to_owned());
    let document = cx.new(|cx| CodeDocument::with_mode(owned, relative, absolute, raw, super::document::Mode::Plain, cx));
    service(cx).documents.insert(path.to_owned(), document.downgrade());
    Ok(document)
}

/// Saves every open code file with unsaved edits (before file operations
/// and quitting). A file whose text can't be read stays unsaved.
pub fn flush_all(cx: &mut App) -> Result<(), String> {
    let service = service(cx);
    let documents: Vec<Entity<CodeDocument>> = service.documents.values().filter_map(WeakEntity::upgrade).collect();
    let mut failed = None;
    for document in documents {
        if let Err(error) = document.update(cx, |document, cx| document.flush(cx)) {
            failed = Some(error);
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Set by the quit prompt's Don't Save: quitting leaves Code panes'
/// unsaved edits unwritten.
static DISCARD_ON_QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The names of the open code files with unsaved edits in a Code pane
/// (plain documents save themselves).
pub fn unsaved(cx: &mut App) -> Vec<String> {
    let service = service(cx);
    let documents: Vec<Entity<CodeDocument>> = service.documents.values().filter_map(WeakEntity::upgrade).collect();
    let mut names: Vec<String> = documents
        .iter()
        .map(|d| d.read(cx))
        .filter(|d| d.dirty && d.mode == super::document::Mode::Full)
        .map(|d| d.path.rsplit('/').next().unwrap_or(&d.path).to_owned())
        .collect();
    names.sort();
    names
}

/// The quit prompt's Don't Save.
pub fn discard_on_quit() {
    DISCARD_ON_QUIT.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Quitting: plain documents' pending autosaves are written; Code panes'
/// unsaved edits too, unless the quit prompt's Don't Save dropped them (a
/// quit that didn't ask, closing the window or logging out, keeps them).
pub fn save_on_quit(cx: &mut App) {
    let discard = DISCARD_ON_QUIT.load(std::sync::atomic::Ordering::SeqCst);
    let service = service(cx);
    let documents: Vec<Entity<CodeDocument>> = service.documents.values().filter_map(WeakEntity::upgrade).collect();
    for document in documents {
        if discard && document.read(cx).mode == super::document::Mode::Full {
            continue;
        }
        let _ = document.update(cx, |document, cx| document.flush(cx));
    }
}

/// Stops every language server (quitting).
pub fn dispose(cx: &mut App) {
    if let Some(languages) = cx.has_global::<CodeService>().then(|| cx.global_mut::<CodeService>().languages.take()).flatten() {
        languages.dispose();
    }
}

/// The running servers' process ids, for checks that clean up after
/// themselves.
pub fn server_pids(cx: &mut App) -> Vec<i32> {
    service(cx).languages.as_ref().map(LanguageServers::running_pids).unwrap_or_default()
}

/// Settings → Code's list of servers: `None` while they're being found (on
/// a background thread; `on_found` runs when they are).
pub fn servers(vault: &Path, cx: &mut App, on_found: impl FnOnce(&mut App) + 'static) -> Option<Vec<ServerInfo>> {
    let languages = languages(vault, cx)?;
    let state = service(cx);
    if let Some(servers) = &state.servers {
        return Some(servers.clone());
    }
    if state.finding {
        return None;
    }
    state.finding = true;
    let task = cx.background_spawn(async move { languages.servers() });
    cx.spawn(async move |cx| {
        let servers = task.await;
        let _ = cx.update(|cx| {
            let state = service(cx);
            state.finding = false;
            state.servers = Some(servers);
            on_found(cx);
        });
    })
    .detach();
    None
}

/// Copies text: to the clipboard, or to the log in verification runs.
pub fn copy(text: String, cx: &mut App) {
    if let Some(log) = TEST_LOG.lock().unwrap().as_mut() {
        log.push(format!("copy:{text}"));
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

/// The clipboard's text: in verification runs, the last text copied.
pub fn paste_text(cx: &mut App) -> Option<String> {
    if let Some(log) = TEST_LOG.lock().unwrap().as_ref() {
        return log.iter().rev().find_map(|entry| entry.strip_prefix("copy:").map(str::to_owned));
    }
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// Opens a file in the system's default app, or reveals it in Finder
/// (`reveal`, for shell scripts, which opening could run). Logged instead
/// in verification runs.
pub fn open_with_system(path: &Path, reveal: bool) {
    if let Some(log) = TEST_LOG.lock().unwrap().as_mut() {
        log.push(format!("{}:{}", if reveal { "reveal" } else { "open" }, path.display()));
        return;
    }
    let mut command = std::process::Command::new("/usr/bin/open");
    if reveal {
        command.arg("-R");
    }
    let _ = command.arg(path).spawn();
}
