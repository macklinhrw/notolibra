//! What Vim mode keeps for the whole app rather than for one editor
//! (docs/keymaps.md → Vim mode in editors; docs/native-editor.md → Vim
//! engine), as one Vim keeps it for all its buffers:
//!
//! - **Registers.** Every editor's engine uses one [`RegisterStore`]:
//!   `"ayy` in a note puts with `"ap` in Code or the chat composer. (The
//!   clipboard, the unnamed register, was already shared.)
//! - **Options.** What `:set` changes (`tw`, `ic`, `scs`, `js`) applies to
//!   every editor and is saved in `vim.json` in the support folder.
//! - **Global marks** `A`–`Z` (`mA`, `'A`), saved in `vim.json`: a file and
//!   a line and column in it. Jumping to one in another file opens it.
//! - **The shell** for `:!`, `:r !cmd` and filters: the user's shell
//!   (`$SHELL -c`, never interactive), in the vault folder, with standard
//!   input from the filtered lines or nothing, stopped after
//!   [`SHELL_TIMEOUT`].
//!
//! Editors call [`prepare`] before their engine runs and [`settle`] after.

use editor_core::vim::{RegisterStore, Vim, VimOptions};
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a shell command may run.
pub const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
/// Output kept from a shell command (the rest is cut, with a note).
const OUTPUT_LIMIT: usize = 1 << 20;

/// A global mark: a file, and a line (1-based) and byte column in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalMark {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
}

#[derive(Default)]
struct Saved {
    loaded: bool,
    options: VimOptions,
    marks: Vec<(char, GlobalMark)>,
}

thread_local! {
    static REGISTERS: RegisterStore = RegisterStore::default();
    static SAVED: RefCell<Saved> = RefCell::new(Saved::default());
}

fn file() -> Option<PathBuf> {
    crate::vaults::support_dir().map(|dir| dir.join("vim.json"))
}

fn with_saved<T>(f: impl FnOnce(&mut Saved) -> T) -> T {
    SAVED.with_borrow_mut(|saved| {
        if !saved.loaded {
            saved.loaded = true;
            if let Some(text) = file().and_then(|p| std::fs::read_to_string(p).ok()) {
                let (options, marks) = parse(&text);
                saved.options = options;
                saved.marks = marks;
            }
        }
        f(saved)
    })
}

/// `vim.json`'s options and marks; what is missing or wrong is left at its
/// default.
fn parse(text: &str) -> (VimOptions, Vec<(char, GlobalMark)>) {
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    let mut options = VimOptions::default();
    if let Some(o) = value.get("options") {
        let flag = |name: &str, default: bool| o.get(name).and_then(Value::as_bool).unwrap_or(default);
        options.ignore_case = flag("ignoreCase", options.ignore_case);
        options.smart_case = flag("smartCase", options.smart_case);
        options.join_spaces = flag("joinSpaces", options.join_spaces);
        if let Some(tw) = o.get("textWidth").and_then(Value::as_u64) {
            options.text_width = tw as usize;
        }
    }
    let mut marks = Vec::new();
    if let Some(Value::Object(map)) = value.get("marks") {
        for (name, mark) in map {
            let mut chars = name.chars();
            let (Some(name), None) = (chars.next(), chars.next()) else { continue };
            if !name.is_ascii_uppercase() {
                continue;
            }
            let (Some(path), Some(line), Some(column)) = (
                mark.get("path").and_then(Value::as_str),
                mark.get("line").and_then(Value::as_u64),
                mark.get("column").and_then(Value::as_u64),
            ) else {
                continue;
            };
            marks.push((name, GlobalMark { path: PathBuf::from(path), line: line as usize, column: column as usize }));
        }
    }
    marks.sort_by_key(|(name, _)| *name);
    (options, marks)
}

fn render(options: &VimOptions, marks: &[(char, GlobalMark)]) -> String {
    let mut map = Map::new();
    for (name, mark) in marks {
        map.insert(name.to_string(), json!({ "path": mark.path.to_string_lossy(), "line": mark.line, "column": mark.column }));
    }
    let value = json!({
        "options": { "textWidth": options.text_width, "ignoreCase": options.ignore_case, "smartCase": options.smart_case, "joinSpaces": options.join_spaces },
        "marks": Value::Object(map),
    });
    serde_json::to_string_pretty(&value).unwrap_or_default() + "\n"
}

