//! Finding kernels: `kernel.json` files in Jupyter's data folders and in
//! Python environments, then environments that have ipykernel but no
//! kernelspec.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{DiscoverOptions, InterruptMode, KernelSpec};

/// How long `python -c "import ipykernel"` may take. A cold import in a
/// large environment takes about a second; a hung interpreter must not hold
/// up the kernel menu.
const IPYKERNEL_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// A Python environment (a conda env, a venv, or the `python3` on `PATH`).
#[derive(Clone, Debug)]
struct PythonEnv {
    /// The environment's folder (`.../envs/llm`); for `python3` on `PATH`,
    /// the interpreter's folder's parent.
    prefix: PathBuf,
    python: PathBuf,
    /// Shown in parentheses: `llm`, `myproject/.venv`, `python3 on PATH`.
    label: String,
    /// The stem of a made-up kernel name: `conda-env-llm`, `venv-myproject`.
    stem: String,
    /// `python3` on `PATH` is not an environment folder whose kernelspecs we read.
    on_path: bool,
}

pub(crate) fn discover(options: &DiscoverOptions) -> Vec<KernelSpec> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path_env = options.path_env.clone().or_else(|| std::env::var("PATH").ok());
    let envs = python_envs(home.as_deref(), options.notebook_dir.as_deref(), path_env.as_deref());

    let mut found = Found::default();

    // Jupyter's own order: JUPYTER_PATH, the user's folder, then (here)
    // environments, then the system folders.
    if let Ok(jupyter_path) = std::env::var("JUPYTER_PATH") {
        for dir in std::env::split_paths(&jupyter_path) {
            found.read_dir(&dir.join("kernels"), None);
        }
    }
    if let Some(home) = &home {
        found.read_dir(&home.join("Library/Jupyter/kernels"), None);
    }
    for env in envs.iter().filter(|env| !env.on_path) {
        found.read_dir(&env.prefix.join("share/jupyter/kernels"), Some(env));
    }
    for dir in ["/opt/homebrew/share/jupyter/kernels", "/usr/local/share/jupyter/kernels", "/usr/share/jupyter/kernels"] {
        found.read_dir(Path::new(dir), None);
    }

    // Environments with ipykernel and no kernelspec. Checked in parallel:
    // each check starts an interpreter.
    let candidates: Vec<&PythonEnv> = envs.iter().filter(|env| !found.covers(env)).collect();
    let versions: Vec<Option<String>> = std::thread::scope(|scope| {
        let handles: Vec<_> =
            candidates.iter().map(|env| scope.spawn(|| ipykernel_python_version(&env.python, path_env.as_deref()))).collect();
        handles.into_iter().map(|handle| handle.join().ok().flatten()).collect()
    });
    for (env, version) in candidates.into_iter().zip(versions) {
        let Some(version) = version else { continue };
        let preferred = if env.on_path { "python3".to_string() } else { format!("{}-py", env.stem) };
        let name = found.free_name(&preferred, &env.stem);
        found.push(KernelSpec {
            name,
            display_name: format!("Python {version} ({})", env.label),
            language: "python".into(),
            argv: vec![
                env.python.to_string_lossy().into_owned(),
                "-m".into(),
                "ipykernel_launcher".into(),
                "-f".into(),
                "{connection_file}".into(),
            ],
            env: HashMap::new(),
            interrupt_mode: InterruptMode::Signal,
            source: env.prefix.clone(),
        });
    }
    found.specs
}

#[derive(Default)]
struct Found {
    specs: Vec<KernelSpec>,
    names: HashSet<String>,
}

impl Found {
    fn push(&mut self, spec: KernelSpec) {
        self.names.insert(spec.name.clone());
        self.specs.push(spec);
    }

    /// `preferred` if no kernel has it yet, else a name made from the
    /// environment's stem, numbered if even that is taken.
    fn free_name(&self, preferred: &str, stem: &str) -> String {
        if !self.names.contains(preferred) {
            return preferred.to_string();
        }
        let base = if preferred.starts_with(stem) { preferred.to_string() } else { format!("{stem}-{preferred}") };
        if !self.names.contains(&base) {
            return base;
        }
        (2..).map(|n| format!("{base}-{n}")).find(|name| !self.names.contains(name)).unwrap()
    }

