//! The language servers the Code applet can run (`electron/code/servers.ts`):
//! how to find each one, which files belong to which project, and how to
//! tell the user to install what is missing. Nothing is ever installed.
//!
//! The Electron app bundles TypeScript 7 and Pyright in its `node_modules`.
//! The native app has no `node_modules` of its own, so it uses those copies
//! where an installed or checked-out Electron app has them (the toolchain's
//! `bundles`), and otherwise the same servers from the PATH
//! (`typescript-language-server`, `tsgo`, `pyright-langserver`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Where a server comes from, as Settings → Code shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// TypeScript and Pyright: the Electron app's own copies.
    Bundled,
    /// Installed by the user (gopls, rust-analyzer, clangd, jdtls).
    System,
}

/// A server found and ready to spawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    /// The executable users would recognise, shown in Settings.
    pub path: PathBuf,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// From an Electron app's bundle rather than the PATH.
    pub bundled: bool,
}

pub type Resolver = Arc<dyn Fn(&Toolchain) -> Option<Launch> + Send + Sync>;

#[derive(Clone)]
pub struct ServerSpec {
    pub id: &'static str,
    pub name: &'static str,
    /// Code applet language ids.
    pub languages: &'static [&'static str],
    pub source: Source,
    pub install: Option<&'static str>,
    /// Files whose presence marks a project root.
    pub markers: Vec<&'static str>,
    pub resolve: Resolver,
}

impl std::fmt::Debug for ServerSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerSpec").field("id", &self.id).field("name", &self.name).finish()
    }
}

impl ServerSpec {
    /// The language id the server expects for this file (`languageId`):
    /// TypeScript's React flavours, else the Code applet's id.
    pub fn lsp_language(&self, language: &str, absolute: &Path) -> String {
        if self.id != "typescript" {
            return language.to_owned();
        }
        let jsx = absolute.extension().is_some_and(|e| e.eq_ignore_ascii_case("jsx"));
        match language {
            "tsx" => "typescriptreact".into(),
            "javascript" if jsx => "javascriptreact".into(),
            other => other.to_owned(),
        }
    }

