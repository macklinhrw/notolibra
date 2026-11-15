//! uBlock Origin's scriptlets and redirect resources, as adblock-rust
//! resources.
//!
//! uBlock Origin's sources are GPL-3.0, so they are downloaded at runtime from
//! its latest release, never shipped. The scriptlets are ES modules that
//! register themselves when run; adblock-rust can't read that format, so the
//! modules are run in QuickJS and each scriptlet's function source becomes a
//! resource. The results are cached per release in `dir/ubo-<tag>/`.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::Engine as _;
use std::path::{Path, PathBuf};

const REPO: &str = "gorhill/uBlock";

/// The permission bit uBlock Origin's own lists carry, which its "trusted"
/// scriptlets (`requiresTrust`) require.
pub const TRUSTED: PermissionMask = PermissionMask::from_bits(1);

pub struct UboResources {
    pub tag: String,
    /// Injectable scriptlets and their helper functions.
    pub scriptlets: Vec<Resource>,
    /// Files served in place of matched requests (`redirect=`).
    pub redirects: Vec<Resource>,
}

/// Loads the resources for uBlock Origin's latest release, converting and
/// caching them the first time. Falls back to the newest converted release
/// when GitHub can't be reached or the new release can't be downloaded or
/// converted yet: without uBlock Origin's scriptlets, YouTube's ad rules
/// don't run (November 6, 2026, a half-downloaded 1.75.4 left them off).
pub fn load(dir: &Path) -> anyhow::Result<UboResources> {
    std::fs::create_dir_all(dir)?;
    // Check for a new release at most every few days, like the lists.
    let fresh = newest_cached(dir).filter(|tag| {
        std::fs::metadata(dir.join(format!("ubo-{tag}")))
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| std::time::SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age < crate::ad_block::LIST_MAX_AGE)
    });
    let tag = match fresh.map(Ok).unwrap_or_else(latest_tag) {
        Ok(tag) => tag,
        Err(error) => {
            let cached = newest_cached(dir).ok_or(error)?;
            log::warn!("uBlock Origin release check failed; using cached {cached}");
            cached
        }
    };
    match prepare(dir, &tag) {
        Ok(resources) => Ok(resources),
        Err(error) => {
            let Some(cached) = newest_cached(dir).filter(|cached| *cached != tag) else {
                return Err(error);
            };
            log::warn!("uBlock Origin {tag} not ready ({error:#}); using cached {cached}");
            read_converted(dir, cached)
        }
    }
}

/// Downloads and converts `tag`'s resources unless they are cached, then
/// reads them.
fn prepare(dir: &Path, tag: &str) -> anyhow::Result<UboResources> {
    let release_dir = dir.join(format!("ubo-{tag}"));
    let scriptlets_json = release_dir.join("scriptlets.json");
    let redirects_json = release_dir.join("redirects.json");
    if !(scriptlets_json.exists() && redirects_json.exists()) {
        let sources = release_dir.join("source");
        let complete = sources.join(".complete");
        if !complete.exists() {
            download_sources(tag, &sources)?;
            std::fs::write(&complete, b"")?;
        }
        let scriptlets = convert_scriptlets(&sources, tag)?;
        let redirects = assemble_redirects(&sources)?;
        write_atomic(&redirects_json, &serde_json::to_vec(&redirects)?)?;
        write_atomic(&scriptlets_json, &serde_json::to_vec(&scriptlets)?)?;
        // Keep the converted resources only, not the sources.
        let _ = std::fs::remove_dir_all(&sources);
        prune_other_releases(dir, tag);
        log::info!(
            "converted uBlock Origin {tag}: {} scriptlets, {} redirect resources",
            scriptlets.len(),
            redirects.len()
        );
    }
    read_converted(dir, tag.to_owned())
}

fn read_converted(dir: &Path, tag: String) -> anyhow::Result<UboResources> {
    let release_dir = dir.join(format!("ubo-{tag}"));
    Ok(UboResources {
        scriptlets: serde_json::from_slice(&std::fs::read(release_dir.join("scriptlets.json"))?)?,
        redirects: serde_json::from_slice(&std::fs::read(release_dir.join("redirects.json"))?)?,
        tag,
    })
}