    /// Reads every `<dir>/<name>/kernel.json`. Specs inside an environment
    /// are that environment's kernel: every conda env ships a `python3`
    /// spec titled "Python 3 (ipykernel)", so they're titled after the
    /// environment, and a name another kernel already has gets the
    /// environment's name instead of hiding the environment.
    fn read_dir(&mut self, dir: &Path, env: Option<&PythonEnv>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
        folders.sort();
        for folder in folders {
            let Some(name) = folder.file_name().and_then(|name| name.to_str()).map(str::to_owned) else { continue };
            let file = folder.join("kernel.json");
            if !file.is_file() {
                continue;
            }
            let text = match std::fs::read_to_string(&file) {
                Ok(text) => text,
                Err(error) => {
                    log::warn!("kernel: can't read {}: {error}", file.display());
                    continue;
                }
            };
            let mut spec = match parse_kernel_json(&name, &text, &folder) {
                Ok(spec) => spec,
                Err(error) => {
                    log::warn!("kernel: skipping {}: {error}", file.display());
                    continue;
                }
            };
            match env {
                None => {
                    if self.names.contains(&spec.name) {
                        continue;
                    }
                }
                Some(env) => {
                    adapt_to_env(&mut spec, env);
                    let suffix = if spec.name == "python3" { "py".to_string() } else { spec.name.clone() };
                    if self.names.contains(&spec.name) {
                        spec.name = self.free_name(&format!("{}-{suffix}", env.stem), &env.stem);
                    }
                }
            }
            self.push(spec);
        }
    }

    /// Whether an environment already has a kernel: one of its own specs,
    /// or a spec anywhere whose interpreter is in it.
    fn covers(&self, env: &PythonEnv) -> bool {
        if env.on_path {
            let python = std::fs::canonicalize(&env.python).ok();
            return self.specs.iter().any(|spec| {
                let argv0 = spec.argv.first().map(PathBuf::from);
                argv0.as_deref() == Some(env.python.as_path())
                    || (python.is_some() && argv0.and_then(|path| std::fs::canonicalize(path).ok()) == python)
            });
        }
        let bin = env.prefix.join("bin");
        self.specs
            .iter()
            .any(|spec| spec.source.starts_with(&env.prefix) || spec.argv.first().is_some_and(|argv0| Path::new(argv0).starts_with(&bin)))
    }
}

/// Parses a `kernel.json`. `name` is its folder's name.
pub(crate) fn parse_kernel_json(name: &str, text: &str, source: &Path) -> Result<KernelSpec, String> {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|error| format!("invalid JSON: {error}"))?;
    let argv: Vec<String> = json
        .get("argv")
        .and_then(|argv| argv.as_array())
        .ok_or("no argv")?
        .iter()
        .map(|arg| arg.as_str().map(str::to_owned).ok_or("argv has a non-string entry"))
        .collect::<Result<_, _>>()?;
    if argv.is_empty() {
        return Err("argv is empty".into());
    }
    let text_field = |key: &str| json.get(key).and_then(|value| value.as_str()).map(str::to_owned);
    let env = json
        .get("env")
        .and_then(|env| env.as_object())
        .map(|env| env.iter().filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned()))).collect())
        .unwrap_or_default();
    let interrupt_mode = match text_field("interrupt_mode").as_deref() {
        Some("message") => InterruptMode::Message,
        _ => InterruptMode::Signal,
    };
    Ok(KernelSpec {
        name: name.to_string(),
        display_name: text_field("display_name").unwrap_or_else(|| name.to_string()),
        language: text_field("language").unwrap_or_default(),
        argv,
        env,
        interrupt_mode,
        source: source.to_path_buf(),
    })
}

/// An environment's own spec: a bare `python` means the environment's
/// interpreter (Jupyter would have run it from inside the environment), and
/// the title names the environment.
fn adapt_to_env(spec: &mut KernelSpec, env: &PythonEnv) {
    if let Some(argv0) = spec.argv.first_mut()
        && !argv0.contains('/')
    {
        let local = env.prefix.join("bin").join(&*argv0);
        if local.is_file() {
            *argv0 = local.to_string_lossy().into_owned();
        }
    }
    let generic_python = spec.language.eq_ignore_ascii_case("python") && spec.display_name.starts_with("Python 3");
    spec.display_name = match env_python_version(&env.prefix) {
        Some(version) if generic_python => format!("Python {version} ({})", env.label),
        _ => format!("{} ({})", spec.display_name, env.label),
    };
}

