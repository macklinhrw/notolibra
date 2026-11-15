//! Search by meaning: the open vault's embeddings (`vault_embed`; docs/
//! vault-embeddings.md), running while Settings → Search → "Search by
//! meaning" (`searchByMeaning`) is on and its model is on this Mac.
//!
//! - **The model** is downloaded once per Mac into the support folder's
//!   `models/` ([`download`]), about 300 MB; nothing is sent anywhere after.
//! - **The vectors** live in the vault (`.second-brain/embeddings/`), kept
//!   current by the service as notes change, so another Mac opening the
//!   vault (or this one after a reinstall) embeds only what changed.
//! - **Starting** loads the model off the UI thread; [`get`] answers `None`
//!   until it is ready, and searches simply go without meaning until then.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use embed::Model;
use gpui_kit::App;
use vault_embed::VaultEmbeddings;

/// The model the app uses.
pub const MODEL: Model = Model::EmbeddingGemma2;

/// Where downloaded models live: the support folder's `models/`, or
/// `NOTOLIBRA_MODELS_DIR` (hidden checks, whose support folder is new).
pub fn models_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NOTOLIBRA_MODELS_DIR") {
        return Some(PathBuf::from(dir));
    }
    crate::vaults::support_dir().map(|dir| dir.join("models"))
}

/// The model's file, if it is on this Mac.
pub fn model_file(model: Model) -> Option<PathBuf> {
    let path = models_dir()?.join(model.file());
    path.is_file().then_some(path)
}

enum Slot {
    Starting,
    Ready(VaultEmbeddings),
    Failed(String),
}

/// The vault whose embeddings run, and their state.
static SLOT: Mutex<Option<(PathBuf, Slot)>> = Mutex::new(None);

/// The open vault's embeddings, when they are running.
pub fn get(root: &Path) -> Option<VaultEmbeddings> {
    let key = vault_index::canonical(root);
    match SLOT.lock().unwrap().as_ref() {
        Some((at, Slot::Ready(e))) if *at == key => Some(e.clone()),
        _ => None,
    }
}

/// What the settings row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    /// On, but the model isn't on this Mac.
    NoModel,
    Starting,
    Running(vault_embed::Status),
    Failed(String),
}

pub fn state(cx: &App) -> State {
    if !crate::appearance::settings(cx).search_by_meaning {
        return State::Off;
    }
    let Some(root) = crate::appearance::vault(cx) else { return State::Off };
    let key = vault_index::canonical(root);
    match SLOT.lock().unwrap().as_ref() {
        Some((at, slot)) if *at == key => match slot {
            Slot::Starting => State::Starting,
            Slot::Ready(e) => State::Running(e.status()),
            Slot::Failed(error) => State::Failed(error.clone()),
        },
        _ if model_file(MODEL).is_none() => State::NoModel,
        _ => State::Starting,
    }
}

/// Starts or stops the embeddings to match the open vault and its setting:
/// called when settings apply (vault opened or switched, a setting saved).
pub fn sync(cx: &App) {
    let wanted = crate::appearance::settings(cx).search_by_meaning;
    let root = crate::appearance::vault(cx).map(Path::to_owned);
    let mut slot = SLOT.lock().unwrap();
    let key = root.as_deref().map(vault_index::canonical);
    let running = slot.as_ref().map(|(at, _)| at.clone());
    if wanted && key.is_some() && running == key {
        return;
    }
    // Another vault, or turned off: stop what runs.
    if let Some((_, Slot::Ready(e))) = slot.take() {
        e.shutdown();
    }
    let (Some(root), Some(key), true) = (root, key, wanted) else { return };
    let Some(model_path) = model_file(MODEL) else { return };
    *slot = Some((key.clone(), Slot::Starting));
    drop(slot);
    std::thread::Builder::new()
        .name("vault-embed-start".into())
        .spawn(move || {
            let index = crate::index::of(&root);
            let result = VaultEmbeddings::start(&index, MODEL, &model_path, vault_embed::Options::default());
            let mut slot = SLOT.lock().unwrap();
            // Still wanted for this vault?
            if !matches!(slot.as_ref(), Some((at, Slot::Starting)) if *at == key) {
                if let Ok(e) = result {
                    e.shutdown();
                }
                return;
            }
            *slot = Some((
                key,
                match result {
                    Ok(e) => {
                        log::info!("embeddings: running for {} with {}", root.display(), MODEL.id());
                        Slot::Ready(e)
                    }
                    Err(error) => {
                        log::warn!("embeddings: {error}");
                        Slot::Failed(error)
                    }
                },
            ));
        })
        .expect("embeddings thread");
}

