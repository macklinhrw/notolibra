//! The real servers, when they're installed (`tests/code-lsp-real.test.ts`):
//! clangd, gopls, rust-analyzer, and the TypeScript and Pyright the app ships
//! (`native/language-servers`, after `npm ci` there). Each case skips
//! with a note when its server isn't found; nothing is installed.

use code_lsp::servers::{Toolchain, ToolchainOptions, default_servers, server_for};
use code_lsp::{Event, LanguageServers, Options, Status, Trigger};
use ropey::Rope;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

fn block_on<F: Future>(future: F) -> F::Output {
    struct Thread(std::thread::Thread);
    impl Wake for Thread {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Thread(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::park_timeout(Duration::from_millis(50));
    }
}

/// The app's own language servers, whose `node_modules` holds TypeScript and
/// Pyright.
fn checkout() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../language-servers")
}

fn toolchain() -> Arc<Toolchain> {
    Arc::new(Toolchain::new(ToolchainOptions { login_shell: true, bundles: vec![checkout()] }))
}

struct Case {
    language: &'static str,
    file: &'static str,
    text: &'static str,
    /// A byte offset to complete at, and a label expected among the items.
    complete: Option<(usize, &'static str)>,
    /// A byte offset to hover and go to definition from.
    hover: Option<usize>,
}

fn run(case: Case) {
    let toolchain = toolchain();
    let specs = default_servers();
    let spec = server_for(&specs, case.language).unwrap();
    if (spec.resolve)(&toolchain).is_none() {
        eprintln!("code_lsp real: {} not found, skipped ({})", spec.name, spec.install.unwrap_or(""));
        return;
    }
    let vault = std::env::temp_dir().join(format!("code-lsp-real-{}-{}", case.language, std::process::id()));
    let _ = std::fs::remove_dir_all(&vault);
    std::fs::create_dir_all(&vault).unwrap();
    let vault = std::fs::canonicalize(vault).unwrap();
    let absolute = vault.join(case.file);
    std::fs::write(&absolute, case.text).unwrap();
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let sink = events.clone();
    let options = Options::new(vault.clone(), vault.join(".data"), toolchain, Arc::new(move |event| sink.lock().unwrap().push(event)));
    let languages = LanguageServers::new(options);
    let started = Instant::now();
    languages.open(case.file, &absolute, case.language, Rope::from_str(case.text));
    let end = Instant::now() + Duration::from_secs(90);
    let diagnostics = loop {
        let found = events.lock().unwrap().iter().rev().find_map(|event| match event {
            Event::Diagnostics { diagnostics, .. } if !diagnostics.is_empty() => Some(diagnostics.clone()),
            _ => None,
        });
        if let Some(found) = found {
            break found;
        }
        let state = languages.state(case.file);
        assert!(!matches!(state.status, Status::Failed | Status::Missing), "{state:?}");
        assert!(Instant::now() < end, "no diagnostics from {} ({state:?})", spec.name);
        std::thread::sleep(Duration::from_millis(50));
    };
    eprintln!(
        "code_lsp real: {} diagnostics after {:?}: {:?}",
        spec.name,
        started.elapsed(),
        diagnostics.iter().map(|d| (&d.message, d.start, d.end)).collect::<Vec<_>>()
    );
    if let Some((offset, label)) = case.complete {
        let list = block_on(languages.completion(case.file, offset, Trigger::Invoked)).expect("completion");
        assert!(
            list.value.items.iter().any(|item| item.label.starts_with(label)),
            "{label} not in {:?}",
            list.value.items.iter().take(20).map(|i| &i.label).collect::<Vec<_>>()
        );
    }
    if let Some(offset) = case.hover {
        let hover = block_on(languages.hover(case.file, offset));
        assert!(hover.is_some(), "no hover");
        let target = block_on(languages.definition(case.file, offset)).expect("definition");
        eprintln!("code_lsp real: hover {:?}; definition {target:?}", hover.unwrap_or_default().lines().next());
    }
    let pids = languages.running_pids();
    languages.dispose();
    for pid in pids {
        // SAFETY: signal 0 only checks that the process exists.
        let alive = unsafe { libc_kill(pid) } == 0;
        assert!(!alive, "{} ({pid}) still running", spec.name);
    }
    let _ = std::fs::remove_dir_all(vault);
}

unsafe fn libc_kill(pid: i32) -> i32 {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    unsafe { kill(pid, 0) }
}

#[test]
fn clangd() {
    let text = "#include <stdio.h>\n\nint add(int a, int b) { return a + b; }\n\nint main(void) {\n    int x = undefined_name;\n    return add(x, 1);\n}\n";
    let call = text.find("add(x").unwrap();
    run(Case { language: "c", file: "main.c", text, complete: None, hover: Some(call) });
}

#[test]
fn gopls() {
    let text = "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tvar x int = \"s\"\n\tfmt.Println(x)\n}\n";
    let at = text.find("Println").unwrap() + 3;
    run(Case { language: "go", file: "main.go", text, complete: Some((at, "Println")), hover: Some(at) });
}

#[test]
fn rust_analyzer() {
    let text = "fn add(a: u32, b: u32) -> u32 { a + b }\n\nfn main() {\n    let x: u32 = \"s\";\n    add(x, 1);\n}\n";
    let call = text.find("add(x").unwrap();
    run(Case { language: "rust", file: "main.rs", text, complete: None, hover: Some(call) });
}

#[test]
fn typescript() {
    let text = "function greet(name: string): string {\n  return name;\n}\nconst n: number = greet('x');\nconsole.lo\n";
    let at = text.find("console.lo").unwrap() + "console.lo".len();
    let call = text.find("greet('x')").unwrap();
    run(Case { language: "typescript", file: "main.ts", text, complete: Some((at, "log")), hover: Some(call) });
}

#[test]
fn pyright() {
    let text = "import os\n\ndef greet(name: str) -> str:\n    return name\n\nn: int = greet(\"x\")\nos.pa\n";
    let at = text.find("os.pa").unwrap() + "os.pa".len();
    let call = text.find("greet(\"x\")").unwrap();
    run(Case { language: "python", file: "main.py", text, complete: Some((at, "path")), hover: Some(call) });
}
