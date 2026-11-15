//! Jupyter kernels for the Code applet's notebooks (October 31, 2026):
//! the user's installed kernelspecs, started directly (no Jupyter server),
//! spoken to over the Jupyter messaging protocol.
//!
//! INTERFACE CONTRACT (the app is written against these items; keep their
//! names and shapes): [`KernelSpec`], [`discover`], [`DiscoverOptions`],
//! [`Kernel`], [`KernelEvent`], [`KernelStatus`].
//!
//! Outputs arrive as nbformat 4 output objects (`serde_json::Value`
//! objects with `output_type` `stream`, `display_data`, `execute_result` or
//! `error`, shaped exactly as they are stored in an `.ipynb`), so the app
//! stores them as they come. One exception: a `display_data` or
//! `execute_result` that has a `display_id` carries a top-level
//! `"transient": {"display_id": …}` field (so a later
//! [`KernelEvent::UpdateDisplay`] can find it); nbformat has no such
//! field, so the app strips `transient` before saving.
//!
//! Threading: each [`Kernel`] has its own thread running a private
//! single-threaded tokio runtime for the ZeroMQ sockets; nothing tokio
//! appears in this API. `on_event` is called on that thread, in order.
//!
//! Upstream (nteract, BSD-3-Clause, used as crates.io dependencies):
//! `jupyter-protocol` 2.0.3, `jupyter-zmq-client` 3.0.1 (formerly
//! runtimelib; `tokio-runtime` + `ring` features) and `zeromq` 0.7.0, from
//! <https://github.com/runtimed/runtimed>.

mod discover;
mod messages;
mod session;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use session::Command;

/// How a kernel is interrupted (`interrupt_mode` in `kernel.json`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InterruptMode {
    /// SIGINT to the kernel's process (the default).
    #[default]
    Signal,
    /// An `interrupt_request` on the control channel.
    Message,
}

/// An installed kernel (`kernel.json`), or one made for a Python
/// environment that has ipykernel but no kernelspec.
#[derive(Clone, Debug, PartialEq)]
pub struct KernelSpec {
    /// The kernelspec's folder name (`python3`, `cs224n`): what a notebook's
    /// `metadata.kernelspec.name` names.
    pub name: String,
    pub display_name: String,
    /// `python`, `julia`, `R`…
    pub language: String,
    /// The command, with `{connection_file}` where the connection file goes.
    pub argv: Vec<String>,
    pub env: HashMap<String, String>,
    pub interrupt_mode: InterruptMode,
    /// Where it was found (the kernelspec's folder, or the environment's).
    pub source: PathBuf,
}

/// Where to look besides the standard places.
#[derive(Clone, Debug, Default)]
pub struct DiscoverOptions {
    /// The notebook's folder: a `.venv`/`venv` in it or an ancestor with
    /// ipykernel is offered too.
    pub notebook_dir: Option<PathBuf>,
    /// `PATH` as the user's login shell has it (a GUI app's is minimal):
    /// used to find `python3` and to resolve a bare `argv[0]`.
    pub path_env: Option<String>,
}

/// Every kernel found: kernelspec folders (Jupyter's data dirs, `JUPYTER_PATH`,
/// each conda/venv environment's `share/jupyter/kernels`), then Python
/// environments with ipykernel and no kernelspec. Deduplicated by name,
/// first found first. Blocking (reads folders, may run Python briefly); off
/// the UI thread.
///
/// Kernelspecs inside an environment (every conda env ships a `python3`
/// titled "Python 3 (ipykernel)") are titled after it ("Python 3.10 (llm)"),
/// and when their name is already taken they're named after the environment
/// (`conda-env-llm-py`) rather than hidden. Made-up kernels are named
/// `conda-env-<env>-py`, `venv-<project>-py`, or `python3` for the
/// `python3` on `PATH`, never a name a real kernelspec has.
pub fn discover(options: &DiscoverOptions) -> Vec<KernelSpec> {
    discover::discover(options)
}

/// A kernel's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelStatus {
    Starting,
    Idle,
    Busy,
    Restarting,
    /// The process ended (crashed, or shut down).
    Dead,
}

/// What a kernel tells the notebook. `parent` is the id [`Kernel::execute`]
/// returned for the request it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub enum KernelEvent {
    Status(KernelStatus),
    /// The request started running, with its execution count.
    ExecuteInput {
        parent: String,
        execution_count: i64,
    },
    /// An nbformat output object to append to the request's cell.
    Output {
        parent: String,
        output: serde_json::Value,
    },
    /// `clear_output`: with `wait`, clear when the next output arrives.
    ClearOutput {
        parent: String,
        wait: bool,
    },
    /// `update_display_data`: replace every output with this
    /// `transient.display_id` (in any cell) with `output`.
    UpdateDisplay {
        display_id: String,
        output: serde_json::Value,
    },
    /// The request finished: `status` is `ok`, `error` or `aborted`.
    ExecuteReply {
        parent: String,
        status: String,
        execution_count: Option<i64>,
    },
    /// `input()`: the kernel waits for [`Kernel::input_reply`].
    InputRequest {
        parent: String,
        prompt: String,
        password: bool,
    },
    /// `comm_open` from the kernel (ipywidgets' `jupyter.widget` models):
    /// `data` is the message's content data, `buffers` its binary buffers.
    CommOpen {
        parent: String,
        comm_id: String,
        target_name: String,
        data: serde_json::Value,
        buffers: Vec<Vec<u8>>,
    },
    /// `comm_msg` from the kernel (a widget's state changed, or a custom message).
    CommMsg {
        parent: String,
        comm_id: String,
        data: serde_json::Value,
        buffers: Vec<Vec<u8>>,
    },
    /// `comm_close`: the comm (and its widget) is gone.
    CommClose {
        comm_id: String,
    },
    /// Something went wrong outside a request (the kernel failed to start,
    /// its process exited): a message for the user.
    Problem(String),
}

