//! The language service against a scripted server (`src/bin/fake_server.rs`,
//! the Electron tests' `tests/fixtures/fake-lsp.mjs`), so every behaviour is
//! deterministic: `tests/code-lsp.test.ts`, case for case.

use code_lsp::servers::{Launch, ServerSpec, Source, Toolchain, ToolchainOptions, project_root};
use code_lsp::{Event, LanguageServers, Options, Patch, ServerState, Status, Trigger};
use ropey::Rope;
use serde_json::{Value, json};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

/// Runs a future to completion on this thread.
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

const TEXT: &str = "hello world\nsecond line\n";

fn range(a: (usize, usize), b: (usize, usize)) -> Value {
    json!({ "start": { "line": a.0, "character": a.1 }, "end": { "line": b.0, "character": b.1 } })
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("code-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

struct Harness {
    root: PathBuf,
    log_file: PathBuf,
    languages: LanguageServers,
    events: Arc<Mutex<Vec<Event>>>,
}

fn fake_spec(config: Value, log_file: &Path, markers: Vec<&'static str>) -> ServerSpec {
    let log_file = log_file.to_owned();
    ServerSpec {
        id: "pyright",
        name: "Fake",
        languages: &["python"],
        source: Source::System,
        install: Some("pip install fake"),
        markers,
        resolve: Arc::new(move |_: &Toolchain| {
            let server = PathBuf::from(env!("CARGO_BIN_EXE_code-lsp-fake-server"));
            Some(Launch {
                path: server.clone(),
                command: server,
                args: Vec::new(),
                env: vec![("FAKE_LSP_CONFIG".into(), config.to_string()), ("FAKE_LSP_LOG".into(), log_file.to_string_lossy().into_owned())],
                bundled: false,
            })
        }),
    }
}

fn harness(name: &str, mut config: Value, idle: Option<Duration>) -> Harness {
    let root = scratch(name);
    let log_file = root.join("fake.log");
    std::fs::write(&log_file, "").unwrap();
    if config.get("crashOnHover").and_then(Value::as_bool) == Some(true) {
        config["crashOnHover"] = Value::String(root.join("crashed").to_string_lossy().into_owned());
    }
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let sink = events.clone();
    let mut options = Options::new(
        root.clone(),
        root.join(".data"),
        Arc::new(Toolchain::new(ToolchainOptions::default())),
        Arc::new(move |event| sink.lock().unwrap().push(event)),
    );
    options.servers = vec![fake_spec(config, &log_file, vec!["pyproject.toml"])];
    options.restart_delay = Duration::from_millis(20);
    options.pull_delay = Duration::from_millis(20);
    if let Some(idle) = idle {
        options.idle = idle;
    }
    Harness { root, log_file, languages: LanguageServers::new(options), events }
}

impl Harness {
    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log_file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .map(|entry| entry["in"].clone())
            .collect()
    }

    fn received(&self, method: &str) -> Vec<Value> {
        self.log().into_iter().filter(|m| m.get("method").and_then(Value::as_str) == Some(method)).map(|m| m["params"].clone()).collect()
    }

    fn open(&self, name: &str, text: &str) -> PathBuf {
        let absolute = self.root.join(name);
        std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
        std::fs::write(&absolute, text).unwrap();
        self.languages.open(name, &absolute, "python", Rope::from_str(text));
        absolute
    }

    fn until<T>(&self, what: &str, mut read: impl FnMut() -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(value) = read() {
                return value;
            }
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn ready(&self, path: &str) {
        self.until("ready", || (self.languages.state(path).status == Status::Ready).then_some(()));
    }

    fn diagnostics(&self) -> Vec<(String, Vec<code_lsp::Diagnostic>)> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                Event::Diagnostics { path, diagnostics, .. } => Some((path.clone(), diagnostics.clone())),
                _ => None,
            })
            .collect()
    }

    fn states(&self) -> Vec<ServerState> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| if let Event::State { state, .. } = event { Some(state.clone()) } else { None })
            .collect()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.languages.dispose();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn patch(start: usize, end: usize, text: &str) -> Patch {
    Patch { start, end, text: text.into() }
}