/// Downloads `model` into [`models_dir`], reporting bytes received and the
/// total as it goes. The file appears only when complete and checked.
pub fn download(model: Model, progress: impl Fn(u64, u64)) -> Result<PathBuf, String> {
    use std::io::{Read, Write};
    let dir = models_dir().ok_or("no support folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(model.file());
    let partial = dir.join(format!("{}.part", model.file()));
    let response =
        ureq::get(model.url()).header("User-Agent", "Notolibra").call().map_err(|e| format!("Couldn't download the model: {e}"))?;
    let total = response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0u64);
    let mut body = response.into_body();
    let mut reader = body.with_config().limit(4 << 30).reader();
    let mut file = std::fs::File::create(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    let mut buffer = vec![0u8; 1 << 20];
    let mut received = 0u64;
    loop {
        let n = reader.read(&mut buffer).map_err(|e| format!("The download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| format!("{}: {e}", partial.display()))?;
        received += n as u64;
        progress(received, total);
    }
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    let mut magic = [0u8; 4];
    std::fs::File::open(&partial).and_then(|mut f| f.read_exact(&mut magic)).map_err(|e| e.to_string())?;
    if &magic != b"GGUF" || (total > 0 && received != total) {
        let _ = std::fs::remove_file(&partial);
        return Err("The download wasn't a complete model file.".into());
    }
    std::fs::rename(&partial, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// A download in progress: bytes received and the total, or its error.
static DOWNLOAD: Mutex<Option<Result<(u64, u64), String>>> = Mutex::new(None);

/// Whether the settings row is changing on its own (a download, the model
/// loading, notes being embedded), so it redraws.
pub fn busy(cx: &App) -> bool {
    matches!(DOWNLOAD.lock().unwrap().as_ref(), Some(Ok(_)))
        || matches!(state(cx), State::Starting | State::Running(vault_embed::Status { current: false, .. }))
}

/// Settings → Search's model row: its state, and Download when it's needed.
pub fn control(cx: &mut App) -> gpui_kit::AnyElement {
    use ::ui::StyledExt as _;
    use gpui_kit::{IntoElement, ParentElement, div};
    let text = |t: String| div().text_style(::ui::Type::Small).child(t).into_any_element();
    let mb = |bytes: u64| bytes as f64 / 1e6;
    match DOWNLOAD.lock().unwrap().clone() {
        Some(Ok((received, total))) => return text(format!("Downloading… {:.0} of {:.0} MB", mb(received), mb(total))),
        Some(Err(error)) if model_file(MODEL).is_none() => return text(error),
        _ => {}
    }
    match state(cx) {
        State::Off => text(if model_file(MODEL).is_some() { "Downloaded".into() } else { "Not downloaded".into() }),
        State::NoModel => ::ui::Button::new("settings-embeddings-download")
            .label("Download (300 MB)")
            .icon("download")
            .outline()
            .small()
            .on_click(|_, _, cx| start_download(cx))
            .into_any_element(),
        State::Starting => text("Loading the model…".into()),
        State::Running(status) if !status.current => text(format!("Embedding notes: {} done, {} to go", status.notes, status.pending)),
        State::Running(status) => text(format!("Ready: {} notes, {} passages", status.notes, status.passages)),
        State::Failed(error) => text(error),
    }
}

fn start_download(cx: &mut App) {
    if matches!(DOWNLOAD.lock().unwrap().as_ref(), Some(Ok(_))) {
        return;
    }
    *DOWNLOAD.lock().unwrap() = Some(Ok((0, 0)));
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { download(MODEL, |received, total| *DOWNLOAD.lock().unwrap() = Some(Ok((received, total)))) })
            .await;
        *DOWNLOAD.lock().unwrap() = match result {
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        };
        let _ = cx.update(|cx| sync(cx));
    })
    .detach();
}
