//! A real shell (`/bin/sh`) in a scratch folder: output, input, resize,
//! selection, clearing, exit and restart, and that closing ends the shell
//! (`tests/terminal-service.test.ts`'s cases, where they apply natively);
//! Ghostty's key, mouse and paste encodings; and the bindings against the
//! vendored library's own type manifest.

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
    shell_with(dir, Vec::new(), events)
}

fn shell_with(dir: &std::path::Path, replay: Vec<u8>, events: Arc<Mutex<Vec<TerminalEvent>>>) -> Terminal {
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
        replay,
    };
    Terminal::spawn(options, Arc::new(move |event| events.lock().unwrap().push(event))).unwrap_or_else(|e| panic!("spawn: {e:?}"))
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

/// A terminal with no shell, for the encoders.
fn bare() -> (crate::vt::Vt, crate::input::KeyEncoder, crate::input::MouseEncoder) {
    (crate::vt::Vt::new(80, 24, 100, Arc::default()), crate::input::KeyEncoder::new(), crate::input::MouseEncoder::new())
}

fn key(
    vt: &crate::vt::Vt,
    keys: &mut crate::input::KeyEncoder,
    name: &str,
    text: Option<&str>,
    modifiers: input::Modifiers,
) -> Option<Vec<u8>> {
    keys.encode(vt.raw, vt.kitty_flags(), &input::Key { key: name, text, modifiers, action: input::KeyAction::Press })
}

const NONE: input::Modifiers = input::Modifiers { shift: false, alt: false, control: false, command: false };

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
fn history_comes_back_in_a_new_terminal_with_its_colours() {
    let dir = scratch("history");
    let terminal = shell(&dir, Arc::default());
    // A coloured line, a background that ends with its text, a wide
    // character, and a line longer than the screen.
    terminal.write(b"printf '\\033[31mred\\033[0m \\033[1;38;5;208mamber\\033[0m \\033[44mblue\\033[0m tail \\344\\270\\255\\n'; printf 'x%.0s' $(seq 1 120); echo; echo after\r".to_vec());
    until("output", || contains(&terminal, "after"));
    let history = terminal.history(false).unwrap();
    assert!(!history.ends_with("\r\n"), "{history:?}");
    // Replayed at another width, the long line wraps there.
    let mut replay = history.into_bytes();
    replay.extend_from_slice(b"\r\n");
    let next = shell_with(&dir, replay, Arc::default());
    next.resize(50, 24, 8, 16);
    let lines = next.text();
    let joined: Vec<&String> = lines.iter().filter(|l| l.starts_with("red amber blue tail")).collect();
    assert_eq!(joined.len(), 1, "{lines:?}");
    assert!(joined[0].contains('中'), "{lines:?}");
    assert!(lines.iter().any(|l| l == &"x".repeat(120)), "{lines:?}");
    assert!(contains(&next, "after"));
    let snapshot = next.snapshot(true);
    let row = snapshot.rows.iter().find(|row| row.text.starts_with("red amber")).unwrap();
    assert_eq!(row.runs[0].text, "red");
    assert_eq!(row.runs[0].color, XTERM_ANSI[1]);
    let amber = row.runs.iter().find(|run| run.text == "amber").unwrap();
    assert!(
        amber.bold
            && amber.color
                == Palette {
                    foreground: XTERM_ANSI[7],
                    background: XTERM_ANSI[0],
                    cursor: XTERM_ANSI[7],
                    cursor_text: XTERM_ANSI[0],
                    ansi: XTERM_ANSI
                }
                .indexed(208)
    );
    assert_eq!(row.fills.len(), 1, "{:?}", row.fills);
    assert_eq!((row.fills[0].column, row.fills[0].cells, row.fills[0].color), (10, 4, XTERM_ANSI[4]));
}

#[test]
fn a_full_screen_program_is_not_history_until_the_terminal_ends() {
    let dir = scratch("alt-screen");
    let terminal = shell(&dir, Arc::default());
    terminal.write(b"echo before; printf '\\033[?1049hfull\\040screen'; sleep 30\r".to_vec());
    until("full screen", || terminal.snapshot(true).alt_screen);
    until("its text", || contains(&terminal, "full screen"));
    assert_eq!(terminal.history(false), None);
    let history = terminal.history(true).unwrap();
    assert!(history.contains("before") && !history.contains("full screen"), "{history:?}");
}

