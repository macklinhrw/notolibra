//! A real shell (`/bin/sh`) in a scratch folder: output, input, resize,
//! selection, clearing, exit and restart, and that closing ends the shell
//! (`tests/terminal-service.test.ts`'s cases, where they apply natively).

use super::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("terminal-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn shell(dir: &std::path::Path, events: Arc<Mutex<Vec<TerminalEvent>>>) -> Terminal {
    let options = SpawnOptions {
        shell: "/bin/sh".into(),
        args: Vec::new(),
        cwd: dir.to_owned(),
        env: vec![("TERM".into(), "xterm-256color".into()), ("PS1".into(), "$ ".into()), ("TERMINAL_CORE_TEST".into(), "kept".into())],
        unset: vec!["TERMINAL_CORE_SECRET".into()],
        columns: 80,
        lines: 24,
        cell_width: 8,
        cell_height: 16,
        scrollback: 5000,
    };
    Terminal::spawn(options, Arc::new(move |event| events.lock().unwrap().push(event))).unwrap()
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn contains(terminal: &Terminal, needle: &str) -> bool {
    terminal.text().iter().any(|line| line.contains(needle))
}

#[test]
fn runs_a_shell_in_the_folder_and_reads_its_output() {
    // SAFETY: tests in this module don't read this variable concurrently.
    unsafe { std::env::set_var("TERMINAL_CORE_SECRET", "leaked") };
    let dir = scratch("output");
    let events = Arc::default();
    let terminal = shell(&dir, Arc::clone(&events));
    terminal.write(b"pwd; echo \"[$TERMINAL_CORE_TEST|$TERMINAL_CORE_SECRET]\"\r".to_vec());
    until("output", || contains(&terminal, "[kept|]"));
    assert!(contains(&terminal, dir.to_str().unwrap()), "{:?}", terminal.text());
    assert!(events.lock().unwrap().contains(&TerminalEvent::Wakeup));
    let snapshot = terminal.snapshot(true);
    assert_eq!((snapshot.columns, snapshot.lines), (80, 24));
    assert!(snapshot.rows.iter().any(|row| row.text.contains("[kept|]")));
    assert!(snapshot.cursor.is_some());
}

#[test]
fn resizes_the_screen_and_the_shell() {
    let dir = scratch("resize");
    let terminal = shell(&dir, Arc::default());
    terminal.resize(40, 10, 8, 16);
    terminal.write(b"stty size\r".to_vec());
    until("size", || contains(&terminal, "10 40"));
    let snapshot = terminal.snapshot(true);
    assert_eq!((snapshot.columns, snapshot.lines), (40, 10));
}

#[test]
fn colours_selection_and_clear() {
    let dir = scratch("colours");
    let terminal = shell(&dir, Arc::default());
    terminal.write(b"printf '\\033[31mred\\033[0m \\033[1;34mbold\\033[0m\\n'\r".to_vec());
    until("colours", || contains(&terminal, "red bold"));
    let snapshot = terminal.snapshot(true);
    let row = snapshot.rows.iter().find(|row| row.text.starts_with("red bold")).unwrap();
    assert_eq!(row.runs[0].text, "red");
    assert_eq!(row.runs[0].color, XTERM_ANSI[1]);
    // Bold in a normal colour draws in its bright twin.
    let bold = row.runs.iter().find(|run| run.text == "bold").unwrap();
    assert!(bold.bold && bold.color == XTERM_ANSI[12]);
    let line = snapshot.rows.iter().position(|row| row.text.starts_with("red bold")).unwrap();
    terminal.select_start(line, 0, false, SelectionKind::Simple);
    terminal.select_to(line, 2, true);
    assert_eq!(terminal.selection_text().as_deref(), Some("red"));
    assert_eq!(terminal.snapshot(true).selection, vec![(line, 0, 3)]);
    terminal.select_start(line, 5, false, SelectionKind::Word);
    assert_eq!(terminal.selection_text().as_deref(), Some("bold"));
    terminal.clear();
    assert!(!contains(&terminal, "red bold"));
    assert!(!terminal.has_selection());
}

#[test]
fn keeps_scrollback_and_scrolls_it() {
    let dir = scratch("scrollback");
    let terminal = shell(&dir, Arc::default());
    terminal.write(b"i=0; while [ $i -lt 200 ]; do echo line$i; i=$((i+1)); done\r".to_vec());
    until("200 lines", || contains(&terminal, "line199"));
    let snapshot = terminal.snapshot(true);
    assert!(snapshot.history > 150, "{}", snapshot.history);
    terminal.scroll(50);
    assert_eq!(terminal.snapshot(true).display_offset, 50);
    terminal.write(b"\r".to_vec());
    assert_eq!(terminal.snapshot(true).display_offset, 0);
}

#[test]
fn reports_the_exit_restarts_and_ends_only_its_own_shell() {
    let dir = scratch("exit");
    let events: Arc<Mutex<Vec<TerminalEvent>>> = Arc::default();
    let terminal = shell(&dir, Arc::clone(&events));
    terminal.write(b"exit 3\r".to_vec());
    until("exit", || terminal.exited().is_some());
    until("exit event", || events.lock().unwrap().iter().any(|e| matches!(e, TerminalEvent::Exited(_))));
    assert_eq!(terminal.exited(), Some(Some(3)));
    terminal.restart().unwrap();
    assert_eq!(terminal.exited(), None);
    terminal.write(b"echo again\r".to_vec());
    until("restarted shell", || contains(&terminal, "again"));
    let pid = terminal.pid().unwrap();
    // A process of our own outside the terminal is left alone.
    let mut bystander = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
    drop(terminal);
    until("shell ended", || unsafe { libc::kill(pid, 0) } != 0);
    assert!(bystander.try_wait().unwrap().is_none(), "the other process was killed");
    let _ = bystander.kill();
    let _ = bystander.wait();
}

#[test]
fn throughput_does_not_hold_the_screen() {
    let dir = scratch("throughput");
    let terminal = shell(&dir, Arc::default());
    let started = Instant::now();
    terminal.write(b"yes | head -n 200000; echo done-yes\r".to_vec());
    let mut snapshots = 0;
    let mut worst = Duration::ZERO;
    while !terminal.snapshot(true).rows.iter().any(|row| row.text.starts_with("done-yes")) {
        let at = Instant::now();
        let _ = terminal.snapshot(true);
        worst = worst.max(at.elapsed());
        snapshots += 1;
        assert!(started.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(8));
    }
    eprintln!("terminal_core: 200,000 lines in {:?}; {snapshots} snapshots meanwhile, slowest {worst:?}", started.elapsed());
}
