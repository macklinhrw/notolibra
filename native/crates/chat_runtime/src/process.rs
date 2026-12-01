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
        command
            .args(["-ilc", &format!("printf '%s' '{marker}'; printenv PATH; printf '%s' '{marker}'")])
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        if let Some(output) = run_with_timeout(command, Duration::from_secs(4)) {
            let text = String::from_utf8_lossy(&output);
            if let Some(found) = text.split(marker).nth(1) {
                entries.extend(found.trim().split(':').map(str::to_owned));
            }
        }
        entries.extend(std::env::var("PATH").unwrap_or_default().split(':').map(str::to_owned));
        for extra in [
            format!("{home}/.local/bin"),
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
            format!("{home}/.npm-global/bin"),
            format!("{home}/.bun/bin"),
        ] {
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
    let found = find_on_path("codex").ok_or_else(|| {
        "Codex isn’t installed. Install the Codex CLI and make sure `codex` is on your PATH, then check again.".to_owned()
    })?;
    if !is_script(&found) {
        return Ok(Launch { program: found, args: Vec::new(), notice: None });
    }
    let script = std::fs::canonicalize(&found).unwrap_or(found.clone());
    let (package, triple) = codex_platform();
    // `<prefix>/@openai/codex/bin/codex.js` → its package's node_modules, or hoisted beside it.
    if let Some(root) = script.parent().and_then(Path::parent) {
        for candidate in
            [root.join("node_modules/@openai").join(package), root.parent().map(|scope| scope.join(package)).unwrap_or_default()]
        {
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

pub fn resolve_opencode() -> Result<Launch, String> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_OPENCODE_PATH").filter(|p| !p.is_empty()) {
        return Ok(Launch { program: PathBuf::from(path), args: Vec::new(), notice: None });
    }
    // Tests and hidden checks run fake CLIs; they never start the real
    // OpenCode (its server and the user's providers) unless asked to.
    if ["NOTOLIBRA_CODEX_PATH", "NOTOLIBRA_CLAUDE_PATH"].iter().any(|v| std::env::var_os(v).is_some_and(|p| !p.is_empty())) {
        return Err(
            "OpenCode isn’t used while the Codex or Claude Code path is overridden (NOTOLIBRA_OPENCODE_PATH chooses one).".to_owned()
        );
    }
    let found = find_on_path("opencode").ok_or_else(|| "OpenCode isn’t installed. Install it (for example `npm install -g opencode-ai`, or `brew install sst/tap/opencode`), sign it in to OpenRouter with `opencode auth login`, then check again.".to_owned())?;
    Ok(Launch { program: found, args: Vec::new(), notice: None })
}

/// Antigravity (D16): `NOTOLIBRA_ANTIGRAVITY_PATH`, else `agy` on the login
/// PATH (Homebrew's cask and Google's installer both put it there).
pub fn resolve_antigravity() -> Result<Launch, String> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_ANTIGRAVITY_PATH").filter(|p| !p.is_empty()) {
        return Ok(Launch { program: PathBuf::from(path), args: Vec::new(), notice: None });
    }
    // Tests and hidden checks run fake CLIs; they never start the real
    // agy (and the user's Google sign-in) unless asked to.
    if ["NOTOLIBRA_CODEX_PATH", "NOTOLIBRA_CLAUDE_PATH"].iter().any(|v| std::env::var_os(v).is_some_and(|p| !p.is_empty())) {
        return Err(
            "Antigravity isn’t used while the Codex or Claude Code path is overridden (NOTOLIBRA_ANTIGRAVITY_PATH chooses one).".to_owned(),
        );
    }
    let found = find_on_path("agy").ok_or_else(|| "Antigravity isn’t installed. Install Google Antigravity’s CLI (for example `brew install --cask antigravity`), sign in by running `agy`, then check again.".to_owned())?;
    Ok(Launch { program: found, args: Vec::new(), notice: None })
}

