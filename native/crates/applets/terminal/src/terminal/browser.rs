//! Web pages a terminal's programs open go to the app's browser, as a
//! clicked link in the output does (Macklin, October 22, 2026: a command
//! "opens in my default browser, but we should make it so it opens instead
//! in the app browser itself").
//!
//! Each terminal listens on a socket of its own
//! (`$TMPDIR/notolibra-<pid>-<n>.sock`, named in the shell's
//! `NOTOLIBRA_BROWSER_SOCKET`). Two small scripts in `<support>/terminal/bin`
//! write a URL to it:
//! - `notolibra-browser`, the shell's `BROWSER`, which `gh`, Vite, Python's
//!   `webbrowser` and others read. Local pages (`file://`) go to the app
//!   too: Jupyter opens its server through a redirect page in its runtime
//!   folder (Macklin, October 27, 2026: `jupyter notebook` "should always
//!   open the browser applet");
//! - `open`, first on the shell's `PATH`, for programs that run macOS's
//!   `open` (Node's `open` package, Go's `pkg/browser`). Only `open <url>`
//!   with one http(s) URL goes to the app; anything else, and any URL the
//!   app doesn't take, is `/usr/bin/open`'s.
//!
//! A zsh login shell's `/etc/zprofile` reorders `PATH` (`path_helper`), and
//! the user's own startup files may too, so zsh starts with `ZDOTDIR` at
//! `<support>/terminal/zsh`, whose `.zshenv` (after Ghostty's shell
//! integration) puts the user's `ZDOTDIR` back, runs their `.zshenv`, and
//! moves `bin` to the front of `PATH` just before the first prompt. Programs
//! that ask Launch Services directly (Rust's `webbrowser`, AppleScript's
//! `open location`) still use the system's browser.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// The shell's `BROWSER`.
const BROWSER: &str = r#"#!/bin/sh
# Notolibra's terminal (crates/app/src/terminal/browser.rs): a web page
# opens in the app's browser, else the system's.
for url in "$@"; do
  if [ -n "$NOTOLIBRA_BROWSER_SOCKET" ] && [ -S "$NOTOLIBRA_BROWSER_SOCKET" ]; then
    reply=$(printf '%s\n' "$url" | /usr/bin/nc -U "$NOTOLIBRA_BROWSER_SOCKET" 2>/dev/null)
    [ "$reply" = ok ] && continue
  fi
  /usr/bin/open "$url"
done
"#;

/// `open`, ahead of `/usr/bin/open`.
const OPEN: &str = r#"#!/bin/sh
# Notolibra's terminal (crates/app/src/terminal/browser.rs): `open <url>`
# opens a web page in the app's browser; everything else is macOS's `open`.
if [ "$#" -eq 1 ] && [ -n "$NOTOLIBRA_BROWSER_SOCKET" ] && [ -S "$NOTOLIBRA_BROWSER_SOCKET" ]; then
  case "$1" in
    http://*|https://*)
      reply=$(printf '%s\n' "$1" | /usr/bin/nc -U "$NOTOLIBRA_BROWSER_SOCKET" 2>/dev/null)
      [ "$reply" = ok ] && exit 0
      ;;
  esac
fi
exec /usr/bin/open "$@"
"#;

/// zsh's `.zshenv` while `ZDOTDIR` is the app's.
const ZSHENV: &str = r#"# Notolibra's terminal (crates/app/src/terminal/browser.rs): the user's
# own startup files, then the app's `open` first on PATH before the first
# prompt, once /etc/zprofile and the user's files have set PATH.
if [[ -n "${NOTOLIBRA_ZDOTDIR+X}" ]]; then
  export ZDOTDIR="$NOTOLIBRA_ZDOTDIR"
  unset NOTOLIBRA_ZDOTDIR
else
  unset ZDOTDIR
fi
if [[ -r "${ZDOTDIR:-$HOME}/.zshenv" ]]; then
  source "${ZDOTDIR:-$HOME}/.zshenv"