/// A download, tried up to three times: one failed file among the ~85 a
/// release needs shouldn't hold the release back.
fn get(url: &str) -> anyhow::Result<Vec<u8>> {
    let once = || -> anyhow::Result<Vec<u8>> {
        Ok(ureq::get(url)
            .header("User-Agent", "Notolibra native prototype")
            .call()?
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()?)
    };
    let mut attempt = 1;
    loop {
        match once() {
            Ok(bytes) => return Ok(bytes),
            Err(error) if attempt < 3 => {
                log::warn!("download {url} failed ({error:#}); retrying");
                std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
                attempt += 1;
            }
            Err(error) => return Err(error.context(format!("download {url}"))),
        }
    }
}

fn latest_tag() -> anyhow::Result<String> {
    let release: serde_json::Value = serde_json::from_slice(&get(&format!(
        "https://api.github.com/repos/{REPO}/releases/latest"
    ))?)?;
    let tag = release["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("no tag_name in uBlock Origin's latest release"))?;
    anyhow::ensure!(
        tag.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'),
        "unexpected release tag {tag:?}"
    );
    Ok(tag.to_owned())
}

fn newest_cached(dir: &Path) -> Option<String> {
    let mut tags: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let tag = name.strip_prefix("ubo-")?.to_owned();
            entry
                .path()
                .join("scriptlets.json")
                .exists()
                .then_some(())?;
            Some((entry.metadata().ok()?.modified().ok()?, tag))
        })
        .collect();
    tags.sort();
    tags.pop().map(|(_, tag)| tag)
}

fn prune_other_releases(dir: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("ubo-") && name != format!("ubo-{keep}") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Downloads the scriptlet modules, the redirect index and the redirect files
/// at `tag`, keeping the repository's layout under `dest`. Files an earlier,
/// interrupted run fetched are kept, so each try picks up where the last
/// stopped.
fn download_sources(tag: &str, dest: &Path) -> anyhow::Result<()> {
    for folder in ["src/js/resources", "src/web_accessible_resources"] {
        let listing: serde_json::Value = serde_json::from_slice(&get(&format!(
            "https://api.github.com/repos/{REPO}/contents/{folder}?ref={tag}"
        ))?)?;
        let entries = listing
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("unexpected listing for {folder}"))?;
        std::fs::create_dir_all(dest.join(folder))?;
        for entry in entries {
            let (Some("file"), Some(name)) = (entry["type"].as_str(), entry["name"].as_str())
            else {
                continue;
            };
            anyhow::ensure!(
                !name.contains('/') && !name.contains("..") && !name.starts_with('.'),
                "unexpected file name {name:?}"
            );
            let path = format!("{folder}/{name}");
            if !dest.join(&path).exists() {
                fetch_file(tag, &path, dest)?;
            }
        }
    }
    fetch_file(tag, "src/js/redirect-resources.js", dest)?;
    Ok(())
}