/// A running CLI in its own process group.
pub struct Process {
    child: Mutex<Option<Child>>,
    pub pid: u32,
    /// The latest error lines from stderr (Codex logs there).
    pub recent_errors: Arc<Mutex<Vec<String>>>,
    /// Our end of the group's watchdog pipe: when it closes (this
    /// process stopped, or the app quit or crashed) the group is stopped.
    watch: Mutex<Option<std::os::fd::OwnedFd>>,
}

/// Variables a Claude Code session exports to what it runs (T3 `47f2c8d29`,
/// `ClaudeHome.ts`): a `claude` started with them acts as part of that
/// session (its id, messaging socket and token, effort). The app may be
/// launched from a Claude Code terminal, so they never reach a chat.
pub const CLAUDE_HOST_SESSION_VARIABLES: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
];

/// The environment every agent CLI starts with: the login PATH, without
/// Electron's run-as-Node switch or a host Claude session's variables.
pub fn clean_env(command: &mut Command) {
    command.env("PATH", login_path()).env_remove("ELECTRON_RUN_AS_NODE");
    for name in CLAUDE_HOST_SESSION_VARIABLES {
        command.env_remove(name);
    }
    // An Antigravity session's own variables (the app may be started from
    // an agy terminal): a chat's agy would take itself for part of it.
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|n| n.starts_with("ANTIGRAVITY_")) {
            command.env_remove(name);
        }
    }
}

/// The group's watchdog (T3 `5ffe04593`, `CLAUDE_GROUP_WATCH_SCRIPT`): a
/// shell starts a watcher in the background, then becomes the CLI. The
/// watcher reads fd 3, a pipe only the app holds; at its end (the app
/// stopped the process, quit or crashed) it stops the whole group, TERM
/// then KILL. The CLI finishes its turn after its pipes close, so without
/// this an agent outlives the app and writes the session it resumes next.
const WATCH_SCRIPT: &str =
    "{ trap '' TERM; read -r _ <&3; kill -TERM 0; sleep 5; kill -KILL 0; } </dev/null >/dev/null 2>&1 &\nexec \"$@\" 3<&-";

/// A command under the group watchdog: spawn it, then drop `read`
/// (the child has its own copy); keep `write` while the group may run.
pub struct Watched {
    pub command: Command,
    pub read: std::os::fd::OwnedFd,
    pub write: std::os::fd::OwnedFd,
}