fi
if [[ -n "$NOTOLIBRA_TERMINAL_BIN" ]]; then
  _notolibra_path() {
    path=("$NOTOLIBRA_TERMINAL_BIN" ${path:#${(b)NOTOLIBRA_TERMINAL_BIN}})
    precmd_functions=(${precmd_functions:#_notolibra_path})
    unfunction _notolibra_path
  }
  typeset -ga precmd_functions
  precmd_functions+=(_notolibra_path)
fi
"#;

/// The scripts' folders, written once a run: `(bin, zsh)`.
fn folders() -> Option<&'static (PathBuf, PathBuf)> {
    static FOLDERS: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();
    FOLDERS
        .get_or_init(|| {
            let root = crate::vaults::support_dir()?.join("terminal");
            let (bin, zsh) = (root.join("bin"), root.join("zsh"));
            let write = |path: &Path, text: &str, mode: u32| -> std::io::Result<()> {
                std::fs::create_dir_all(path.parent().unwrap())?;
                if std::fs::read_to_string(path).ok().as_deref() != Some(text) {
                    std::fs::write(path, text)?;
                }
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            };
            let written = write(&bin.join("notolibra-browser"), BROWSER, 0o755)
                .and_then(|_| write(&bin.join("open"), OPEN, 0o755))
                .and_then(|_| write(&zsh.join(".zshenv"), ZSHENV, 0o644));
            match written {
                Ok(()) => Some((bin, zsh)),
                Err(error) => {
                    eprintln!("terminal: can't write the browser scripts: {error}");
                    None
                }
            }
        })
        .as_ref()
}

/// A terminal's socket, listening until it drops.
pub struct Bridge {
    path: PathBuf,
    closed: Arc<AtomicBool>,
}

impl Bridge {
    /// Listens for URLs, handing each web or local page to `open` (on the
    /// listener's thread).
    pub fn start(open: impl Fn(String) + Send + 'static) -> std::io::Result<Bridge> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("notolibra-{}-{}.sock", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        std::thread::Builder::new().name("terminal-browser".into()).spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(stream) = stream {
                    answer(stream, &open);
                }
            }
        })?;
        Ok(Bridge { path, closed })
    }

    /// What the shell needs: the socket, `BROWSER`, and `open` first on
    /// `PATH` (for zsh, through its startup files).
    pub fn environment(&self, shell: &Path) -> Vec<(String, String)> {
        let Some((bin, zsh)) = folders() else { return Vec::new() };
        let bin_text = bin.to_string_lossy().into_owned();
        let path = std::env::var("PATH").unwrap_or_default();
        let mut env = vec![
            ("NOTOLIBRA_BROWSER_SOCKET".into(), self.path.to_string_lossy().into_owned()),
            ("BROWSER".into(), bin.join("notolibra-browser").to_string_lossy().into_owned()),
            ("PATH".into(), if path.is_empty() { bin_text.clone() } else { format!("{bin_text}:{path}") }),
        ];
        if shell.file_name().is_some_and(|name| name == "zsh") {
            env.push(("NOTOLIBRA_TERMINAL_BIN".into(), bin_text));
            // The user's own ZDOTDIR (not this app's, from a shell in it).
            if let Some(own) = std::env::var_os("ZDOTDIR").filter(|own| Path::new(own) != zsh.as_path()) {
                env.push(("NOTOLIBRA_ZDOTDIR".into(), own.to_string_lossy().into_owned()));
            }
            env.push(("ZDOTDIR".into(), zsh.to_string_lossy().into_owned()));
        }
        env
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        // Wakes the listener's thread to see it.
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Reads one URL (a line) and answers `ok` when it is opened, else `no`.
fn answer(stream: UnixStream, open: &impl Fn(String)) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    let _ = BufReader::new((&stream).take(64 * 1024)).read_line(&mut line);
    let url = line.trim();
    // `open` sends only http(s); `BROWSER` may send a local page.
    let web = url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "file"));
    if web {
        open(url.to_owned());
    }
    let _ = (&stream).write_all(if web { b"ok\n" } else { b"no\n" });
}