#[test]
fn reads_the_shells_working_directory() {
    let dir = scratch("cwd");
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    let terminal = shell(&dir, Arc::default());
    until("start", || terminal.cwd().as_deref() == Some(dir.as_path()));
    terminal.write(b"cd inner\r".to_vec());
    until("cd", || terminal.cwd() == Some(dir.join("inner")));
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

#[test]
fn keys_send_what_xterm_sends() {
    let (mut vt, mut keys, _) = bare();
    let mut k = |vt: &crate::vt::Vt, name: &str, text: Option<&str>, modifiers| key(vt, &mut keys, name, text, modifiers);
    assert_eq!(k(&vt, "a", Some("a"), NONE), Some(b"a".to_vec()));
    assert_eq!(k(&vt, "a", Some("A"), input::Modifiers { shift: true, ..NONE }), Some(b"A".to_vec()));
    assert_eq!(k(&vt, "enter", None, NONE), Some(b"\r".to_vec()));
    assert_eq!(k(&vt, "backspace", None, NONE), Some(vec![0x7f]));
    assert_eq!(k(&vt, "tab", None, NONE), Some(b"\t".to_vec()));
    assert_eq!(k(&vt, "tab", None, input::Modifiers { shift: true, ..NONE }), Some(b"\x1b[Z".to_vec()));
    assert_eq!(k(&vt, "up", None, NONE), Some(b"\x1b[A".to_vec()));
    assert_eq!(k(&vt, "left", None, input::Modifiers { alt: true, ..NONE }), Some(b"\x1bb".to_vec()));
    assert_eq!(k(&vt, "backspace", None, input::Modifiers { alt: true, ..NONE }), Some(b"\x1b\x7f".to_vec()));
    assert_eq!(k(&vt, "right", None, input::Modifiers { shift: true, ..NONE }), Some(b"\x1b[1;2C".to_vec()));
    assert_eq!(k(&vt, "delete", None, NONE), Some(b"\x1b[3~".to_vec()));
    assert_eq!(k(&vt, "f1", None, NONE), Some(b"\x1bOP".to_vec()));
    assert_eq!(k(&vt, "f5", None, NONE), Some(b"\x1b[15~".to_vec()));
    assert_eq!(k(&vt, "c", Some("c"), input::Modifiers { control: true, ..NONE }), Some(vec![3]));
    assert_eq!(k(&vt, "c", None, input::Modifiers { control: true, ..NONE }), Some(vec![3]));
    assert_eq!(k(&vt, "space", Some(" "), input::Modifiers { control: true, ..NONE }), Some(vec![0]));
    // ⌥ types what macOS composes.
    assert_eq!(k(&vt, "f", Some("ƒ"), input::Modifiers { alt: true, ..NONE }), Some("ƒ".as_bytes().to_vec()));
    // ⌘ is the app's.
    assert_eq!(k(&vt, "k", Some("k"), input::Modifiers { command: true, ..NONE }), None);
    assert_eq!(k(&vt, "enter", None, input::Modifiers { alt: true, ..NONE }), Some(b"\x1b\r".to_vec()));
    assert_eq!(k(&vt, "escape", None, input::Modifiers { alt: true, ..NONE }), Some(b"\x1b\x1b".to_vec()));
    assert_eq!(k(&vt, "backspace", None, input::Modifiers { control: true, ..NONE }), Some(vec![0x08]));
    assert_eq!(k(&vt, "a", None, input::Modifiers { control: true, alt: true, ..NONE }), Some(vec![0x1b, 1]));
    // Ghostty's own forms where xterm.js sends a bare CR.
    assert_eq!(k(&vt, "enter", None, input::Modifiers { control: true, ..NONE }), Some(b"\x1b[27;5;13~".to_vec()));
    // Application cursor keys when a program asks (DECCKM).
    vt.write(b"\x1b[?1h");
    assert_eq!(k(&vt, "up", None, NONE), Some(b"\x1bOA".to_vec()));
}

#[test]
fn kitty_keyboard_protocol_when_a_program_enables_it() {
    let (mut vt, mut keys, _) = bare();
    let shift = input::Modifiers { shift: true, ..NONE };
    // Ghostty's legacy Shift+Enter (xterm's modifyOtherKeys form).
    assert_eq!(key(&vt, &mut keys, "enter", None, shift), Some(b"\x1b[27;2;13~".to_vec()));
    // CSI > 1 u: disambiguate escape codes.
    vt.write(b"\x1b[>1u");
    assert_eq!(vt.kitty_flags(), 1);
    assert_eq!(key(&vt, &mut keys, "enter", None, shift), Some(b"\x1b[13;2u".to_vec()));
    assert_eq!(key(&vt, &mut keys, "escape", None, NONE), Some(b"\x1b[27u".to_vec()));
    assert_eq!(key(&vt, &mut keys, "a", Some("a"), NONE), Some(b"a".to_vec()));
    // ⌥← is the program's to read now.
    assert_eq!(key(&vt, &mut keys, "left", None, input::Modifiers { alt: true, ..NONE }), Some(b"\x1b[1;3D".to_vec()));
    // A program in a real shell turning it on: the terminal follows.
    let dir = scratch("kitty");
    let terminal = shell(&dir, Arc::default());
    terminal.write(b"printf '\\033[>1u'; echo kitty-on\r".to_vec());
    until("kitty on", || {
        contains(&terminal, "kitty-on")
            && terminal.key_bytes(&input::Key { key: "enter", modifiers: shift, ..Default::default() }) == Some(b"\x1b[13;2u".to_vec())
    });
}

#[test]
fn mouse_reports_in_the_mode_a_program_asks_for() {
    let (mut vt, _, mut mouse) = bare();
    let size = (80, 24, 8, 16);
    let at = |action, button, column: f32, row: f32| input::Mouse { action, button, column, row, modifiers: NONE };
    use input::{MouseAction::*, MouseButton::*};
    // Nothing until a program asks.
    assert_eq!(mouse.encode(vt.raw, size, &at(Press, Some(Left), 0.5, 0.5)), None);
    vt.write(b"\x1b[?1000h");
    assert_eq!(mouse.encode(vt.raw, size, &at(Press, Some(Left), 0.5, 0.5)), Some(vec![0x1b, b'[', b'M', 32, 33, 33]));
    vt.write(b"\x1b[?1006h");
    assert_eq!(mouse.encode(vt.raw, size, &at(Press, Some(Left), 0.5, 0.5)), Some(b"\x1b[<0;1;1M".to_vec()));
    assert_eq!(mouse.encode(vt.raw, size, &at(Release, Some(Left), 4.5, 2.5)), Some(b"\x1b[<0;5;3m".to_vec()));
    assert_eq!(mouse.encode(vt.raw, size, &at(Press, Some(WheelDown), 0.5, 0.5)), Some(b"\x1b[<65;1;1M".to_vec()));
    // Motion only in the modes that report it.
    assert_eq!(mouse.encode(vt.raw, size, &at(Motion, None, 3.5, 3.5)), None);
    vt.write(b"\x1b[?1003h");
    assert_eq!(mouse.encode(vt.raw, size, &at(Motion, None, 3.5, 3.5)), Some(b"\x1b[<35;4;4M".to_vec()));
}

#[test]
fn grapheme_clusters_take_one_cell_group() {
    let dir = scratch("graphemes");
    let terminal = shell(&dir, Arc::default());
    // A woman technologist (ZWJ sequence), then e with a combining acute.
    terminal.write("printf '<\\360\\237\\221\\251\\342\\200\\215\\360\\237\\222\\273>e\\314\\201<\\n'\r".as_bytes().to_vec());
    until("output", || terminal.snapshot(true).rows.iter().any(|row| row.text.starts_with("<") && row.text.contains(">e")));
    let snapshot = terminal.snapshot(true);
    let row = snapshot.rows.iter().find(|row| row.text.starts_with("<") && row.text.contains(">e")).unwrap();
    let emoji = row.runs.iter().find(|run| run.text.starts_with('\u{1F469}')).unwrap();
    assert_eq!((emoji.text.as_str(), emoji.column, emoji.cells), ("\u{1F469}\u{200D}\u{1F4BB}", 1, 2), "{:?}", row.runs);
    let accent = row.runs.iter().find(|run| run.text.starts_with('e')).unwrap();
    assert_eq!((accent.text.as_str(), accent.column, accent.cells), ("e\u{301}", 4, 1), "{:?}", row.runs);
    // One cell per column in the row's text: the emoji, its spacer, then >.
    assert_eq!(row.text.chars().nth(3), Some('>'));
    assert!(terminal.text().iter().any(|line| line == "<\u{1F469}\u{200D}\u{1F4BB}>e\u{301}<"), "{:?}", terminal.text());
}

#[test]
fn history_round_trips_through_a_new_terminal() {
    let dir = scratch("round-trip");
    let terminal = shell(&dir, Arc::default());
    terminal.write(b"printf '\\033[1;31mbold red\\033[0m \\033[3;4mitalic\\033[0m \\033[38;2;10;200;30mtrue\\033[0m \\033[7minverse\\033[0m\\n'; echo done\r".to_vec());
    until("output", || contains(&terminal, "done"));
    let history = terminal.history(false).unwrap();
    let next = shell_with(&dir, format!("{history}\r\n").into_bytes(), Arc::default());
    // The replay alone is the old terminal's lines, colours and all.
    let again = next.history(false).unwrap();
    assert!(again.starts_with(&history), "{history:?}\n{again:?}");
    let snapshot = next.snapshot(true);
    let row = snapshot.rows.iter().find(|row| row.text.starts_with("bold red")).unwrap();
    assert!(row.runs[0].bold && row.runs[0].color == XTERM_ANSI[9], "{:?}", row.runs);
    let italic = row.runs.iter().find(|run| run.text == "italic").unwrap();
    assert!(italic.italic && italic.underline);
    assert_eq!(row.runs.iter().find(|run| run.text == "true").unwrap().color, Rgb { r: 10, g: 200, b: 30 });
    assert_eq!(row.fills.len(), 1, "{:?}", row.fills);
}

#[test]
fn a_replayed_session_answers_no_queries() {
    let dir = scratch("replay-queries");
    // A primary device attributes query and a cursor report in the replay.
    let terminal = shell_with(&dir, b"before\x1b[c\x1b[6n\x1b]11;?\x07\r\n".to_vec(), Arc::default());
    until("start", || terminal.pid().is_some() && !terminal.text().is_empty());
    terminal.write(b"cat -v\r".to_vec());
    std::thread::sleep(Duration::from_millis(300));
    // The same queries injected while the shell runs: no answers either.
    terminal.inject(b"\x1b[c\x1b[6n");
    std::thread::sleep(Duration::from_millis(200));
    terminal.write(b"quiet\r".to_vec());
    until("echo", || terminal.text().iter().filter(|line| line.contains("quiet")).count() >= 2);
    assert!(!terminal.text().iter().any(|line| line.contains("^[")), "{:?}", terminal.text());
    // The shell's own query is answered.
    terminal.write(vec![3]);
    terminal.write(b"printf '\\033[c'; cat -v\r".to_vec());
    std::thread::sleep(Duration::from_millis(300));
    terminal.write(b"x\r".to_vec());
    until("answer", || contains(&terminal, "^[[?62;22cx"));
}

#[test]
fn osc_colour_queries_answer_from_the_theme() {
    let (sender, replies) = std::sync::mpsc::channel();
    let effects: Arc<crate::vt::Effects> = Arc::default();
    *effects.replies.lock().unwrap() = Some((1, sender));
    let mut vt = crate::vt::Vt::new(80, 24, 100, effects);
    let palette = Palette {
        foreground: Rgb { r: 0x11, g: 0x22, b: 0x33 },
        background: Rgb { r: 0xfe, g: 0xfd, b: 0xfc },
        cursor: Rgb { r: 1, g: 2, b: 3 },
        cursor_text: Rgb::default(),
        ansi: XTERM_ANSI,
    };
    vt.set_palette(&palette);
    vt.write(b"\x1b]10;?\x07\x1b]11;?\x07\x1b]4;1;?\x07");
    let answers: Vec<String> = replies.try_iter().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).collect();
    let answers = answers.concat();
    assert!(answers.contains("10;rgb:1111/2222/3333"), "{answers:?}");
    assert!(answers.contains("11;rgb:fefe/fdfd/fcfc"), "{answers:?}");
    assert!(answers.contains("4;1;rgb:cccc/0000/0000"), "{answers:?}");
}

