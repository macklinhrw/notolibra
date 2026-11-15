//! Code questions' files and checks (docs/learn-questions.md, "Code"):
//! the file a code question's code lives in, made from its starter the
//! first time the question opens and never overwritten, and its `check`,
//! a command run from the file's folder when the answer is submitted, with
//! a time limit. Never run on its own or while the learner types.

use crate::question::{CHECK_OUTPUT_MAX, CheckRun, is_relative_file};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a check may run before it is stopped.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// A code question's file, vault-relative: `file` inside the lesson's folder.
pub fn file_path(lesson_folder: &str, file: &str) -> Option<String> {
    is_relative_file(file).then(|| format!("{}/{}", lesson_folder.trim_end_matches('/'), file.trim()))
}

/// Makes `path` from `starter` (and its folders) unless it already exists,
/// which is never overwritten. Returns whether it was made.
pub fn ensure_file(path: &Path, starter: &str) -> std::io::Result<bool> {
    if path.exists() {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // `create_new`: a file made meanwhile is kept, not replaced.
    use std::io::Write as _;
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            file.write_all(starter.as_bytes())?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// `text` cut to [`CHECK_OUTPUT_MAX`]: its start and its end, where a
/// failure usually is.
fn cut(text: &str) -> String {
    if text.len() <= CHECK_OUTPUT_MAX {
        return text.to_owned();
    }
    let half = CHECK_OUTPUT_MAX / 2;
    let mut head = half;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - half;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}\n… ({} bytes cut) …\n{}", &text[..head], tail - head, &text[tail..])
}

/// Runs `command` with `/bin/sh -c` in `dir` (no input; Homebrew's folders
/// added to `PATH`), stopping it (and what it started) after `timeout`.
/// Exit status 0 passes; its output is stdout, then stderr.
pub fn run_check(command: &str, dir: &Path, timeout: Duration) -> CheckRun {
    use std::os::unix::process::CommandExt as _;
    let path = std::env::var("PATH").unwrap_or_default();
    let path = format!("{path}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin");
    let child = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .env("PATH", path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .process_group(0)
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return CheckRun { passed: false, status: format!("couldn't start: {e}"), output: String::new() },
    };
    // Read both pipes as it runs, so a chatty check never blocks on a full pipe.
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let into = buffer.clone();
        let reader = pipe.map(|mut pipe| {
            std::thread::spawn(move || {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    into.lock().unwrap().extend_from_slice(&chunk[..n]);
                }
            })
        });
        (buffer, reader)
    };
    let (stdout, out_reader) = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let (stderr, err_reader) = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= timeout => break None,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break None,
        }
    };
    if status.is_none() {
        // The whole group: the shell and anything it started.
        let _ = std::process::Command::new("/bin/kill").args(["-KILL", &format!("-{}", child.id())]).status();
        let _ = child.kill();
        let _ = child.wait();
    }
    // The readers end when the pipes close; one held open by a stray process isn't waited for.
    let until = Instant::now() + Duration::from_millis(500);
    for reader in [out_reader, err_reader].into_iter().flatten() {
        while !reader.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let mut output = String::from_utf8_lossy(&stdout.lock().unwrap()).into_owned();
    let errors = String::from_utf8_lossy(&stderr.lock().unwrap()).into_owned();
    if !errors.trim().is_empty() {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&errors);
    }
    let output = cut(output.trim_end());
    match status {
        Some(status) if status.success() => CheckRun { passed: true, status: String::new(), output },
        Some(status) => CheckRun {
            passed: false,
            status: status.code().map_or_else(|| "stopped by a signal".to_owned(), |c| format!("exit {c}")),
            output,
        },
        None => CheckRun { passed: false, status: format!("timed out after {} s", timeout.as_secs()), output },
    }
}

/// The folder a check runs from: the file's own.
pub fn check_dir(vault: &Path, path: &str) -> PathBuf {
    let file = vault.join(path);
    file.parent().map(Path::to_path_buf).unwrap_or_else(|| vault.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("learn-code-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_file_is_made_once_and_never_overwritten() {
        let dir = scratch("file");
        assert_eq!(file_path("Learning/Calc", "Exercises/a.py").as_deref(), Some("Learning/Calc/Exercises/a.py"));
        assert_eq!(file_path("Learning/Calc", "../a.py"), None);
        let path = dir.join("Exercises/a.py");
        assert!(ensure_file(&path, "x = 1\n").unwrap());
        std::fs::write(&path, "x = 2\n").unwrap();
        assert!(!ensure_file(&path, "x = 1\n").unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x = 2\n");
    }

    #[test]
    fn checks_pass_fail_and_time_out() {
        let dir = scratch("check");
        std::fs::write(dir.join("data.txt"), "ok").unwrap();
        let pass = run_check("cat data.txt; echo; echo fine", &dir, CHECK_TIMEOUT);
        assert!(pass.passed && pass.status.is_empty() && pass.output == "ok\nfine", "{pass:?}");
        let fail = run_check("echo out; echo bad >&2; exit 3", &dir, CHECK_TIMEOUT);
        assert_eq!((fail.passed, fail.status.as_str(), fail.output.as_str()), (false, "exit 3", "out\nbad"));
        let started = Instant::now();
        let slow = run_check("echo started; sleep 20", &dir, Duration::from_millis(300));
        assert!(!slow.passed && slow.status.starts_with("timed out") && slow.output == "started", "{slow:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
        let long = run_check("yes | head -c 50000", &dir, CHECK_TIMEOUT);
        assert!(long.passed && long.output.len() < CHECK_OUTPUT_MAX + 100 && long.output.contains("bytes cut"));
    }
}