fn save(saved: &Saved) {
    let Some(path) = file() else { return };
    if let Err(error) = std::fs::write(&path, render(&saved.options, &saved.marks)) {
        log::warn!("vim: could not save {}: {error}", path.display());
    }
}

/// The registers every editor shares.
pub fn registers() -> RegisterStore {
    REGISTERS.with(Clone::clone)
}

/// The options `:set` last chose, in any editor.
pub fn options() -> VimOptions {
    with_saved(|saved| saved.options.clone())
}

/// Before an engine runs: the app's registers and options.
pub fn prepare(vim: &mut Vim) {
    let store = registers();
    if !vim.register_store().same(&store) {
        vim.share_registers(&store);
    }
    let options = options();
    if *vim.options() != options {
        vim.set_options(options);
    }
}

/// After an engine ran: an option its `:set` changed becomes the app's.
pub fn settle(vim: &Vim) {
    let options = vim.options();
    with_saved(|saved| {
        if saved.options != *options {
            saved.options = options.clone();
            save(saved);
        }
    });
}

/// Global mark `name` (`A`–`Z`).
pub fn mark(name: char) -> Option<GlobalMark> {
    with_saved(|saved| saved.marks.iter().find(|(n, _)| *n == name).map(|(_, m)| m.clone()))
}

/// Sets global mark `name`, and saves the marks.
pub fn set_mark(name: char, mark: GlobalMark) {
    with_saved(|saved| {
        saved.marks.retain(|(n, _)| *n != name);
        saved.marks.push((name, mark));
        saved.marks.sort_by_key(|(n, _)| *n);
        save(saved);
    });
}

/// Every global mark, for verification runs.
pub fn marks_for_test() -> Vec<(char, GlobalMark)> {
    with_saved(|saved| saved.marks.clone())
}

/// The byte offset of `line` (1-based) and byte `column` in `text`,
/// clamped to the text and to a character boundary.
pub fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let start = if line <= 1 { 0 } else { text.match_indices('\n').nth(line - 2).map(|(i, _)| i + 1).unwrap_or(text.len()) };
    let end = text[start..].find('\n').map(|i| start + i).unwrap_or(text.len());
    let mut at = (start + column).min(end);
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

// ---- paths ----

/// The vault folder (the shell's folder, and where a composer's `:r` file
/// is looked for).
pub fn vault(cx: &gpui_kit::App) -> Option<PathBuf> {
    Some(crate::host::current()?.vault(cx))
}

/// A file named in `:e` or `:r`: `~/…`, an absolute path, or relative to
/// `base` (the current file's folder, else the vault).
pub fn resolve(path: &str, base: &Path) -> PathBuf {
    let path = path.trim();
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    let path = Path::new(path);
    if path.is_absolute() { path.to_path_buf() } else { base.join(path) }
}

// ---- the shell ----

/// The user's login shell (`$SHELL`), else zsh.
fn shell() -> PathBuf {
    std::env::var_os("SHELL").filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/bin/zsh"))
}

/// Runs `command` with the user's shell (`$SHELL -c`: never interactive,
/// so no prompt or rc file waits for input) in `cwd`, with `input` on its
/// standard input (or none), for at most `timeout`. Its standard output,
/// or why it failed: its standard error and exit status, or the timeout.
/// Blocking: run it off the UI thread ([`spawn_shell`]).
pub fn run_shell(command: &str, input: Option<&str>, cwd: &Path, timeout: Duration) -> Result<String, String> {
    let mut child = std::process::Command::new(shell())
        .arg("-c")
        .arg(command)
        .current_dir(cwd)
        .env("TERM", "dumb")
        .stdin(if input.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("E282: Cannot run the shell ({}): {error}", shell().display()))?;
    if let (Some(text), Some(mut stdin)) = (input.map(str::to_owned), child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    let reader = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.by_ref().take(OUTPUT_LIMIT as u64 + 1).read_to_end(&mut out);
            }
            out
        })
    };
    let stdout = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let stderr = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "E: `{command}` was stopped after {} s (commands run without a terminal, so nothing can answer a prompt)",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(error) => return Err(format!("E: `{command}`: {error}")),
        }
    };
    let mut out = String::from_utf8_lossy(&stdout.join().unwrap_or_default()).into_owned();
    let err = String::from_utf8_lossy(&stderr.join().unwrap_or_default()).into_owned();
    if out.len() > OUTPUT_LIMIT {
        let mut at = OUTPUT_LIMIT;
        while !out.is_char_boundary(at) {
            at -= 1;
        }
        out.truncate(at);
    }
    if status.success() {
        Ok(out)
    } else {
        let code = status.code().map(|c| c.to_string()).unwrap_or_else(|| "a signal".into());
        let detail = err.trim();
        Err(if detail.is_empty() { format!("shell returned {code}") } else { format!("shell returned {code}: {detail}") })
    }
}