#[test]
fn bindings_match_the_vendored_library() {
    use crate::ffi::*;
    let mut version = GhosttyString { ptr: std::ptr::null(), len: 0 };
    assert_eq!(unsafe { ghostty_build_info(BUILD_INFO_VERSION_STRING, (&mut version as *mut GhosttyString).cast()) }, SUCCESS);
    let version = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(version.ptr, version.len) }).into_owned();
    assert!(version.ends_with(crate::GHOSTTY_REVISION), "{version} vs {}", crate::GHOSTTY_REVISION);
    let json = unsafe { std::ffi::CStr::from_ptr(ghostty_type_json()) }.to_string_lossy().into_owned();
    let size = |name: &str| -> usize {
        let at = json.find(&format!("\"{name}\":{{")).unwrap_or_else(|| panic!("{name} not in the manifest"));
        let rest = &json[at..];
        let from = rest.find("\"size\":").unwrap() + 7;
        rest[from..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap()
    };
    macro_rules! same {
        ($($t:ident),*) => { $(assert_eq!(std::mem::size_of::<$t>(), size(stringify!($t)), stringify!($t));)* };
    }
    same!(
        GhosttyString,
        GhosttyBuffer,
        GhosttyColorRgb,
        GhosttyPoint,
        GhosttyPointCoordinate,
        GhosttyGridRef,
        GhosttySelection,
        GhosttyTerminalSelectWordOptions,
        GhosttyTerminalSelectLineOptions,
        GhosttyTerminalSelectionFormatOptions,
        GhosttyStyleColor,
        GhosttyStyle,
        GhosttyRenderStateRowSelection,
        GhosttyRenderStateCursor,
        GhosttyRenderStateColors,
        GhosttyTerminalScrollViewport,
        GhosttyTerminalScrollbar,
        GhosttyTerminalModeConfig,
        GhosttySizeReportSize,
        GhosttyFormatterScreenExtra,
        GhosttyFormatterTerminalExtra,
        GhosttyFormatterTerminalOptions,
        GhosttyMouseEncoderSize,
        GhosttyMousePosition,
        GhosttyWriter
    );
    // Some of the enum values bound by hand.
    let value = |ty: &str, name: &str| -> i64 {
        let at = json.find(&format!("\"{ty}\":{{")).unwrap();
        let rest = &json[at..];
        let from = rest.find(&format!("\"{name}\":")).unwrap() + name.len() + 3;
        rest[from..].chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect::<String>().parse().unwrap()
    };
    assert_eq!(value("GhosttyRenderStateData", "CURSOR"), RENDER_DATA_CURSOR as i64);
    assert_eq!(value("GhosttyRenderStateData", "COLORS"), RENDER_DATA_COLORS as i64);
    assert_eq!(value("GhosttyRenderStateRowCellsData", "GRAPHEMES_UTF8"), CELLS_DATA_GRAPHEMES_UTF8 as i64);
    assert_eq!(value("GhosttyTerminalOption", "SCROLLBACK_MAX_LINES"), OPT_SCROLLBACK_MAX_LINES as i64);
    assert_eq!(value("GhosttyTerminalOption", "TERMINFO_NAME"), OPT_TERMINFO_NAME as i64);
    assert_eq!(value("GhosttyTerminalData", "MODE"), DATA_MODE as i64);
    assert_eq!(value("GhosttyTerminalData", "SELECTION"), DATA_SELECTION as i64);
    assert_eq!(value("GhosttyKey", "ESCAPE"), 120);
    assert_eq!(value("GhosttyKey", "F1"), 121);
}