/// A running kernel. Dropping it shuts the kernel down.
pub struct Kernel {
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    pid: Arc<AtomicU32>,
    interrupt_mode: InterruptMode,
    on_event: Arc<dyn Fn(KernelEvent) + Send + Sync>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Kernel {
    /// Starts `spec` in `cwd` (the notebook's folder). Events arrive on
    /// `on_event`, from a background thread.
    ///
    /// Returns once the process has been spawned (an `Err` if it couldn't
    /// be); the kernel then reports [`KernelStatus::Starting`] until it's
    /// idle. Requests made meanwhile wait. A kernel that exits while
    /// starting (say, its Python lacks ipykernel) reports
    /// [`KernelStatus::Dead`] and a [`KernelEvent::Problem`] with the last
    /// lines it printed.
    pub fn start(
        spec: &KernelSpec,
        cwd: &Path,
        path_env: Option<&str>,
        on_event: Arc<dyn Fn(KernelEvent) + Send + Sync>,
    ) -> Result<Kernel, String> {
        let (commands, commands_rx) = tokio::sync::mpsc::unbounded_channel();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let pid = Arc::new(AtomicU32::new(0));
        let launch = session::Launch {
            spec: spec.clone(),
            cwd: cwd.to_path_buf(),
            path_env: path_env.map(str::to_owned),
            on_event: on_event.clone(),
            pid: pid.clone(),
        };
        let thread = std::thread::Builder::new()
            .name(format!("kernel {}", spec.name))
            .spawn(move || session::run(launch, commands_rx, started_tx))
            .map_err(|error| format!("Couldn't start the kernel's thread: {error}"))?;
        match started_rx.recv() {
            Ok(Ok(())) => Ok(Kernel { commands, pid, interrupt_mode: spec.interrupt_mode, on_event, thread: Mutex::new(Some(thread)) }),
            Ok(Err(problem)) => {
                let _ = thread.join();
                Err(problem)
            }
            Err(_) => Err("The kernel's thread stopped unexpectedly.".into()),
        }
    }

    /// Runs `code`; returns the request's id (the events' `parent`).
    /// Requests queue in the kernel, in order.
    ///
    /// Every request gets an [`KernelEvent::ExecuteReply`]: `aborted` when
    /// an earlier cell failed, or the kernel died, restarted or was shut
    /// down before running it.
    pub fn execute(&self, code: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        if self.commands.send(Command::Execute { id: id.clone(), code: code.to_string() }).is_err() {
            (self.on_event)(KernelEvent::ExecuteReply { parent: id.clone(), status: "aborted".into(), execution_count: None });
        }
        id
    }

    /// Stops what's running (by the spec's interrupt mode). Signals go to
    /// the kernel's process group, as Jupyter's own client does.
    pub fn interrupt(&self) {
        match self.interrupt_mode {
            InterruptMode::Signal => session::kill_group(self.pid.load(Ordering::SeqCst), libc::SIGINT),
            InterruptMode::Message => {
                let _ = self.commands.send(Command::InterruptMessage);
            }
        }
    }

    /// Restarts the process (same spec and folder); queued requests are dropped.
    ///
    /// Blocks while the old process shuts down (up to about a second) and
    /// the new one is spawned; events: `Restarting`, then `Starting`, then
    /// `Idle`.
    pub fn restart(&self) -> Result<(), String> {
        let (reply, result) = std::sync::mpsc::channel();
        self.commands.send(Command::Restart(reply)).map_err(|_| "The kernel has been shut down.".to_string())?;
        result.recv().unwrap_or_else(|_| Err("The kernel has been shut down.".into()))
    }

    /// Answers an [`KernelEvent::InputRequest`].
    pub fn input_reply(&self, value: &str) {
        let _ = self.commands.send(Command::InputReply(value.to_string()));
    }

    /// Sends a `comm_msg` to the kernel (a widget's state changed in the
    /// app: `{"method": "update", "state": {...}}`, or a button's
    /// `{"method": "custom", "content": {"event": "click"}}`).
    pub fn comm_msg(&self, comm_id: &str, data: serde_json::Value, buffers: Vec<Vec<u8>>) {
        let _ = self.commands.send(Command::CommMsg { comm_id: comm_id.to_string(), data, buffers });
    }

    /// The kernel process's id, while it runs.
    pub fn pid(&self) -> Option<u32> {
        Some(self.pid.load(Ordering::SeqCst)).filter(|pid| *pid != 0)
    }

    /// Shuts the kernel down (a `shutdown_request`, then the process is
    /// killed if it hasn't exited within a second).
    ///
    /// Blocks until it's gone, along with anything left in its process
    /// group and its connection file. Later calls do nothing.
    pub fn shutdown(&self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.lock().unwrap().take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        self.shutdown();
    }
}