    /// Arguments that depend on the project: jdtls's workspace data folder.
    pub fn extra_arguments(&self, root: &Path, data: &Path) -> Vec<String> {
        if self.id != "jdtls" {
            return Vec::new();
        }
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        root.hash(&mut hasher);
        vec!["-data".into(), data.join("jdtls").join(format!("{:016x}", hasher.finish())).to_string_lossy().into_owned()]
    }
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

/// Runs a command, killing it after `timeout`.
fn run_with_timeout(command: &mut Command, timeout: Duration) -> Option<Output> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Does `path --version` run and succeed? (A rustup proxy for a missing
/// component doesn't.)
pub fn runs_version(path: &Path) -> bool {
    run_with_timeout(Command::new(path).arg("--version"), Duration::from_secs(5)).is_some_and(|out| out.status.success())
}

#[derive(Clone, Debug, Default)]
pub struct ToolchainOptions {
    /// Ask the login shell for its PATH (off in tests).
    pub login_shell: bool,
    /// Folders holding an Electron app's `node_modules` (its source checkout,
    /// or `app.asar.unpacked` in an installed app).
    pub bundles: Vec<PathBuf>,
}

/// Where system tools are. Apps opened from the Dock get a minimal PATH, so
/// the login shell is asked for the real one, once, and the usual install
/// folders are added.
pub struct Toolchain {
    options: ToolchainOptions,
    dirs: OnceLock<Vec<PathBuf>>,
    found: Mutex<HashMap<String, PathBuf>>,
}

impl Toolchain {
    pub fn new(options: ToolchainOptions) -> Toolchain {
        Toolchain { options, dirs: OnceLock::new(), found: Mutex::new(HashMap::new()) }
    }

    pub fn bundles(&self) -> &[PathBuf] {
        &self.options.bundles
    }

    /// The folders searched, in order. The first call may take a moment
    /// (the login shell); call it off the UI thread.
    pub fn search_path(&self) -> &[PathBuf] {
        self.dirs.get_or_init(|| {
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
            let login = if self.options.login_shell { login_path() } else { None };
            let mut all: Vec<PathBuf> = Vec::new();
            for list in [login.unwrap_or_default(), std::env::var("PATH").unwrap_or_default()] {
                all.extend(list.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
            }
            all.extend([home.join("go/bin"), home.join(".cargo/bin"), home.join(".local/bin")]);
            all.extend(["/opt/homebrew/bin", "/opt/homebrew/opt/llvm/bin", "/usr/local/bin", "/usr/local/opt/llvm/bin", "/usr/bin"].map(PathBuf::from));
            let mut seen = std::collections::HashSet::new();
            all.retain(|dir| seen.insert(dir.clone()));
            all
        })
    }

    /// The PATH a spawned server should see: tools like `go` and `cargo`
    /// must be on it.
    pub fn path_variable(&self) -> String {
        self.search_path().iter().map(|d| d.to_string_lossy().into_owned()).collect::<Vec<_>>().join(":")
    }

    /// The first working executable called `name`. `verify` weeds out stubs.
    pub fn find(&self, name: &str, verify: Option<fn(&Path) -> bool>) -> Option<PathBuf> {
        if let Some(known) = self.found.lock().unwrap().get(name).cloned()
            && is_file(&known)
        {
            return Some(known);
        }
        let mut candidates: Vec<PathBuf> = self.search_path().iter().map(|dir| dir.join(name)).collect();
        if name == "clangd" && cfg!(target_os = "macos")
            && let Some(found) = xcrun_find(name)
        {
            candidates.push(found);
        }
        for candidate in candidates {
            if !is_file(&candidate) || verify.is_some_and(|verify| !verify(&candidate)) {
                continue;
            }
            self.found.lock().unwrap().insert(name.to_owned(), candidate.clone());
            return Some(candidate);
        }
        None
    }
}

/// The login shell's PATH. rc files may print before the command does; the
/// PATH is the last line.
fn login_path() -> Option<String> {
    let shell = std::env::var("SHELL").ok()?;
    let out = run_with_timeout(Command::new(shell).args(["-l", "-c", "printf %s \"$PATH\""]), Duration::from_secs(3))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim().lines().last().map(str::to_owned)
}

fn xcrun_find(name: &str) -> Option<PathBuf> {
    let out = run_with_timeout(Command::new("xcrun").args(["--find", name]), Duration::from_secs(3))?;
    String::from_utf8_lossy(&out.stdout).trim().lines().last().filter(|l| !l.is_empty()).map(PathBuf::from)
}

fn system(command: &'static str, verify: Option<fn(&Path) -> bool>) -> Resolver {
    Arc::new(move |toolchain: &Toolchain| {
        let path = toolchain.find(command, verify)?;
        Some(Launch { path: path.clone(), command: path, args: Vec::new(), env: vec![("PATH".into(), toolchain.path_variable())], bundled: false })
    })
}

/// `process.platform`-`process.arch`, as the TypeScript 7 package names it.
fn platform() -> String {
    let os = if cfg!(target_os = "macos") { "darwin" } else if cfg!(windows) { "win32" } else { "linux" };
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    format!("{os}-{arch}")
}

/// The executable that runs a bundle's JavaScript: `node` on the PATH, else
/// the Electron app the bundle belongs to (as Node).
fn node_for(bundle: &Path, toolchain: &Toolchain) -> Option<(PathBuf, Vec<(String, String)>)> {
    if let Some(node) = toolchain.find("node", None) {
        return Some((node, Vec::new()));
    }
    // `…/Second Brain.app/Contents/Resources/app.asar.unpacked`.
    let macos = bundle.parent()?.parent()?.join("MacOS");
    let electron = std::fs::read_dir(macos).ok()?.flatten().map(|e| e.path()).find(|p| is_file(p))?;
    Some((electron, vec![("ELECTRON_RUN_AS_NODE".into(), "1".into())]))
}

fn typescript(toolchain: &Toolchain) -> Option<Launch> {
    // TypeScript 7's native binary; one package per platform.
    for bundle in toolchain.bundles() {
        let path = bundle.join("node_modules/@typescript").join(format!("typescript-{}", platform())).join("lib/tsc");
        if is_file(&path) {
            return Some(Launch { path: path.clone(), command: path, args: vec!["--lsp".into(), "--stdio".into()], env: Vec::new(), bundled: true });
        }
    }
    let path_env = vec![("PATH".into(), toolchain.path_variable())];
    if let Some(path) = toolchain.find("tsgo", None) {
        return Some(Launch { path: path.clone(), command: path, args: vec!["--lsp".into(), "--stdio".into()], env: path_env, bundled: false });
    }
    let path = toolchain.find("typescript-language-server", None)?;
    Some(Launch { path: path.clone(), command: path, args: vec!["--stdio".into()], env: path_env, bundled: false })
}

fn pyright(toolchain: &Toolchain) -> Option<Launch> {
    for bundle in toolchain.bundles() {
        let script = bundle.join("node_modules/pyright/langserver.index.js");
        if is_file(&script)
            && let Some((node, env)) = node_for(bundle, toolchain)
        {
            return Some(Launch { path: script.clone(), command: node, args: vec![script.to_string_lossy().into_owned(), "--stdio".into()], env, bundled: true });
        }
    }
    let path_env = vec![("PATH".into(), toolchain.path_variable())];
    let path = toolchain.find("pyright-langserver", None).or_else(|| toolchain.find("basedpyright-langserver", None))?;
    Some(Launch { path: path.clone(), command: path, args: vec!["--stdio".into()], env: path_env, bundled: false })
}

/// `defaultServers`.
pub fn default_servers() -> Vec<ServerSpec> {
    vec![
        ServerSpec {
            id: "typescript",
            name: "TypeScript",
            languages: &["typescript", "tsx", "javascript"],
            source: Source::Bundled,
            install: Some("npm install -g typescript-language-server typescript"),
            markers: vec!["tsconfig.json", "jsconfig.json", "package.json"],
            resolve: Arc::new(typescript),
        },
        ServerSpec {
            id: "pyright",
            name: "Pyright",
            languages: &["python"],
            source: Source::Bundled,
            install: Some("npm install -g pyright"),
            markers: vec!["pyproject.toml", "setup.py", "setup.cfg", "pyrightconfig.json", "requirements.txt"],
            resolve: Arc::new(pyright),
        },
        ServerSpec {
            id: "gopls",
            name: "gopls",
            languages: &["go"],
            source: Source::System,
            install: Some("go install golang.org/x/tools/gopls@latest"),
            markers: vec!["go.mod", "go.work"],
            resolve: system("gopls", None),
        },
        ServerSpec {
            id: "rust-analyzer",
            name: "rust-analyzer",
            languages: &["rust"],
            source: Source::System,
            install: Some("rustup component add rust-analyzer"),
            markers: vec!["Cargo.toml"],
            resolve: system("rust-analyzer", Some(runs_version)),
        },
        ServerSpec {
            id: "clangd",
            name: "clangd",
            languages: &["c", "cpp"],
            source: Source::System,
            install: Some("xcode-select --install  (or: brew install llvm)"),
            markers: vec!["compile_commands.json", "compile_flags.txt", ".clangd", "CMakeLists.txt"],
            resolve: system("clangd", Some(runs_version)),
        },
        ServerSpec {
            id: "jdtls",
            name: "Eclipse JDT Language Server",
            languages: &["java"],
            source: Source::System,
            install: Some("brew install jdtls"),
            markers: vec!["pom.xml", "build.gradle", "build.gradle.kts", "settings.gradle"],
            resolve: system("jdtls", None),
        },
    ]
}

/// The server for a Code applet language id.
pub fn server_for<'a>(specs: &'a [ServerSpec], language: &str) -> Option<&'a ServerSpec> {
    specs.iter().find(|spec| spec.languages.contains(&language))
}

/// The project a file belongs to for a server (`projectRoot`): the nearest
/// folder up to the vault root holding one of its markers, else the file's
/// own folder. The vault root counts only when a marker is really there.
pub fn project_root(markers: &[&str], absolute: &Path, vault: &Path) -> (PathBuf, bool) {
    let own = absolute.parent().map(Path::to_owned).unwrap_or_else(|| vault.to_owned());
    if !own.starts_with(vault) {
        return (own, false);
    }
    let mut dir = own.as_path();
    loop {
        if markers.iter().any(|marker| dir.join(marker).exists()) {
            return (dir.to_owned(), true);
        }
        if dir == vault {
            break;
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => break,
        }
    }
    (own, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_markers_per_language_and_never_above_the_vault_root() {
        let root = std::env::temp_dir().join(format!("code-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("vault/deep/er")).unwrap();
        std::fs::write(root.join("go.mod"), "").unwrap(); // above the vault: ignored
        let vault = root.join("vault");
        let markers = ["go.mod"];
        assert_eq!(project_root(&markers, &vault.join("deep/er/x.go"), &vault), (vault.join("deep/er"), false));
        std::fs::write(vault.join("deep/go.mod"), "").unwrap();
        assert_eq!(project_root(&markers, &vault.join("deep/er/x.go"), &vault), (vault.join("deep"), true));
        std::fs::write(vault.join("go.mod"), "").unwrap();
        assert_eq!(project_root(&markers, &vault.join("x.go"), &vault), (vault.clone(), true));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn typescript_names_its_react_flavours() {
        let specs = default_servers();
        let ts = server_for(&specs, "tsx").unwrap();
        assert_eq!(ts.lsp_language("tsx", Path::new("/a/b.tsx")), "typescriptreact");
        assert_eq!(ts.lsp_language("javascript", Path::new("/a/b.jsx")), "javascriptreact");
        assert_eq!(ts.lsp_language("javascript", Path::new("/a/b.js")), "javascript");
        assert_eq!(server_for(&specs, "python").unwrap().lsp_language("python", Path::new("/a.py")), "python");
        assert_eq!(server_for(&specs, "cpp").unwrap().id, "clangd");
        assert!(server_for(&specs, "json").is_none());
    }

    #[test]
    fn jdtls_gets_a_data_folder_per_project() {
        let specs = default_servers();
        let jdtls = server_for(&specs, "java").unwrap();
        let a = jdtls.extra_arguments(Path::new("/v/a"), Path::new("/data"));
        let b = jdtls.extra_arguments(Path::new("/v/b"), Path::new("/data"));
        assert_eq!(a[0], "-data");
        assert!(a[1].starts_with("/data/jdtls/") && a != b);
        assert!(server_for(&specs, "go").unwrap().extra_arguments(Path::new("/v"), Path::new("/d")).is_empty());
    }

    #[test]
    fn finds_bundled_servers_in_an_electron_checkout() {
        let bundle = std::env::temp_dir().join(format!("code-bundle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bundle);
        let tsc = bundle.join(format!("node_modules/@typescript/typescript-{}/lib/tsc", platform()));
        std::fs::create_dir_all(tsc.parent().unwrap()).unwrap();
        std::fs::write(&tsc, "").unwrap();
        let toolchain = Toolchain::new(ToolchainOptions { login_shell: false, bundles: vec![bundle.clone()] });
        let launch = typescript(&toolchain).unwrap();
        assert!(launch.bundled);
        assert_eq!(launch.command, tsc);
        assert_eq!(launch.args, ["--lsp", "--stdio"]);
        std::fs::remove_dir_all(&bundle).unwrap();
    }
}
