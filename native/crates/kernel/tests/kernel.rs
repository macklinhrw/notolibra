//! Runs real kernels. Needs a Python with ipykernel: `KERNEL_TEST_PYTHON`,
//! else the first discovered Python kernel that imports it; without one the
//! tests print a note and pass.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use kernel::{DiscoverOptions, InterruptMode, Kernel, KernelEvent, KernelSpec, KernelStatus, discover};
use serde_json::json;

fn imports_ipykernel(python: &str) -> bool {
    std::process::Command::new(python)
        .args(["-c", "import ipykernel.kernelapp"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn test_python() -> Option<String> {
    static PYTHON: OnceLock<Option<String>> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            if let Ok(python) = std::env::var("KERNEL_TEST_PYTHON") {
                return Some(python);
            }
            discover(&DiscoverOptions::default())
                .into_iter()
                .filter(|spec| spec.language == "python")
                .filter_map(|spec| spec.argv.first().cloned())
                .find(|python| python.starts_with('/') && imports_ipykernel(python))
        })
        .clone()
}

fn python_spec(python: &str) -> KernelSpec {
    KernelSpec {
        name: "test".into(),
        display_name: "Test Python".into(),
        language: "python".into(),
        argv: vec![python.into(), "-m".into(), "ipykernel_launcher".into(), "-f".into(), "{connection_file}".into()],
        env: HashMap::new(),
        interrupt_mode: InterruptMode::Signal,
        source: PathBuf::from("/"),
    }
}

type Events = Arc<(Mutex<Vec<KernelEvent>>, Condvar)>;

struct Harness {
    kernel: Kernel,
    events: Events,
}

impl Harness {
    fn start(spec: &KernelSpec) -> Harness {
        let events: Events = Arc::default();
        let sink = events.clone();
        let on_event = Arc::new(move |event: KernelEvent| {
            sink.0.lock().unwrap().push(event);
            sink.1.notify_all();
        });
        let kernel = Kernel::start(spec, &std::env::temp_dir(), None, on_event).expect("kernel starts");
        Harness { kernel, events }
    }

    /// Waits until `done` holds for the events so far; returns them.
    fn wait_for(&self, timeout: Duration, done: impl Fn(&[KernelEvent]) -> bool) -> Vec<KernelEvent> {
        let deadline = Instant::now() + timeout;
        let mut events = self.events.0.lock().unwrap();
        while !done(&events) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out; events: {events:#?}");
            events = self.events.1.wait_timeout(events, left).unwrap().0;
        }
        events.clone()
    }

    /// The events for request `id`, once it has replied.
    fn reply(&self, id: &str, timeout: Duration) -> Vec<KernelEvent> {
        let events = self.wait_for(timeout, |events| {
            events.iter().any(|event| matches!(event, KernelEvent::ExecuteReply { parent, .. } if parent == id))
        });
        events.into_iter().filter(|event| parent_of(event) == Some(id)).collect()
    }

    fn run(&self, code: &str) -> Vec<KernelEvent> {
        let id = self.kernel.execute(code);
        self.reply(&id, Duration::from_secs(30))
    }
}

fn parent_of(event: &KernelEvent) -> Option<&str> {
    match event {
        KernelEvent::ExecuteInput { parent, .. }
        | KernelEvent::Output { parent, .. }
        | KernelEvent::ClearOutput { parent, .. }
        | KernelEvent::ExecuteReply { parent, .. }
        | KernelEvent::InputRequest { parent, .. } => Some(parent),
        _ => None,
    }
}

fn outputs(events: &[KernelEvent]) -> Vec<serde_json::Value> {
    events.iter().filter_map(|event| if let KernelEvent::Output { output, .. } = event { Some(output.clone()) } else { None }).collect()
}

fn reply_status(events: &[KernelEvent]) -> (String, Option<i64>) {
    events
        .iter()
        .find_map(|event| {
            if let KernelEvent::ExecuteReply { status, execution_count, .. } = event {
                Some((status.clone(), *execution_count))
            } else {
                None
            }
        })
        .unwrap()
}

fn process_alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

macro_rules! need_python {
    () => {
        match test_python() {
            Some(python) => python,
            None => {
                eprintln!("note: skipping: no Python with ipykernel (set KERNEL_TEST_PYTHON)");
                return;
            }
        }
    };
}

#[test]
fn prints_what_discovery_finds() {
    let started = Instant::now();
    let path = std::env::var("PATH").ok();
    for spec in discover(&DiscoverOptions { notebook_dir: None, path_env: path }) {
        println!("{:<28} {:<36} {:?} {}", spec.name, spec.display_name, spec.interrupt_mode, spec.argv.join(" "));
    }
    println!("discovery took {:?}", started.elapsed());
}

#[test]
fn stream_result_and_error() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));

    let events = harness.run("print('hello')");
    assert_eq!(
        outputs(&events),
        [json!({"output_type": "stream", "name": "stdout", "text": "hello\n"})],
        "{:#?}",
        harness.wait_for(Duration::ZERO, |_| true)
    );
    assert_eq!(reply_status(&events).0, "ok");

    let events = harness.run("1+1");
    let (status, count) = reply_status(&events);
    assert_eq!(status, "ok");
    let count = count.expect("execution count");
    assert!(events.contains(&KernelEvent::ExecuteInput { parent: parent_of(&events[0]).unwrap().into(), execution_count: count }));
    assert_eq!(
        outputs(&events),
        [json!({"output_type": "execute_result", "execution_count": count, "data": {"text/plain": "2"}, "metadata": {}})]
    );

    let events = harness.run("1/0");
    assert_eq!(reply_status(&events).0, "error");
    let error = &outputs(&events)[0];
    assert_eq!(error["output_type"], "error");
    assert_eq!(error["ename"], "ZeroDivisionError");
    assert_eq!(error["evalue"], "division by zero");
    assert!(error["traceback"].as_array().is_some_and(|lines| !lines.is_empty()));

    assert!(
        harness
            .wait_for(Duration::from_secs(5), |events| events.last() == Some(&KernelEvent::Status(KernelStatus::Idle)))
            .contains(&KernelEvent::Status(KernelStatus::Starting))
    );
}

