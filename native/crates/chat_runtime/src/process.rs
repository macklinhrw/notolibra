//! Finding and running the agents' command-line tools (docs/native-chat.md,
//! D2, D3): the login shell's PATH (a Finder launch inherits launchd's
//! minimal one), Codex's native binary behind its npm launcher (so no Node
//! is needed), `claude`, and children in their own process group, stopped
//! as a group (with the MCP servers they start).

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// PATH from the login shell, read once (T3 Code's `fixPath`), with the
/// usual install folders after it.
pub fn login_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let home = std::env::var("HOME").unwrap_or_default();
        let mut entries: Vec<String> = Vec::new();
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let marker = "__NOTOLIBRA_PATH__";
        let mut command = Command::new(shell);
        command.args(["-ilc", &format!("printf '%s' '{marker}'; printenv PATH; printf '%s' '{marker}'")]).stdin(Stdio::null()).stderr(Stdio::null());
        if let Some(output) = run_with_timeout(command, Duration::from_secs(4)) {
            let text = String::from_utf8_lossy(&output);
            if let Some(found) = text.split(marker).nth(1) {
                entries.extend(found.trim().split(':').map(str::to_owned));
            }
        }
        entries.extend(std::env::var("PATH").unwrap_or_default().split(':').map(str::to_owned));
        for extra in [format!("{home}/.local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into(), format!("{home}/.npm-global/bin"), format!("{home}/.bun/bin")] {
            entries.push(extra);
        }
        let mut seen = Vec::new();
        for entry in entries {
            let entry = entry.trim().to_owned();
            if !entry.is_empty() && !seen.contains(&entry) {
                seen.push(entry);
            }
        }
        seen.join(":")
    })
}

fn run_with_timeout(mut command: Command, limit: Duration) -> Option<Vec<u8>> {
    let mut child = command.stdout(Stdio::piped()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut buffer);
        buffer
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    login_path().split(':').map(|dir| Path::new(dir).join(name)).find(|path| path.is_file())
}

fn is_script(path: &Path) -> bool {
    std::fs::read(path).map(|bytes| bytes.starts_with(b"#!")).unwrap_or(false)
}

/// The target triple Codex's platform packages are named by.
fn codex_platform() -> (&'static str, &'static str) {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("codex-darwin-arm64", "aarch64-apple-darwin"),
        ("macos", _) => ("codex-darwin-x64", "x86_64-apple-darwin"),
        ("linux", "aarch64") => ("codex-linux-arm64", "aarch64-unknown-linux-musl"),
        _ => ("codex-linux-x64", "x86_64-unknown-linux-musl"),
    }
}

/// How a provider's CLI is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    /// Arguments before the provider's own (a script's interpreter args).
    pub args: Vec<String>,
    /// Shown when the launch goes through Node.
    pub notice: Option<String>,
}

/// Codex (D2): `NOTOLIBRA_CODEX_PATH`; else `codex` on the login PATH; when
/// that is the npm launcher, the native binary in its platform package
/// beside it; else the launcher itself (it needs Node).
pub fn resolve_codex() -> Result<Launch, String> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_CODEX_PATH").filter(|p| !p.is_empty()) {
        return Ok(Launch { program: PathBuf::from(path), args: Vec::new(), notice: None });
    }
    let found = find_on_path("codex").ok_or_else(|| "Codex isn’t installed. Install the Codex CLI and make sure `codex` is on your PATH, then check again.".to_owned())?;
    if !is_script(&found) {
        return Ok(Launch { program: found, args: Vec::new(), notice: None });
    }
    let script = std::fs::canonicalize(&found).unwrap_or(found.clone());
    let (package, triple) = codex_platform();
    // `<prefix>/@openai/codex/bin/codex.js` → its package's node_modules, or hoisted beside it.
    if let Some(root) = script.parent().and_then(Path::parent) {
        for candidate in [
            root.join("node_modules/@openai").join(package),
            root.parent().map(|scope| scope.join(package)).unwrap_or_default(),
        ] {
            let binary = candidate.join("vendor").join(triple).join("bin/codex");
            if binary.is_file() {
                return Ok(Launch { program: binary, args: Vec::new(), notice: None });
            }
        }
    }
    Ok(Launch { program: found, args: Vec::new(), notice: Some("Codex is starting through its Node launcher, which is slower.".into()) })
}

/// Claude Code (D3): `NOTOLIBRA_CLAUDE_PATH`, else `claude` on the login
/// PATH. It is a native (Bun-compiled) binary; no Node is needed.
pub fn resolve_claude() -> Result<Launch, String> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_CLAUDE_PATH").filter(|p| !p.is_empty()) {
        return Ok(Launch { program: PathBuf::from(path), args: Vec::new(), notice: None });
    }
    let found = find_on_path("claude").ok_or_else(|| "Claude Code isn’t installed. Install it (for example `npm install -g @anthropic-ai/claude-code`) and make sure `claude` is on your PATH, then check again.".to_owned())?;
    Ok(Launch { program: found, args: Vec::new(), notice: None })
}

