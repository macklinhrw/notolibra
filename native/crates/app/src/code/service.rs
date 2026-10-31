//! What every Code pane shares, as the Electron app's code host does for a
//! window (`electron/code/host.ts`, `src/code/client.ts`): the vault's
//! language servers, the open documents (two panes on one file edit one
//! document), the clipboard (a log in verification runs) and opening files
//! in the system's apps.

use super::document::CodeDocument;
use code_lsp::{Event, LanguageServers, Options, ServerInfo, Toolchain, ToolchainOptions};
use futures::StreamExt as _;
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
}

impl Global for CodeService {}

/// Copies and system opens in verification runs: written here instead of
/// the clipboard, Finder and other apps.
pub static TEST_LOG: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// Folders holding the Electron app's bundled TypeScript and Pyright: an
/// installed Second Brain, this checkout's `node_modules` (development
/// builds run from inside it), and `NOTOLIBRA_CODE_SERVERS`.
pub fn bundles() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::env::var("NOTOLIBRA_CODE_SERVERS").ok().map(|list| list.split(':').filter(|d| !d.is_empty()).map(PathBuf::from).collect()).unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    for app in [PathBuf::from("/Applications/Second Brain.app"), home.join("Applications/Second Brain.app")] {
        found.push(app.join("Contents/Resources/app.asar.unpacked"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(checkout) = exe.ancestors().find(|dir| dir.join("node_modules/pyright/langserver.index.js").is_file())
    {
        found.push(checkout.to_owned());
    }
    found.retain(|dir| dir.join("node_modules").is_dir());
    found
}

fn service(cx: &mut App) -> &mut CodeService {
    if !cx.has_global::<CodeService>() {
        cx.set_global(CodeService { vault: PathBuf::new(), languages: None, documents: HashMap::new(), servers: None, finding: false });
    }
    cx.global_mut::<CodeService>()
}

/// The language servers for `vault`, started on first use. Opening another
/// vault stops the old one's.
pub fn languages(vault: &Path, cx: &mut App) -> Option<LanguageServers> {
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
    let data = crate::vaults::support_dir().map_or_else(|| std::env::temp_dir().join("notolibra-code-servers"), |dir| dir.join("code-servers"));
    let options = Options::new(vault.to_owned(), data, toolchain, Arc::new(move |event| {
        let _ = sender.unbounded_send(event);
    }));
    let languages = LanguageServers::new(options);
    service(cx).languages = Some(languages.clone());
    // Events reach the documents on the UI thread.
    cx.spawn(async move |cx| {
        while let Some(event) = receiver.next().await {
            cx.update(|cx| {
                let path = match &event {
                    Event::Diagnostics { path, .. } | Event::State { path, .. } => path.clone(),
                };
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
    languages(vault, cx);
    if let Some(document) = open_document(vault, path, cx) {
        document.update(cx, |document, cx| document.make_full(cx));
        return Ok(document);
    }
    let (absolute, raw) = super::document::read(vault, path)?;
    let (vault, relative) = (vault.to_owned(), path.to_owned());
    let document = cx.new(|cx| CodeDocument::new(vault, relative, absolute, raw, cx));
    service(cx).documents.insert(path.to_owned(), document.downgrade());
    Ok(document)
}

/// The document for a plain editor (`CodeEditor::plain`, which shows no
/// colours, problems or completion): the open one, shared with any Code
/// pane on the file, or a new one in plain mode (no language server, no
/// colours) until a Code pane opens it too.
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