#[test]
fn names_the_foreground_program_and_counts_output() {
    let dir = scratch("foreground");
    let terminal = shell(&dir, Arc::default());
    until("a prompt", || terminal.received() > 0);
    // At the prompt, and running a builtin, the shell has the terminal.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(terminal.foreground(), None);
    let before = terminal.received();
    terminal.write(b"sleep 30\r".to_vec());
    until("sleep in the foreground", || terminal.foreground().is_some_and(|(_, name)| name == "sleep"));
    assert!(terminal.received() > before, "the echoed command counts as output");
    // ^C ends it and the shell takes the terminal back.
    terminal.write(vec![3]);
    until("the prompt again", || terminal.foreground().is_none());
    // A full-screen program's screen is what text reads.
    terminal.write(b"printf '\\033[?1049hALT SCREEN'; sleep 30\r".to_vec());
    until("the alternate screen", || terminal.alt_screen() && contains(&terminal, "ALT SCREEN"));
    assert!(!contains(&terminal, "sleep 30"), "{:?}", terminal.text());
    terminal.write(vec![3]);
    terminal.write(b"printf '\\033[?1049l'\r".to_vec());
    until("the main screen", || !terminal.alt_screen());
    terminal.shutdown();
    assert_eq!(terminal.foreground(), None);
}