/// `program args` under the group watchdog, in a group of its own.
pub fn watched(program: &Path, args: &[String]) -> std::io::Result<Watched> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let mut fds = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    // Neither end leaks into other children; the read end becomes fd 3 in this one only.
    for fd in [&read, &write] {
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(WATCH_SCRIPT).arg("notolibra-agent").arg(program).args(args).process_group(0);
    let raw = read.as_raw_fd();
    unsafe {
        command.pre_exec(move || {
            // dup2 clears close-on-exec on the copy (and does nothing when it is fd 3 already).
            if raw == 3 {
                libc::fcntl(3, libc::F_SETFD, 0);
            } else if libc::dup2(raw, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(Watched { command, read, write })
}

/// Groups of agent processes still running: leader pid and owner.
static LIVE: Mutex<Vec<(u32, u64)>> = Mutex::new(Vec::new());

std::thread_local! {
    /// Who processes spawned on this thread belong to (a `ChatService`'s
    /// session threads set it; 0: nobody in particular).
    static OWNER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Processes spawned on this thread from now on belong to `owner`.
pub fn set_owner(owner: u64) {
    OWNER.with(|o| o.set(owner));
}

/// A new owner id for [`set_owner`] and [`stop_all`].
pub fn new_owner() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

/// Stops every agent group of `owner` still running (the app quits): TERM
/// at once, then waits up to `grace` for their owners to see them exit,
/// then KILL.
pub fn stop_all(owner: u64, grace: Duration) {
    let groups: Vec<u32> = LIVE.lock().unwrap().iter().filter(|(_, o)| *o == owner).map(|(pid, _)| *pid).collect();
    for pid in &groups {
        unsafe { libc::kill(-(*pid as i32), libc::SIGTERM) };
    }
    let started = Instant::now();
    while started.elapsed() < grace && groups.iter().any(|pid| is_live(*pid)) {
        std::thread::sleep(Duration::from_millis(10));
    }
    for pid in groups.iter().filter(|pid| is_live(**pid)) {
        unsafe { libc::kill(-(*pid as i32), libc::SIGKILL) };
    }
}

/// Whether a group is still registered as running.
pub fn is_live(pid: u32) -> bool {
    LIVE.lock().unwrap().iter().any(|(p, _)| *p == pid)
}

pub struct Spawned {
    pub process: Arc<Process>,
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
}

/// Spawns `launch` with `args` in `cwd`. Stderr is drained on its own
/// thread; `classify` keeps the lines worth showing.
pub fn spawn(
    launch: &Launch,
    args: &[&str],
    cwd: &Path,
    env: &[(&str, &str)],
    classify: fn(&str) -> Option<String>,
) -> Result<Spawned, String> {
    // The shell would report a missing program only by its exit; say so as before.
    if launch.program.components().count() > 1 && !launch.program.exists() {
        return Err(format!("{} isn’t installed or can’t be found.", launch.program.display()));
    }
    let all: Vec<String> = launch.args.iter().cloned().chain(args.iter().map(|a| (*a).to_owned())).collect();
    let Watched { mut command, read, write: watch } =
        watched(&launch.program, &all).map_err(|e| format!("Could not start {}: {e}", launch.program.display()))?;
    command.current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    clean_env(&mut command);
    for (key, value) in env {
        command.env(key, value);
    }
    let result = command.spawn();
    drop(read);
    let mut child = result.map_err(|error| match error.kind() {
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
        .spawn(move || drain_stderr(stderr, classify, &sink))
        .map_err(|e| e.to_string())?;
    let pid = child.id();
    LIVE.lock().unwrap().push((pid, OWNER.with(|o| o.get())));
    Ok(Spawned {
        process: Arc::new(Process { child: Mutex::new(Some(child)), pid, recent_errors: recent, watch: Mutex::new(Some(watch)) }),
        stdin,
        stdout,
    })
}

/// Reads stderr to its end, line by line and lossily: a byte that isn't
/// UTF-8 (an MCP server's or a hook's output) never stops the reading, so
/// the CLI never blocks on a full pipe. Keeps the last 5 lines worth showing.
pub fn drain_stderr(stderr: impl std::io::Read, classify: fn(&str) -> Option<String>, recent: &Mutex<Vec<String>>) {
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        let text = String::from_utf8_lossy(&line);
        if let Some(error) = classify(text.trim_end_matches(['\n', '\r'])) {
            let mut recent = recent.lock().unwrap();
            recent.push(error);
            if recent.len() > 5 {
                recent.remove(0);
            }
        }
    }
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
    /// The group is signalled even when the leader exits within the grace:
    /// background shells and MCP servers it left behind stop too (T3
    /// `1aa717967`).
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
        let group = -(self.pid as i32);
        if !wait(&mut child, grace) {
            unsafe { libc::kill(group, libc::SIGTERM) };
            if !wait(&mut child, Duration::from_secs(2)) {
                unsafe { libc::kill(group, libc::SIGKILL) };
                let _ = child.wait();
            }
        }
        // What is left of the group (the leader has exited, so its id can't be reused while members remain).
        unsafe { libc::kill(group, libc::SIGTERM) };
        self.watch.lock().unwrap().take();
        LIVE.lock().unwrap().retain(|(pid, _)| *pid != self.pid);
    }

    /// Closes our end of the watchdog pipe, as quitting or crashing would.
    pub fn release_watch(&self) {
        self.watch.lock().unwrap().take();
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
        LIVE.lock().unwrap().retain(|(pid, _)| *pid != self.pid);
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

    fn alive(pid: i32) -> bool {
        // A zombie still answers kill(0); `ps` says whether it runs.
        let out = Command::new("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
        let stat = String::from_utf8_lossy(&out.stdout);
        !stat.trim().is_empty() && !stat.trim().starts_with('Z')
    }

    fn wait_for(limit: Duration, done: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < limit {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        done()
    }

    #[test]
    fn the_group_stops_when_the_app_lets_go_of_its_watchdog() {
        // A CLI that ignores its closed stdin and leaves a grandchild behind.
        let launch = Launch { program: "/bin/sh".into(), args: Vec::new(), notice: None };
        let pidfile = std::env::temp_dir().join(format!("watchdog-{}.pid", std::process::id()));
        let script = format!("sleep 60 & echo $! > {}; trap '' HUP; while true; do sleep 1; done", pidfile.display());
        let spawned = spawn(&launch, &["-c", &script], Path::new("/"), &[], claude_stderr).unwrap();
        let leader = spawned.process.pid as i32;
        assert!(wait_for(Duration::from_secs(5), || std::fs::read_to_string(&pidfile).is_ok_and(|p| !p.trim().is_empty())));
        let grandchild: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        drop(spawned.stdin);
        assert!(alive(leader) && alive(grandchild));
        // The app quits or crashes: its end of the pipe closes.
        spawned.process.release_watch();
        assert!(wait_for(Duration::from_secs(5), || !alive(grandchild)), "the grandchild outlived the app");
        assert!(wait_for(Duration::from_secs(5), || spawned.process.exit_code().is_some()), "the CLI outlived the app");
        let _ = std::fs::remove_file(pidfile);
    }

    #[test]
    fn stop_all_ends_every_group_at_once() {
        let launch = Launch { program: "/bin/sh".into(), args: Vec::new(), notice: None };
        // Ignores TERM's usual meaning for a while: only the group signal ends it.
        let owner = new_owner();
        set_owner(owner);
        let spawned = spawn(&launch, &["-c", "while true; do sleep 1; done"], Path::new("/"), &[], claude_stderr).unwrap();
        set_owner(0);
        let process = spawned.process.clone();
        let started = Instant::now();
        // Its owner is waiting in `stop` with a long grace, as a session does at quit.
        let session = std::thread::spawn(move || process.stop(Duration::from_secs(30)));
        std::thread::sleep(Duration::from_millis(100));
        stop_all(owner, Duration::from_secs(2));
        session.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!is_live(spawned.process.pid));
    }

    #[test]
    fn host_claude_session_variables_never_reach_an_agent() {
        let launch = Launch { program: "/usr/bin/env".into(), args: Vec::new(), notice: None };
        // SAFETY: only this test reads CLAUDE_CODE_SESSION_ID.
        unsafe { std::env::set_var("CLAUDE_CODE_SESSION_ID", "host-session") };
        let spawned = spawn(&launch, &[], Path::new("/"), &[], claude_stderr).unwrap();
        let mut out = String::new();
        std::io::Read::read_to_string(&mut { spawned.stdout }, &mut out).unwrap();
        assert!(out.contains("PATH="));
        assert!(!out.contains("CLAUDE_CODE_SESSION_ID"), "{out}");
    }

    #[test]
    fn stderr_that_isnt_utf8_is_still_drained() {
        let mut bytes = b"first\n\xff\xfe broken\n".to_vec();
        bytes.extend(std::iter::repeat_n(b'x', 200_000));
        bytes.extend(b"\nlast line\n");
        let recent = Mutex::new(Vec::new());
        drain_stderr(&bytes[..], claude_stderr, &recent);
        let lines = recent.lock().unwrap().clone();
        assert_eq!(lines.last().map(String::as_str), Some("last line"));
        assert!(lines.iter().any(|l| l.contains("broken")));
    }

    #[test]
    fn keeps_only_unexpected_stderr_errors() {
        assert_eq!(codex_stderr("2026-09-26T10:00:00Z INFO codex_core: starting"), None);
        assert_eq!(codex_stderr("2026-09-26T10:00:00Z ERROR codex_core: state db missing rollout path for thread"), None);
        assert_eq!(codex_stderr("2026-09-26T10:00:00Z ERROR codex_core: network failure").as_deref(), Some("network failure"));
        assert_eq!(codex_stderr("\u{1b}[31mpanic\u{1b}[0m").as_deref(), Some("panic"));
    }
}