fn fetch_file(tag: &str, path: &str, dest: &Path) -> anyhow::Result<()> {
    let bytes = get(&format!(
        "https://raw.githubusercontent.com/{REPO}/{tag}/{path}"
    ))?;
    let target = dest.join(path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Written whole or not at all, so a file that exists is complete.
    write_atomic(&target, &bytes)?;
    Ok(())
}

/// Runs `scriptlets.js` and its imports in QuickJS and turns each registered
/// scriptlet into a resource. Helper functions (names ending `.fn`) become
/// `fn/javascript` dependencies; injectable scriptlets are function-style
/// `application/javascript` resources, which adblock-rust calls with the
/// filter's arguments.
fn convert_scriptlets(root: &Path, tag: &str) -> anyhow::Result<Vec<Resource>> {
    use rquickjs::{
        Context, Ctx, Module, Runtime,
        loader::{ImportAttributes, Loader, Resolver},
    };
    /// Resolves relative imports against the importing module, inside the
    /// downloaded sources only.
    struct SourceResolver(PathBuf);
    impl Resolver for SourceResolver {
        fn resolve<'js>(
            &mut self,
            _ctx: &Ctx<'js>,
            base: &str,
            name: &str,
            _attributes: Option<ImportAttributes<'js>>,
        ) -> rquickjs::Result<String> {
            let refuse = || rquickjs::Error::new_resolving(base, name);
            if !name.starts_with('.') || !name.ends_with(".js") {
                return Err(refuse());
            }
            let mut path = Path::new(base).parent().ok_or_else(refuse)?.to_path_buf();
            for part in Path::new(name).components() {
                match part {
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir => {
                        path.pop();
                    }
                    std::path::Component::Normal(part) => path.push(part),
                    _ => return Err(refuse()),
                }
            }
            if !path.starts_with(&self.0) {
                return Err(refuse());
            }
            Ok(path.to_string_lossy().into_owned())
        }
    }
    /// Loads a module from the sources, downloading it from the same release
    /// first if it wasn't among the files fetched up front.
    struct SourceLoader {
        root: PathBuf,
        tag: String,
    }
    impl Loader for SourceLoader {
        fn load<'js>(
            &mut self,
            ctx: &Ctx<'js>,
            path: &str,
            _attributes: Option<ImportAttributes<'js>>,
        ) -> rquickjs::Result<Module<'js>> {
            let file = Path::new(path);
            if !file.exists() {
                let relative = file
                    .strip_prefix(&self.root)
                    .map_err(|_| rquickjs::Error::new_loading(path))?;
                fetch_file(&self.tag, &relative.to_string_lossy(), &self.root)
                    .map_err(|_| rquickjs::Error::new_loading(path))?;
            }
            Module::declare(ctx.clone(), path, std::fs::read(file)?)
        }
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Registered {
        name: String,
        #[serde(default)]
        aliases: Vec<String>,
        source: String,
        #[serde(default)]
        dependencies: Vec<String>,
        #[serde(default)]
        requires_trust: bool,
    }

    let runtime = Runtime::new()?;
    runtime.set_loader(
        SourceResolver(root.to_path_buf()),
        SourceLoader {
            root: root.to_path_buf(),
            tag: tag.to_owned(),
        },
    );
    let context = Context::full(&runtime)?;
    let main = root.join("src/js/resources/notolibra-export.js");
    let main_name = main.to_string_lossy().into_owned();
    let json: String = context.with(|ctx| -> anyhow::Result<String> {
        let source = r#"
            import { builtinScriptlets } from './scriptlets.js';
            globalThis.__notolibraScriptlets = JSON.stringify(builtinScriptlets.map(s => ({
                name: s.name,
                aliases: s.aliases || [],
                source: s.fn.toString(),
                dependencies: (s.dependencies || []).filter(d => typeof d === 'string'),
                requiresTrust: !!s.requiresTrust,
            })));
        "#;
        let promise = Module::evaluate(ctx.clone(), main_name.as_str(), source)
            .map_err(|error| js_error(&ctx, error))?;
        promise
            .finish::<()>()
            .map_err(|error| js_error(&ctx, error))?;
        Ok(ctx.globals().get("__notolibraScriptlets")?)
    })?;
    let registered: Vec<Registered> = serde_json::from_str(&json)?;
    anyhow::ensure!(
        !registered.is_empty(),
        "uBlock Origin registered no scriptlets"
    );
    let encode = |text: &str| base64::engine::general_purpose::STANDARD.encode(text);
    Ok(registered
        .into_iter()
        .map(|scriptlet| {
            let kind = if scriptlet.name.ends_with(".fn") {
                MimeType::FnJavascript
            } else {
                MimeType::ApplicationJavascript
            };
            Resource {
                content: encode(&scriptlet.source),
                name: scriptlet.name,
                aliases: scriptlet.aliases,
                kind: ResourceType::Mime(kind),
                dependencies: scriptlet.dependencies,
                permission: if scriptlet.requires_trust {
                    TRUSTED
                } else {
                    PermissionMask::default()
                },
            }
        })
        .collect())
}

fn js_error(ctx: &rquickjs::Ctx<'_>, error: rquickjs::Error) -> anyhow::Error {
    if matches!(error, rquickjs::Error::Exception) {
        let exception = ctx.catch();
        let message = exception
            .as_exception()
            .map(|e| format!("{:?}: {:?}", e.message(), e.stack()))
            .unwrap_or_else(|| format!("{exception:?}"));
        anyhow::anyhow!("uBlock Origin scriptlets: {message}")
    } else {
        anyhow::anyhow!("uBlock Origin scriptlets: {error}")
    }
}

/// The redirect files indexed by `redirect-resources.js`, read with
/// adblock-rust's assembler (which panics on input it doesn't understand).
fn assemble_redirects(sources: &Path) -> anyhow::Result<Vec<Resource>> {
    let war: PathBuf = sources.join("src/web_accessible_resources");
    let index: PathBuf = sources.join("src/js/redirect-resources.js");
    std::panic::catch_unwind(|| {
        adblock::resources::resource_assembler::assemble_web_accessible_resources(&war, &index)
    })
    .map_err(|_| anyhow::anyhow!("couldn't read uBlock Origin's redirect-resources.js"))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let partial = path.with_extension("part");
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path)
}