#[test]
fn reports_starting_then_ready_and_gates_features_on_capabilities() {
    let h = harness(
        "caps",
        json!({ "capabilities": { "completionProvider": { "triggerCharacters": [".", ":"] }, "signatureHelpProvider": { "triggerCharacters": ["("], "retriggerCharacters": [","] } } }),
        None,
    );
    h.open("a.py", TEXT);
    let state = h.languages.state("a.py");
    assert_eq!((state.server.as_deref(), state.status, state.language_id.as_str()), (Some("Fake"), Status::Starting, "python"));
    assert_eq!(h.languages.triggers("a.py").0, vec!["."]);
    h.ready("a.py");
    let statuses: Vec<Status> = h.states().iter().map(|s| s.status).collect();
    assert_eq!(statuses, vec![Status::Starting, Status::Ready]);
    assert_eq!(h.languages.triggers("a.py"), (vec![".".into(), ":".into()], vec!["(".into(), ",".into()]));
    assert_eq!(block_on(h.languages.hover("a.py", 1)), None);
    assert_eq!(block_on(h.languages.definition("a.py", 1)), None);
    assert!(block_on(h.languages.format("a.py", 4, true)).value.is_empty());
    assert!(h.received("textDocument/hover").is_empty());
    let init = &h.received("initialize")[0]["capabilities"];
    assert_eq!(init["general"]["positionEncodings"], json!(["utf-16"]));
    assert_eq!(init["textDocument"]["completion"]["completionItem"]["snippetSupport"], json!(true));
    assert_eq!(init["textDocument"]["signatureHelp"]["signatureInformation"]["parameterInformation"]["labelOffsetSupport"], json!(true));
}

#[test]
fn reports_no_server_for_other_languages() {
    let h = harness("none", json!({}), None);
    h.languages.open("x.txt", Path::new("/tmp/x.txt"), "plaintext", Rope::from_str(""));
    assert_eq!(
        h.languages.state("x.txt"),
        ServerState { language_id: "plaintext".into(), server: None, status: Status::None, message: None }
    );
    assert_eq!(h.states().len(), 1);
}

