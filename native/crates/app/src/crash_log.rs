//! What the app was doing when it failed, kept where Macklin can find it
//! (`panics.log` in the support folder): Rust panics with their backtrace,
//! native crashes (a fatal signal: a bad memory access in the engine or a
//! framework, an abort) with the crashing thread's backtrace, and with
//! either the app's last log lines. Launched from the Dock or `open`, the
//! app's log goes nowhere, and a crash in the browser engine left no macOS
//! report either (October 20, 2026: closing a Twitch stream's tab).
//!
//! The signal handler does what a dying process can: it formats and
//! writes, which isn't async-signal-safe, so a crash inside the allocator
//! may record less; then it hands the signal on to the handler it replaced
//! (or the default action), so macOS sees the crash as before. The engine
//! installs its own handlers when it starts (Chromium's stack dump, which
//! prints to a stderr nobody reads), so `take_back_signals` installs ours
//! again on top of them and keeps theirs to hand on to.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Log lines kept for a crash record.
const RECENT: usize = 300;

static LINES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static FILE: OnceLock<PathBuf> = OnceLock::new();

#[cfg(unix)]
const SIGNALS: [libc::c_int; 6] = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGTRAP, libc::SIGABRT];

/// The handlers ours replaced after the engine started, by signal number;
/// written before ours go in, read only by the handler.
#[cfg(unix)]
static PREVIOUS: [OnceLock<libc::sigaction>; 32] = [const { OnceLock::new() }; 32];

/// Keeps a formatted log line for the next crash record.
pub fn remember(line: String) {
    if let Ok(mut lines) = LINES.lock() {
        if lines.len() == RECENT {
            lines.pop_front();
        }
        lines.push_back(line);
    }
}

/// The last log lines, if the buffer isn't held (it may be, by the thread
/// that crashed).
fn recent() -> String {
    match LINES.try_lock() {
        Ok(lines) => lines.iter().map(|line| line.trim_end()).collect::<Vec<_>>().join("\n"),
        Err(_) => "(the log buffer was in use)".to_owned(),
    }
}

fn append(file: &Path, entry: &str) {
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = log.write_all(entry.as_bytes());
    }
}

/// Records panics and fatal signals in `file`.
pub fn install(file: PathBuf) {
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = FILE.set(file.clone());
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let backtrace = std::backtrace::Backtrace::force_capture();
        let entry = format!(
            "[{}] thread '{}' {info}\n{backtrace}\nLast log lines:\n{}\n\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
            thread.name().unwrap_or("<unnamed>"),
            recent()
        );
        append(&file, &entry);
        report(info);
    }));
    #[cfg(unix)]
    for signal in SIGNALS {
        set_handler(signal, None);
    }
}

/// Installs the fatal-signal handlers again over whatever replaced them
/// (the engine's), keeping those to hand each signal on to. Call on the
/// main thread once the engine has started.
pub fn take_back_signals() {
    #[cfg(unix)]
    for signal in SIGNALS {
        let mut previous: libc::sigaction = unsafe { std::mem::zeroed() };
        // SAFETY: reading the current action into a local.
        unsafe { libc::sigaction(signal, std::ptr::null(), &mut previous) };
        if previous.sa_sigaction == on_fatal_signal as *const () as usize {
            continue;
        }
        // The first replacement is the one handed on to (the engine's).
        let _ = PREVIOUS[signal as usize].set(previous);
        set_handler(signal, None);
    }
}

#[cfg(unix)]
fn set_handler(signal: libc::c_int, action: Option<&libc::sigaction>) {
    // SAFETY: installing a handler with a valid function pointer, or one
    // the system gave back.
    unsafe {
        match action {
            Some(action) => {
                libc::sigaction(signal, action, std::ptr::null_mut());
            }
            None => {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = on_fatal_signal as *const () as usize;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    }
}

/// The crashing thread's return addresses as image and offset, for frames
/// the backtrace can't name (the engine's, without its symbols):
/// `atos -o <image> -l 0 <offset>` names them from the build's symbols.
#[cfg(target_os = "macos")]
fn frames() -> String {
    use std::ffi::CStr;
    use std::fmt::Write as _;
    let mut addresses = [std::ptr::null_mut(); 128];
    // SAFETY: the buffer holds `len` entries.
    let count = unsafe { libc::backtrace(addresses.as_mut_ptr(), addresses.len() as libc::c_int) }.max(0) as usize;
    let mut out = String::from("Frames (image + offset):\n");
    for (index, &address) in addresses[..count].iter().enumerate() {
        let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
        // SAFETY: `dladdr` fills `info` with pointers into loaded images.
        if unsafe { libc::dladdr(address, &mut info) } == 0 || info.dli_fname.is_null() {
            let _ = writeln!(out, "  {index:3} {address:p}");
            continue;
        }
        let image = unsafe { CStr::from_ptr(info.dli_fname) }.to_string_lossy();
        let image = image.rsplit('/').next().unwrap_or(&image).to_owned();
        let offset = address as usize - info.dli_fbase as usize;
        let symbol = if info.dli_sname.is_null() {
            String::new()
        } else {
            format!(" ({})", unsafe { CStr::from_ptr(info.dli_sname) }.to_string_lossy())
        };
        let _ = writeln!(out, "  {index:3} {image} +{offset:#x}{symbol}");
    }
    out
}

#[cfg(all(unix, not(target_os = "macos")))]
fn frames() -> String {
    String::new()
}

#[cfg(unix)]
extern "C" fn on_fatal_signal(signal: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
    // Back to the handler ours replaced (or the default action) first, so a
    // second fault, or the signal handed on below, goes there.
    match PREVIOUS.get(signal as usize).and_then(OnceLock::get) {
        Some(previous) => set_handler(signal, Some(previous)),
        // SAFETY: setting the default action.
        None => unsafe {
            libc::signal(signal, libc::SIG_DFL);
        },
    }
    if let Some(file) = FILE.get() {
        let address = if info.is_null() { 0 } else { unsafe { (*info).si_addr as usize } };
        let name = match signal {
            libc::SIGSEGV => "SIGSEGV",
            libc::SIGBUS => "SIGBUS",
            libc::SIGILL => "SIGILL",
            libc::SIGFPE => "SIGFPE",
            libc::SIGTRAP => "SIGTRAP",
            libc::SIGABRT => "SIGABRT",
            _ => "signal",
        };
        let thread = std::thread::current();
        let backtrace = std::backtrace::Backtrace::force_capture();
        let entry = format!(
            "[{}] fatal {name} ({signal}) at {address:#x} on thread '{}'\n{backtrace}\n{}Last log lines:\n{}\n\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
            thread.name().unwrap_or("<unnamed>"),
            frames(),
            recent()
        );
        append(file, &entry);
    }
    // A fault from an instruction happens again when the handler returns,
    // now with the faulting address for the handler handed on to; a signal
    // something sent (an abort) has to be sent again. Sent signals' codes
    // are 0x10001 and up on macOS (`SI_USER`), 0 or below on Linux.
    let code = if info.is_null() { 0 } else { unsafe { (*info).si_code } };
    let sent = code <= 0 || code > 0xffff;
    if sent || !matches!(signal, libc::SIGSEGV | libc::SIGBUS | libc::SIGILL | libc::SIGFPE) {
        // SAFETY: raising the signal again, for the handler restored above.
        unsafe {
            libc::raise(signal);
        }
    }
}