/// [`run_shell`] off the UI thread, in the vault folder; `done` hears the
/// result on the view.
pub fn spawn_shell<T: 'static>(
    command: String,
    input: Option<String>,
    cwd: PathBuf,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<T>,
    done: impl FnOnce(&mut T, Result<String, String>, &mut gpui_kit::Window, &mut gpui_kit::Context<T>) + 'static,
) {
    log::info!("vim: running `{command}` in {}", cwd.display());
    let task = cx.background_executor().spawn(async move { run_shell(&command, input.as_deref(), &cwd, SHELL_TIMEOUT) });
    cx.spawn_in(window, async move |this, cx| {
        let result = task.await;
        let _ = this.update_in(cx, |this, window, cx| done(this, result, window, cx));
    })
    .detach();
}

/// A shell command's output for the screen: its lines, without the last
/// line break.
pub fn output_lines(output: &str) -> Vec<String> {
    let trimmed = output.strip_suffix('\n').unwrap_or(output);
    if trimmed.is_empty() { Vec::new() } else { trimmed.lines().map(str::to_owned).collect() }
}

#[cfg(test)]
mod tests {
    use super::{GlobalMark, offset_of, output_lines, parse, render, resolve, run_shell};
    use editor_core::vim::VimOptions;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    #[test]
    fn options_and_marks_round_trip() {
        let options = VimOptions { text_width: 72, ignore_case: false, ..VimOptions::default() };
        let marks = vec![('A', GlobalMark { path: PathBuf::from("/v/a.md"), line: 3, column: 4 })];
        let (o, m) = parse(&render(&options, &marks));
        assert_eq!(o, options);
        assert_eq!(m, marks);
        // Junk keeps the defaults; lowercase or long names are no global marks.
        let (o, m) = parse(r#"{"options":{"textWidth":"x"},"marks":{"a":{"path":"/x","line":1,"column":0},"AB":{}}}"#);
        assert_eq!(o, VimOptions::default());
        assert!(m.is_empty());
    }

    #[test]
    fn offsets_of_lines_and_columns() {
        let text = "alpha\nbéta\n\ngamma";
        assert_eq!(offset_of(text, 1, 0), 0);
        assert_eq!(offset_of(text, 2, 1), 7);
        // Inside `é`: back to its start; past the line: its end.
        assert_eq!(offset_of(text, 2, 2), 7);
        assert_eq!(offset_of(text, 2, 99), 11);
        assert_eq!(offset_of(text, 3, 5), 12);
        assert_eq!(offset_of(text, 9, 0), text.len());
    }

    #[test]
    fn paths_resolve_from_the_files_folder() {
        assert_eq!(resolve("b.md", Path::new("/v/notes")), PathBuf::from("/v/notes/b.md"));
        assert_eq!(resolve("/etc/hosts", Path::new("/v")), PathBuf::from("/etc/hosts"));
        assert!(resolve("~/x", Path::new("/v")).ends_with("x"));
    }

    #[test]
    fn the_shell_runs_filters_fails_and_times_out() {
        let dir = std::env::temp_dir();
        assert_eq!(run_shell("printf 'b\\na\\n' | sort", None, &dir, Duration::from_secs(5)).as_deref(), Ok("a\nb\n"));
        assert_eq!(run_shell("tr a-z A-Z", Some("abc\n"), &dir, Duration::from_secs(5)).as_deref(), Ok("ABC\n"));
        assert!(run_shell("echo oops >&2; exit 3", None, &dir, Duration::from_secs(5)).unwrap_err().contains("3: oops"));
        // Nothing waits on a prompt: standard input is closed, and a slow
        // command is stopped.
        assert_eq!(run_shell("read x; echo \"[$x]\"", None, &dir, Duration::from_secs(5)).as_deref(), Ok("[]\n"));
        assert!(run_shell("sleep 5", None, &dir, Duration::from_millis(200)).unwrap_err().contains("stopped"));
        assert_eq!(output_lines("a\nb\n"), vec!["a", "b"]);
        assert!(output_lines("").is_empty());
    }
}