/// The environment's Python version from its `lib/python3.N` folder, without
/// starting it.
fn env_python_version(prefix: &Path) -> Option<String> {
    let mut versions: Vec<String> = std::fs::read_dir(prefix.join("lib"))
        .ok()?
        .flatten()
        .filter(|entry| entry.path().join("site-packages").is_dir())
        .filter_map(|entry| entry.file_name().to_str()?.strip_prefix("python").map(str::to_owned))
        .filter(|version| version.starts_with('3'))
        .collect();
    versions.sort();
    versions.pop()
}

/// The Python environments worth a kernel, nearest first: venvs by the
/// notebook, conda installs and their envs, then `python3` on `PATH`.
fn python_envs(home: Option<&Path>, notebook_dir: Option<&Path>, path_env: Option<&str>) -> Vec<PythonEnv> {
    let mut envs = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |env: PythonEnv, envs: &mut Vec<PythonEnv>| {
        if seen.insert(env.prefix.clone()) {
            envs.push(env);
        }
    };

    if let Some(dir) = notebook_dir {
        for ancestor in dir.ancestors() {
            for venv in [".venv", "venv"] {
                let prefix = ancestor.join(venv);
                if let Some(python) = env_python(&prefix) {
                    let project = ancestor.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
                    add(
                        PythonEnv {
                            prefix,
                            python,
                            label: format!("{project}/{venv}"),
                            stem: format!("venv-{}", slug(&project)),
                            on_path: false,
                        },
                        &mut envs,
                    );
                }
            }
        }
    }

    if let Some(home) = home {
        for base in ["miniconda3", "anaconda3", "miniforge3", "mambaforge"] {
            let prefix = home.join(base);
            if let Some(python) = env_python(&prefix) {
                add(
                    PythonEnv {
                        prefix: prefix.clone(),
                        python,
                        label: format!("{base} base"),
                        stem: format!("conda-base-{}", slug(base)),
                        on_path: false,
                    },
                    &mut envs,
                );
            }
            for env in conda_envs(&prefix.join("envs")) {
                add(env, &mut envs);
            }
        }
        for env in conda_envs(&home.join(".conda/envs")) {
            add(env, &mut envs);
        }
    }

    if let Some(python) = path_env.and_then(|path| find_on_path("python3", path)) {
        let prefix = python.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
        envs.push(PythonEnv { prefix, python, label: "python3 on PATH".into(), stem: "python3".into(), on_path: true });
    }
    envs
}

fn conda_envs(dir: &Path) -> Vec<PythonEnv> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut envs: Vec<PythonEnv> = entries
        .flatten()
        .filter_map(|entry| {
            let prefix = entry.path();
            let python = env_python(&prefix)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Some(PythonEnv { prefix, python, stem: format!("conda-env-{}", slug(&name)), label: name, on_path: false })
        })
        .collect();
    envs.sort_by(|a, b| a.prefix.cmp(&b.prefix));
    envs
}

fn env_python(prefix: &Path) -> Option<PathBuf> {
    ["bin/python3", "bin/python"].iter().map(|bin| prefix.join(bin)).find(|path| is_executable(path))
}

fn slug(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).collect()
}

pub(crate) fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// The first `program` in `path`'s folders.
pub(crate) fn find_on_path(program: &str, path: &str) -> Option<PathBuf> {
    std::env::split_paths(path).map(|dir| dir.join(program)).find(|candidate| is_executable(candidate))
}