#[test]
fn displays_and_updates() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let events =
        harness.run(&format!("from IPython.display import display, Image\nimport base64\ndisplay(Image(data=base64.b64decode('{PNG}')))"));
    let output = &outputs(&events)[0];
    assert_eq!(output["output_type"], "display_data");
    assert_eq!(output["data"]["image/png"].as_str().map(str::trim), Some(PNG));
    assert!(output.get("transient").is_none());

    let events = harness.run("h = display('a', display_id=True)\nh.update('b')");
    let output = &outputs(&events)[0];
    let display_id = output["transient"]["display_id"].as_str().expect("display id").to_string();
    assert_eq!(output["data"]["text/plain"], "'a'");
    let update =
        harness.wait_for(Duration::from_secs(5), |events| events.iter().any(|event| matches!(event, KernelEvent::UpdateDisplay { .. })));
    let (id, output) = update
        .iter()
        .find_map(|event| {
            if let KernelEvent::UpdateDisplay { display_id, output } = event { Some((display_id.clone(), output.clone())) } else { None }
        })
        .unwrap();
    assert_eq!(id, display_id);
    assert_eq!(output["data"]["text/plain"], "'b'");
}

#[test]
fn input_round_trip() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));
    let id = harness.kernel.execute("x = input('name? ')\nprint('got', x)");
    harness.wait_for(Duration::from_secs(30), |events| {
        events.contains(&KernelEvent::InputRequest { parent: id.clone(), prompt: "name? ".into(), password: false })
    });
    harness.kernel.input_reply("Ada");
    let events = harness.reply(&id, Duration::from_secs(10));
    assert!(outputs(&events).contains(&json!({"output_type": "stream", "name": "stdout", "text": "got Ada\n"})), "{events:#?}");
}

#[test]
fn interrupt_stops_a_sleep() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));
    let id = harness.kernel.execute("import time\ntime.sleep(30)");
    harness.wait_for(Duration::from_secs(30), |events| {
        events.iter().any(|event| matches!(event, KernelEvent::ExecuteInput { parent, .. } if *parent == id))
    });
    std::thread::sleep(Duration::from_millis(200));
    let interrupted = Instant::now();
    harness.kernel.interrupt();
    let events = harness.reply(&id, Duration::from_secs(2));
    assert!(interrupted.elapsed() < Duration::from_secs(2));
    assert_eq!(reply_status(&events).0, "error");
    assert!(outputs(&events).iter().any(|output| output["ename"] == "KeyboardInterrupt"), "{events:#?}");
}

#[test]
fn restart_forgets_state() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));
    assert_eq!(reply_status(&harness.run("x = 5")).0, "ok");
    let old_pid = harness.kernel.pid().unwrap();
    harness.kernel.restart().unwrap();
    let new_pid = harness.kernel.pid().unwrap();
    assert_ne!(old_pid, new_pid);
    assert!(!process_alive(old_pid), "the old kernel is gone");
    let events = harness.run("x");
    assert_eq!(reply_status(&events).0, "error");
    assert_eq!(outputs(&events)[0]["ename"], "NameError");
    let all = harness.wait_for(Duration::from_secs(1), |_| true);
    let restarting = all.iter().position(|event| *event == KernelEvent::Status(KernelStatus::Restarting)).expect("Restarting");
    assert_eq!(all[restarting + 1], KernelEvent::Status(KernelStatus::Starting));
}