#[test]
fn a_link_soft_wrapped_over_rows_is_one_link() {
    let dir = scratch("wrapped-link");
    let terminal = shell(&dir, Arc::default());
    terminal.resize(30, 10, 8, 16);
    let url = "http://localhost:8889/tree?token=0123456789abcdef0123456789abcdef0123456789abcdef"; // gitleaks:allow (a made-up token)
    terminal.write(format!("clear; printf '  %s\\n' '{url}'\r").into_bytes());
    until("wrapped link", || terminal.snapshot(true).rows.iter().any(|row| row.text.starts_with("  http://")));
    let snapshot = terminal.snapshot(true);
    let top = snapshot.rows.iter().position(|row| row.text.starts_with("  http://")).unwrap();
    assert!(snapshot.rows[top].wrapped && snapshot.rows[top + 1].wrapped && !snapshot.rows[top + 2].wrapped);
    // From the first row, the middle and the last, the whole URL.
    for (row, column) in [(top, 5), (top + 1, 0), (top + 2, 20)] {
        let (cells, found) = input::link_at(&snapshot.rows, 30, row, column).unwrap();
        assert_eq!(found, url);
        assert_eq!(cells, vec![(top, 2, 30), (top + 1, 0, 30), (top + 2, 0, url.len() + 2 - 60)]);
    }
    assert!(input::link_at(&snapshot.rows, 30, top + 2, 29).is_none());
}