/// `Some("3.10")` if `python` imports ipykernel.
fn ipykernel_python_version(python: &Path, path_env: Option<&str>) -> Option<String> {
    let mut command = Command::new(python);
    command
        .args(["-c", "import sys, ipykernel; print('%d.%d' % sys.version_info[:2])"])
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(path) = path_env {
        command.env("PATH", path);
    }
    let mut child = command.spawn().ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if started.elapsed() > IPYKERNEL_CHECK_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                log::warn!("kernel: {} took too long to import ipykernel", python.display());
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(child.stdout.as_mut()?, &mut out).ok()?;
    let version = out.trim();
    (!version.is_empty()).then(|| version.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kernel_json() {
        let spec = parse_kernel_json(
            "ir",
            r#"{"argv": ["R", "--slave", "-e", "IRkernel::main()", "--args", "{connection_file}"],
                "display_name": "R", "language": "R", "interrupt_mode": "message",
                "env": {"R_LIBS": "/x", "BAD": 3}, "metadata": {}}"#,
            Path::new("/k/ir"),
        )
        .unwrap();
        assert_eq!(spec.name, "ir");
        assert_eq!(spec.display_name, "R");
        assert_eq!(spec.language, "R");
        assert_eq!(spec.argv.len(), 6);
        assert_eq!(spec.interrupt_mode, InterruptMode::Message);
        assert_eq!(spec.env, HashMap::from([("R_LIBS".to_string(), "/x".to_string())]));
        assert_eq!(spec.source, Path::new("/k/ir"));

        let spec = parse_kernel_json("py", r#"{"argv": ["python"]}"#, Path::new("/k")).unwrap();
        assert_eq!(spec.display_name, "py");
        assert_eq!(spec.interrupt_mode, InterruptMode::Signal);

        assert!(parse_kernel_json("x", "{", Path::new("/k")).is_err());
        assert!(parse_kernel_json("x", r#"{"argv": []}"#, Path::new("/k")).is_err());
        assert!(parse_kernel_json("x", r#"{"display_name": "no argv"}"#, Path::new("/k")).is_err());
    }

    fn write_spec(dir: &Path, name: &str, json: &str) {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        std::fs::write(dir.join(name).join("kernel.json"), json).unwrap();
    }

    fn fake_env(prefix: &Path) -> PythonEnv {
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        std::fs::create_dir_all(prefix.join("lib/python3.10/site-packages")).unwrap();
        let python = prefix.join("bin/python");
        std::fs::write(&python, "#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
        let name = prefix.file_name().unwrap().to_string_lossy().into_owned();
        PythonEnv { prefix: prefix.to_path_buf(), python, stem: format!("conda-env-{name}"), label: name, on_path: false }
    }

    #[test]
    fn deduplicates_by_name_and_names_environment_specs() {
        let root = std::env::temp_dir().join(format!("kernel-discover-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let user = root.join("user");
        write_spec(
            &user,
            "cs224n",
            r#"{"argv": ["/x/python", "-m", "ipykernel_launcher", "-f", "{connection_file}"], "display_name": "cs224n", "language": "python"}"#,
        );
        let system = root.join("system");
        write_spec(&system, "cs224n", r#"{"argv": ["other"], "display_name": "shadowed"}"#);
        let llm = fake_env(&root.join("envs/llm"));
        let tl = fake_env(&root.join("envs/tl"));
        for env in [&llm, &tl] {
            write_spec(
                &env.prefix.join("share/jupyter/kernels"),
                "python3",
                r#"{"argv": ["python", "-m", "ipykernel_launcher", "-f", "{connection_file}"], "display_name": "Python 3 (ipykernel)", "language": "python"}"#,
            );
        }

        let mut found = Found::default();
        found.read_dir(&user, None);
        found.read_dir(&llm.prefix.join("share/jupyter/kernels"), Some(&llm));
        found.read_dir(&tl.prefix.join("share/jupyter/kernels"), Some(&tl));
        found.read_dir(&system, None);

        let names: Vec<&str> = found.specs.iter().map(|spec| spec.name.as_str()).collect();
        assert_eq!(names, ["cs224n", "python3", "conda-env-tl-py"]);
        assert_eq!(found.specs[0].display_name, "cs224n");
        assert_eq!(found.specs[1].display_name, "Python 3.10 (llm)");
        assert_eq!(found.specs[2].display_name, "Python 3.10 (tl)");
        // A bare `python` in an environment's spec is that environment's.
        assert_eq!(found.specs[2].argv[0], tl.python.to_string_lossy());
        assert!(found.covers(&llm) && found.covers(&tl));

        // Made-up names never take a real kernel's.
        assert_eq!(found.free_name("python3", "python3"), "python3-2");
        assert_eq!(found.free_name("conda-env-tl-py", "conda-env-tl"), "conda-env-tl-py-2");
        assert_eq!(found.free_name("conda-env-new-py", "conda-env-new"), "conda-env-new-py");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_venvs_by_the_notebook() {
        let root = std::env::temp_dir().join(format!("kernel-venv-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let venv = fake_env(&root.join("project/.venv"));
        std::fs::create_dir_all(root.join("project/notebooks")).unwrap();
        let envs = python_envs(None, Some(&root.join("project/notebooks")), None);
        assert_eq!(envs.len(), 1);
        assert_eq!(envs[0].python, venv.python);
        assert_eq!(envs[0].label, "project/.venv");
        assert_eq!(envs[0].stem, "venv-project");
        let _ = std::fs::remove_dir_all(&root);
    }
}