#[test]
fn shutdown_leaves_no_process() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));
    // A child process of the kernel's goes too.
    let events = harness.run("import subprocess\np = subprocess.Popen(['sleep', '60'])\nprint(p.pid)");
    let child: u32 = outputs(&events)[0]["text"].as_str().unwrap().trim().parse().unwrap();
    let pid = harness.kernel.pid().unwrap();
    assert!(process_alive(pid) && process_alive(child));
    let started = Instant::now();
    harness.kernel.shutdown();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(!process_alive(pid), "kernel {pid} still running");
    assert!(!process_alive(child), "kernel's child {child} still running");
    assert_eq!(harness.kernel.pid(), None);
    assert!(harness.wait_for(Duration::from_secs(1), |_| true).contains(&KernelEvent::Status(KernelStatus::Dead)));
    // Requests after shutdown are answered at once.
    let id = harness.kernel.execute("1");
    harness.reply(&id, Duration::from_secs(1));
}

#[test]
fn drop_kills_the_kernel() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));
    let pid = harness.kernel.pid().unwrap();
    drop(harness);
    assert!(!process_alive(pid));
}

/// Doesn't need Python: a "kernel" that fails the way a Python without
/// ipykernel does.
#[test]
fn failed_start_explains_itself() {
    let mut spec = python_spec("/bin/sh");
    spec.argv = vec![
        "sh".into(),
        "-c".into(),
        "echo '/x/python: No module named ipykernel_launcher' >&2; exit 1".into(),
        "{connection_file}".into(),
    ];
    let events: Events = Arc::default();
    let sink = events.clone();
    let kernel = Kernel::start(
        &spec,
        &std::env::temp_dir(),
        Some("/usr/bin:/bin"),
        Arc::new(move |event| {
            sink.0.lock().unwrap().push(event);
            sink.1.notify_all();
        }),
    )
    .unwrap();
    let harness = Harness { kernel, events };
    let id = harness.kernel.execute("1");
    let events = harness.reply(&id, Duration::from_secs(10));
    assert_eq!(reply_status(&events).0, "aborted");
    // The reason comes before the requests it aborted.
    let events = harness.wait_for(Duration::from_secs(1), |_| true);
    let problem_at = events.iter().position(|event| matches!(event, KernelEvent::Problem(_))).expect("a Problem");
    let reply_at = events.iter().position(|event| matches!(event, KernelEvent::ExecuteReply { .. })).unwrap();
    assert!(problem_at < reply_at, "{events:#?}");
    assert!(events.contains(&KernelEvent::Status(KernelStatus::Dead)));
    let problem =
        events.iter().find_map(|event| if let KernelEvent::Problem(problem) = event { Some(problem.clone()) } else { None }).unwrap();
    assert!(problem.contains("exited with code 1") && problem.contains("No module named ipykernel_launcher"), "{problem}");

    // And a program that doesn't exist fails to start at all.
    let mut missing = python_spec("/no/such/python");
    missing.argv[0] = "/no/such/python".into();
    assert!(Kernel::start(&missing, &std::env::temp_dir(), None, Arc::new(|_| {})).is_err());
}

#[test]
fn comms_go_both_ways() {
    let python = need_python!();
    let harness = Harness::start(&python_spec(&python));
    // The kernel opens a comm (as ipywidgets does for each widget) and sends on it.
    let events = harness.run(
        "from ipykernel.comm import Comm\nc = Comm(target_name='test.target', data={'a': 1}, buffers=[b'\\x01\\x02'])\nc.send({'b': 2})\ngot = []\nc.on_msg(lambda m: got.append(m['content']['data']))",
    );
    let _ = events;
    let all = harness.wait_for(Duration::from_secs(10), |events| events.iter().any(|e| matches!(e, KernelEvent::CommMsg { .. })));
    let (comm_id, buffers) = all
        .iter()
        .find_map(|e| match e {
            KernelEvent::CommOpen { comm_id, target_name, data, buffers, .. } if target_name == "test.target" && data["a"] == 1 => {
                Some((comm_id.clone(), buffers.clone()))
            }
            _ => None,
        })
        .expect("comm_open arrives");
    assert_eq!(buffers, vec![vec![1u8, 2]]);
    assert!(all.iter().any(|e| matches!(e, KernelEvent::CommMsg { comm_id: id, data, .. } if *id == comm_id && data["b"] == 2)));
    // The app sends back; the kernel's handler gets it.
    harness.kernel.comm_msg(&comm_id, json!({"method": "update", "state": {"value": 7}}), Vec::new());
    std::thread::sleep(Duration::from_millis(500));
    let events = harness.run("print(got)");
    assert!(
        outputs(&events)
            .contains(&json!({"output_type": "stream", "name": "stdout", "text": "[{'method': 'update', 'state': {'value': 7}}]\n"})),
        "{events:#?}"
    );
    // Closing reaches the app.
    harness.run("c.close()");
    harness.wait_for(Duration::from_secs(10), |events| {
        events.iter().any(|e| matches!(e, KernelEvent::CommClose { comm_id: id } if *id == comm_id))
    });
}