/// Terminal-normal's reads (docs/keymaps.md → The terminal in Vim mode):
/// OSC 133 prompt marks by screen row, the scroll position and moving it,
/// a row's text, and a selection between two screen points.
#[test]
fn prompt_marks_rows_and_selections_for_terminal_normal() {
    let dir = scratch("normal");
    let terminal = shell(&dir, Arc::default());
    // Two prompts, marked as a shell with OSC 133 marks them, with output
    // between, then enough lines to scroll.
    let mut text = String::from("\x1b]133;A\x07$ first\r\nout one\r\n\x1b]133;A\x07$ second\r\n");
    for n in 0..60 {
        text.push_str(&format!("line {n}\r\n"));
    }
    terminal.inject(text.as_bytes());
    let prompts = terminal.prompt_rows();
    let rows = terminal.row_text();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(rows[prompts[0] as usize].contains("$ first"), "{:?}", &rows[..4]);
    assert!(rows[prompts[1] as usize].contains("$ second"));
    let (total, offset, len) = terminal.scroll_position();
    assert_eq!(len, 24);
    assert!(total > 60 && offset + len == total, "{total} {offset} {len}");
    terminal.scroll_to_row(prompts[0]);
    assert_eq!(terminal.scroll_position().1, prompts[0]);
    let (_, cursor_row) = terminal.cursor_on_screen();
    assert!(rows[cursor_row as usize - 1].contains("line 59"));
    terminal.select_between((0, prompts[1]), (0, prompts[0]), true);
    let selected = terminal.selection_text().unwrap();
    assert!(selected.contains("$ first") && selected.contains("out one") && selected.contains("$ second"), "{selected:?}");
    terminal.select_between((2, prompts[0]), (6, prompts[0]), false);
    assert_eq!(terminal.selection_text().as_deref(), Some("first"));
}
