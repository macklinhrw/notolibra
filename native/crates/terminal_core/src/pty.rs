//! The shell's pseudo-terminal (what node-pty did for the Electron app, and
//! alacritty_terminal's `tty` until October 22, 2026): `openpty`, the shell
//! spawned as the session leader with the PTY as its controlling terminal,
//! and the window size (`TIOCSWINSZ`).

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

/// The PTY's size in cells and pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSize {
    pub columns: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl WindowSize {
    fn winsize(self) -> libc::winsize {
        libc::winsize {
            ws_row: self.lines,
            ws_col: self.columns,
            ws_xpixel: self.columns.saturating_mul(self.cell_width),
            ws_ypixel: self.lines.saturating_mul(self.cell_height),
        }
    }
}

fn cloexec(fd: i32) -> io::Result<()> {
    // SAFETY: `fd` is open and ours.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// What a shell needs: its program, arguments, folder and environment
/// (the app's own, less `unset`, plus `env`).
pub struct Spawn<'a> {
    pub program: &'a Path,
    pub args: &'a [String],
    pub cwd: &'a Path,
    pub env: &'a [(String, String)],
    pub unset: &'a [String],
    pub size: WindowSize,
}

/// Starts the shell in a new PTY: the PTY's main side and the child.
pub fn spawn(spawn: &Spawn) -> io::Result<(File, Child)> {
    let (main, sub) = {
        // macOS's `openpty` names the new PTY through `ptsname`'s static
        // buffer, so two at once can fail (two terminals opening together).
        static OPENING: Mutex<()> = Mutex::new(());
        let _opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let (mut main, mut sub) = (-1, -1);
        let mut size = spawn.size.winsize();
        // SAFETY: out-pointers to two ints and a winsize, as `openpty` takes.
        if unsafe { libc::openpty(&mut main, &mut sub, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both were just opened and are owned here.
        let (main, sub) = unsafe { (OwnedFd::from_raw_fd(main), OwnedFd::from_raw_fd(sub)) };
        // Neither descriptor leaks into the shell beyond its stdio.
        cloexec(main.as_raw_fd())?;
        cloexec(sub.as_raw_fd())?;
        (main, sub)
    };
    let mut command = Command::new(spawn.program);
    command.args(spawn.args).current_dir(spawn.cwd);
    for name in spawn.unset {
        command.env_remove(name);
    }
    command.envs(spawn.env.iter().map(|(k, v)| (k, v)));
    command.stdin(Stdio::from(sub.try_clone()?)).stdout(Stdio::from(sub.try_clone()?)).stderr(Stdio::from(sub));
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(|| {
            // A session of its own, with the PTY (now its stdin) as the
            // controlling terminal, so job control and ^C work.
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            // Signals the app ignores or handles start as the defaults.
            for signal in [libc::SIGCHLD, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGALRM, libc::SIGPIPE] {
                libc::signal(signal, libc::SIG_DFL);
            }
            let mut empty = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
            libc::sigemptyset(empty.as_mut_ptr());
            libc::sigprocmask(libc::SIG_SETMASK, empty.as_ptr(), std::ptr::null_mut());
            Ok(())
        });
    }
    let child = command.spawn()?;
    Ok((File::from(main), child))
}

/// Tells the PTY (and so the shell, with SIGWINCH) its new size.
pub fn resize(main: &File, size: WindowSize) {
    let size = size.winsize();
    // SAFETY: an open PTY descriptor and a winsize.
    unsafe {
        libc::ioctl(main.as_raw_fd(), libc::TIOCSWINSZ, &size);
    }
}

/// Waits up to `timeout_ms` for the PTY to have output: `true` when there
/// is something to read (or it has closed).
pub fn readable(main: &File, timeout_ms: i32) -> bool {
    let mut poll = libc::pollfd { fd: main.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one pollfd.
    let ready = unsafe { libc::poll(&mut poll, 1, timeout_ms) };
    ready > 0 && poll.revents != 0
}