/// A running CLI in its own process group.
pub struct Process {
    child: Mutex<Option<Child>>,
    pub pid: u32,
    /// The latest error lines from stderr (Codex logs there).
    pub recent_errors: Arc<Mutex<Vec<String>>>,
}

pub struct Spawned {
    pub process: Arc<Process>,
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
}

/// Spawns `launch` with `args` in `cwd`. Stderr is drained on its own
/// thread; `classify` keeps the lines worth showing.
pub fn spawn(launch: &Launch, args: &[&str], cwd: &Path, env: &[(&str, &str)], classify: fn(&str) -> Option<String>) -> Result<Spawned, String> {
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .args(args)
        .current_dir(cwd)
        .env("PATH", login_path())
        .env_remove("ELECTRON_RUN_AS_NODE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command.spawn().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => format!("{} isn’t installed or can’t be found.", launch.program.display()),
        _ => format!("Could not start {}: {error}", launch.program.display()),
    })?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    let recent = Arc::new(Mutex::new(Vec::new()));
    let sink = recent.clone();
    std::thread::Builder::new()
        .name("chat-stderr".into())
        .spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if let Some(error) = classify(&line) {
                    let mut recent = sink.lock().unwrap();
                    recent.push(error);
                    if recent.len() > 5 {
                        recent.remove(0);
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    let pid = child.id();
    Ok(Spawned { process: Arc::new(Process { child: Mutex::new(Some(child)), pid, recent_errors: recent }), stdin, stdout })
}

impl Process {
    /// The exit status if it has exited.
    pub fn exit_code(&self) -> Option<Option<i32>> {
        let mut guard = self.child.lock().unwrap();
        let child = guard.as_mut()?;
        child.try_wait().ok().flatten().map(|status| status.code())
    }

    /// Stops the group: (stdin is already closed by the caller) a grace
    /// period, then SIGTERM, then SIGKILL 2 s later. Runs on the caller's thread.
    pub fn stop(&self, grace: Duration) {
        let Some(mut child) = self.child.lock().unwrap().take() else { return };
        let wait = |child: &mut Child, limit: Duration| {
            let started = Instant::now();
            while started.elapsed() < limit {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        };
        if wait(&mut child, grace) {
            return;
        }
        let group = -(self.pid as i32);
        unsafe { libc::kill(group, libc::SIGTERM) };
        if !wait(&mut child, Duration::from_secs(2)) {
            unsafe { libc::kill(group, libc::SIGKILL) };
            let _ = child.wait();
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.lock().unwrap().take()
            && matches!(child.try_wait(), Ok(None))
        {
            unsafe { libc::kill(-(self.pid as i32), libc::SIGKILL) };
            let _ = child.wait();
        }
    }
}

/// Codex logs through stderr; only unexpected ERROR lines matter to the
/// user (`stderrError`, after T3 `classifyCodexStderrLine`).
pub fn codex_stderr(raw: &str) -> Option<String> {
    let line = strip_ansi(raw);
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    // `2026-09-26T10:00:00Z ERROR codex_core: message`
    let mut parts = line.splitn(4, char::is_whitespace);
    let (stamp, level, target, rest) = (parts.next(), parts.next(), parts.next(), parts.next());
    let structured = stamp.is_some_and(|s| s.len() >= 10 && s.as_bytes()[4] == b'-' && s.contains('T'))
        && matches!(level, Some("TRACE" | "DEBUG" | "INFO" | "WARN" | "ERROR"))
        && target.is_some_and(|t| t.ends_with(':'));
    if structured {
        if level != Some("ERROR") {
            return None;
        }
        let message = rest.unwrap_or("").trim();
        if message.contains("state db missing rollout path") || message.contains("state db record_discrepancy") {
            return None;
        }
        return Some(message.to_owned());
    }
    Some(line.to_owned())
}

/// Claude Code writes only problems to stderr in print mode (a session it
/// can't find, an option it doesn't know); every line is kept.
pub fn claude_stderr(raw: &str) -> Option<String> {
    Some(strip_ansi(raw).trim().to_owned()).filter(|line| !line.is_empty())
}

fn strip_ansi(raw: &str) -> String {
    let mut line = String::new();
    let mut chars = raw.chars().peekable();
    // Strip ANSI colour codes.
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
            continue;
        }
        line.push(c);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_unexpected_stderr_errors() {
        assert_eq!(codex_stderr("2026-09-26T10:00:00Z INFO codex_core: starting"), None);
        assert_eq!(codex_stderr("2026-09-26T10:00:00Z ERROR codex_core: state db missing rollout path for thread"), None);
        assert_eq!(codex_stderr("2026-09-26T10:00:00Z ERROR codex_core: network failure").as_deref(), Some("network failure"));
        assert_eq!(codex_stderr("\u{1b}[31mpanic\u{1b}[0m").as_deref(), Some("panic"));
    }
}