#[test]
fn answers_what_servers_ask_of_a_client() {
    let h = harness("ask", json!({ "askClient": true }), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    let replies = h.until("client answers", || {
        let replies: Vec<Value> =
            h.log().into_iter().filter(|m| m.get("id") == Some(&json!(9001)) || m.get("id") == Some(&json!(9002))).collect();
        (replies.len() == 2).then_some(replies)
    });
    assert_eq!(replies[0]["result"], json!([null, null]));
    assert_eq!(replies[1]["error"]["code"], json!(-32601));
}

#[test]
fn sends_incremental_changes_when_the_server_supports_them() {
    let h = harness("incremental", json!({ "capabilities": { "textDocumentSync": { "change": 2 } } }), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    let open = h.until("didOpen", || h.received("textDocument/didOpen").into_iter().next());
    assert_eq!(open["textDocument"]["languageId"], json!("python"));
    assert_eq!(open["textDocument"]["version"], json!(1));
    assert_eq!(open["textDocument"]["text"], json!(TEXT));
    // Two patches in one change: the second's range is measured after the first.
    h.languages.change("a.py", &[patch(6, 11, "there"), patch(0, 5, "bye\nbye")]);
    let change = h.until("didChange", || h.received("textDocument/didChange").into_iter().next());
    assert_eq!(change["textDocument"]["version"], json!(2));
    assert_eq!(
        change["contentChanges"],
        json!([{ "range": range((0, 6), (0, 11)), "text": "there" }, { "range": range((0, 0), (0, 5)), "text": "bye\nbye" }])
    );
}

#[test]
fn sends_the_whole_text_to_servers_that_only_take_full_sync() {
    let h = harness("full", json!({ "capabilities": { "textDocumentSync": 1 } }), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    h.languages.change("a.py", &[patch(0, 5, "HELLO")]);
    let change = h.until("didChange", || h.received("textDocument/didChange").into_iter().next());
    assert_eq!(change["contentChanges"], json!([{ "text": TEXT.replace("hello", "HELLO") }]));
}

#[test]
fn includes_edits_made_before_ready_in_did_open_and_sends_did_save_and_did_close() {
    let h = harness("open", json!({ "capabilities": { "textDocumentSync": { "change": 2, "save": { "includeText": true } } } }), None);
    h.open("a.py", TEXT);
    h.languages.change("a.py", &[patch(0, 5, "HELLO")]);
    h.ready("a.py");
    let open = h.until("didOpen", || h.received("textDocument/didOpen").into_iter().next());
    assert_eq!(open["textDocument"]["version"], json!(2));
    assert_eq!(open["textDocument"]["text"], json!(TEXT.replace("hello", "HELLO")));
    assert!(h.received("textDocument/didChange").is_empty());
    h.languages.saved("a.py");
    let save = h.until("didSave", || h.received("textDocument/didSave").into_iter().next());
    assert_eq!(save["text"], json!(TEXT.replace("hello", "HELLO")));
    h.languages.close("a.py");
    h.until("didClose", || h.received("textDocument/didClose").into_iter().next());
}

#[test]
fn maps_pushed_diagnostics_to_offsets_with_the_rule_code_in_the_source() {
    let h = harness(
        "push",
        json!({ "push": [
        { "range": range((0, 6), (0, 11)), "severity": 2, "message": "bad word", "code": "E1" },
        { "range": range((1, 0), (1, 6)), "message": "no severity", "source": "lint" },
    ] }),
        None,
    );
    h.open("a.py", TEXT);
    let (path, list) = h.until("diagnostics", || h.diagnostics().into_iter().next());
    assert_eq!(path, "a.py");
    assert_eq!(
        (list[0].start, list[0].end, list[0].severity.name(), list[0].message.as_str(), list[0].source.as_deref()),
        (6, 11, "warning", "bad word", Some("Fake (E1)"))
    );
    assert_eq!((list[1].start, list[1].end, list[1].severity.name(), list[1].source.as_deref()), (12, 18, "error", Some("lint")));
}

#[test]
fn pulls_diagnostics_after_changes_when_the_server_declares_support() {
    let h = harness(
        "pull",
        json!({ "capabilities": { "diagnosticProvider": {} }, "pull": [{ "range": range((0, 0), (0, 5)), "severity": 1, "message": "pulled" }] }),
        None,
    );
    h.open("a.py", TEXT);
    h.ready("a.py");
    h.until("first pull", || (!h.diagnostics().is_empty()).then_some(()));
    let before = h.diagnostics().len();
    h.languages.change("a.py", &[patch(0, 0, "x")]);
    h.until("pull after change", || (h.diagnostics().len() > before).then_some(()));
    let last = h.diagnostics().pop().unwrap().1;
    assert_eq!((last[0].start, last[0].end, last[0].message.as_str()), (0, 5, "pulled"));
}

fn sample_list() -> Value {
    json!({
        "isIncomplete": true,
        "items": [
            { "label": "world", "kind": 6, "textEdit": { "range": range((0, 6), (0, 8)), "newText": "world" }, "documentation": { "kind": "markdown", "value": "**docs**" }, "detail": "str", "sortText": "1", "filterText": "wor" },
            { "label": " print", "kind": 3, "insertText": "print(${1:value})", "insertTextFormat": 2, "additionalTextEdits": [{ "range": range((0, 0), (0, 0)), "newText": "import x\n" }] },
            { "label": "replaced", "textEdit": { "insert": range((0, 6), (0, 7)), "replace": range((0, 6), (0, 8)), "newText": "replaced" }, "preselect": true },
        ],
    })
}

#[test]
fn converts_completion_items() {
    let h = harness("completion", json!({ "capabilities": { "completionProvider": {} }, "completion": sample_list() }), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    let result = block_on(h.languages.completion("a.py", 8, Trigger::Invoked)).unwrap();
    assert!(result.value.incomplete);
    let items = &result.value.items;
    assert_eq!((items[0].label.as_str(), items[0].kind, items[0].edit.start, items[0].edit.end), ("world", Some("variable"), 6, 8));
    assert_eq!((items[1].label.as_str(), items[1].snippet, items[1].edit.start, items[1].edit.end), ("print", true, 6, 8));
    assert!(items[2].preselect);
}

#[test]
fn sends_the_trigger_and_carries_results_through_edits_made_in_flight() {
    let h = harness("inflight", json!({ "capabilities": { "completionProvider": {} }, "completion": sample_list(), "delay": 200 }), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    let pending = h.languages.completion("a.py", 8, Trigger::Character("o".into()));
    let languages = h.languages.clone();
    let typist = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        // Before the word: everything shifts by two.
        languages.change("a.py", &[Patch { start: 0, end: 0, text: "XX".into() }]);
    });
    let result = block_on(pending).unwrap();
    typist.join().unwrap();
    let request = &h.received("textDocument/completion")[0];
    assert_eq!(request["context"], json!({ "triggerKind": 2, "triggerCharacter": "o" }));
    assert_eq!(request["position"], json!({ "line": 0, "character": 8 }));
    assert_eq!(result.version, 2);
    assert_eq!((result.value.items[0].edit.start, result.value.items[0].edit.end), (8, 10));
    assert_eq!((result.value.items[1].additional_edits[0].start, result.value.items[1].additional_edits[0].end), (0, 0));
}

#[test]
fn converts_signatures_hover_definitions_and_formatting() {
    let h = harness(
        "features",
        json!({
            "capabilities": { "signatureHelpProvider": {}, "hoverProvider": true, "definitionProvider": true, "documentFormattingProvider": true },
            "signature": { "activeSignature": 1, "activeParameter": 1, "signatures": [
                { "label": "f(a)", "parameters": [{ "label": "a" }] },
                { "label": "f(a: int, ab: str)", "documentation": "Does f.", "parameters": [{ "label": "a: int" }, { "label": "ab: str" }] },
            ] },
            "hover": { "contents": [{ "language": "python", "value": "def f()" }, "plain", { "kind": "markdown", "value": "md" }] },
            "definition": [{ "targetUri": "file:///tmp/other%20file.py", "targetRange": range((0, 0), (9, 0)), "targetSelectionRange": range((3, 4), (3, 5)) }],
            "formatting": [{ "range": range((1, 0), (1, 6)), "newText": "SECOND" }],
        }),
        None,
    );
    h.open("a.py", TEXT);
    h.ready("a.py");
    let help = block_on(h.languages.signature_help("a.py", 3)).unwrap();
    assert_eq!(
        (help.label.as_str(), help.parameters.clone(), help.active_parameter, help.overloads.as_deref()),
        ("f(a: int, ab: str)", vec![(2, 8), (10, 17)], 1, Some("2/2"))
    );
    assert_eq!(block_on(h.languages.hover("a.py", 1)).as_deref(), Some("```python\ndef f()\n```\n\nplain\n\nmd"));
    let target = block_on(h.languages.definition("a.py", 1)).unwrap();
    assert_eq!((target.absolute, target.line, target.character), (PathBuf::from("/tmp/other file.py"), 3, 4));
    let edits = block_on(h.languages.format("a.py", 4, true));
    assert_eq!(edits.value, vec![code_lsp::Edit { start: 12, end: 18, text: "SECOND".into() }]);
}

#[test]
fn cancels_a_request_that_is_dropped() {
    let h = harness("cancel", json!({ "capabilities": { "hoverProvider": true }, "hover": { "contents": "x" }, "delay": 500 }), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    let mut pending = Box::pin(h.languages.hover("a.py", 1));
    // Poll until the request is on its way, then drop it.
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    h.until("hover request", || {
        let _ = pending.as_mut().poll(&mut cx);
        (!h.received("textDocument/hover").is_empty()).then_some(())
    });
    drop(pending);
    h.until("cancel", || (!h.received("$/cancelRequest").is_empty()).then_some(()));
}

#[test]
fn restarts_after_a_crash_and_opens_the_documents_again() {
    let h =
        harness("crash", json!({ "capabilities": { "hoverProvider": true }, "hover": { "contents": "ok" }, "crashOnHover": true }), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    // The server dies answering this.
    assert_eq!(block_on(h.languages.hover("a.py", 1)), None);
    h.languages.change("a.py", &[patch(0, 0, "x")]);
    h.until("didOpen again", || (h.received("textDocument/didOpen").len() == 2).then_some(()));
    h.ready("a.py");
    let open = &h.received("textDocument/didOpen")[1]["textDocument"];
    assert_eq!((open["text"].clone(), open["version"].clone()), (json!(format!("x{TEXT}")), json!(2)));
    assert_eq!(block_on(h.languages.hover("a.py", 1)).as_deref(), Some("ok"));
}

#[test]
fn gives_up_after_repeated_crashes_and_says_why() {
    let root = scratch("dying");
    let dying = ServerSpec {
        id: "pyright",
        name: "Dying",
        languages: &["python"],
        source: Source::System,
        install: None,
        markers: vec![],
        resolve: Arc::new(|_: &Toolchain| {
            Some(Launch {
                path: "sh".into(),
                command: "/bin/sh".into(),
                args: vec!["-c".into(), "echo 'boom: bad config' >&2; exit 2".into()],
                env: vec![],
                bundled: false,
            })
        }),
    };
    let mut options = Options::new(root.clone(), root.clone(), Arc::new(Toolchain::new(ToolchainOptions::default())), Arc::new(|_| {}));
    options.servers = vec![dying];
    options.restart_delay = Duration::from_millis(10);
    let failing = LanguageServers::new(options);
    failing.open("b.py", &root.join("b.py"), "python", Rope::from_str("x"));
    let end = Instant::now() + Duration::from_secs(10);
    while failing.state("b.py").status != Status::Failed {
        assert!(Instant::now() < end, "never failed: {:?}", failing.state("b.py"));
        std::thread::sleep(Duration::from_millis(20));
    }
    let message = failing.state("b.py").message.unwrap_or_default();
    assert!(message.contains("boom: bad config") && message.contains("keeps stopping"), "{message}");
    failing.dispose();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn stops_a_server_after_its_last_document_closes() {
    let h = harness("idle", json!({}), Some(Duration::from_millis(50)));
    h.open("a.py", TEXT);
    h.ready("a.py");
    h.languages.close("a.py");
    h.until("shutdown and exit", || (!h.received("exit").is_empty()).then_some(()));
    assert!(!h.received("shutdown").is_empty());
}

#[test]
fn shuts_servers_down_on_dispose() {
    let h = harness("dispose", json!({}), None);
    h.open("a.py", TEXT);
    h.ready("a.py");
    let pids = h.languages.running_pids();
    assert_eq!(pids.len(), 1);
    h.languages.dispose();
    let methods: Vec<String> = h.log().iter().filter_map(|m| m.get("method").and_then(Value::as_str).map(str::to_owned)).collect();
    assert!(methods.contains(&"shutdown".into()) && methods.contains(&"exit".into()), "{methods:?}");
    // The process is gone.
    std::thread::sleep(Duration::from_millis(50));
    assert_ne!(unsafe { libc_kill(pids[0]) }, 0);
}

unsafe fn libc_kill(pid: i32) -> i32 {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    unsafe { kill(pid, 0) }
}

#[test]
fn starts_one_server_per_project_root_at_the_nearest_marker() {
    let h = harness("projects", json!({}), None);
    std::fs::create_dir_all(h.root.join("proj/pkg")).unwrap();
    std::fs::write(h.root.join("proj/pyproject.toml"), "").unwrap();
    h.open("proj/pkg/a.py", TEXT);
    h.open("proj/b.py", TEXT);
    // No marker: its own folder, not the vault.
    h.open("loose/c.py", TEXT);
    h.open("loose/d.py", TEXT);
    h.ready("proj/pkg/a.py");
    h.ready("loose/c.py");
    h.until("two servers", || (h.received("initialize").len() == 2).then_some(()));
    let mut roots: Vec<String> = h.received("initialize").iter().map(|p| p["rootUri"].as_str().unwrap().to_owned()).collect();
    roots.sort();
    assert_eq!(roots, vec![code_lsp::convert::file_uri(&h.root.join("loose")), code_lsp::convert::file_uri(&h.root.join("proj"))]);
    h.until("four opens", || (h.received("textDocument/didOpen").len() == 4).then_some(()));
    assert_eq!(project_root(&["pyproject.toml"], &h.root.join("proj/pkg/a.py"), &h.root), (h.root.join("proj"), true));
}

#[test]
fn reports_the_install_hint_for_a_missing_server() {
    let root = scratch("missing");
    let spec = ServerSpec {
        id: "pyright",
        name: "Fake",
        languages: &["python"],
        source: Source::System,
        install: Some("pip install fake"),
        markers: vec![],
        resolve: Arc::new(|_: &Toolchain| None),
    };
    let mut options = Options::new(root.clone(), root.clone(), Arc::new(Toolchain::new(ToolchainOptions::default())), Arc::new(|_| {}));
    options.servers = vec![spec];
    let languages = LanguageServers::new(options);
    languages.open("a.py", &root.join("a.py"), "python", Rope::from_str("x"));
    for _ in 0..200 {
        if languages.state("a.py").status == Status::Missing {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = languages.state("a.py");
    assert_eq!((state.status, state.server.as_deref()), (Status::Missing, Some("Fake")));
    assert!(state.message.unwrap_or_default().contains("pip install fake"));
    let servers = languages.servers();
    assert_eq!(servers.len(), 1);
    assert_eq!((servers[0].id, servers[0].available, servers[0].install), ("pyright", false, Some("pip install fake")));
    languages.dispose();
    let _ = std::fs::remove_dir_all(root);
}
