//! The kernel's background thread: it owns the kernel process and its
//! ZeroMQ sockets, runs a single-threaded tokio runtime (private to this
//! crate; the app only sees [`KernelEvent`]s), and restarts or shuts the
//! process down when asked.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jupyter_protocol::connection_info::Transport;
use jupyter_protocol::{
    CommId, CommMsg, ConnectionInfo, ExecuteRequest, InputReply, InterruptRequest, JupyterMessage, KernelInfoRequest, ShutdownRequest,
};
use jupyter_zmq_client::Connection;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::{KernelEvent, KernelSpec, KernelStatus, messages};

/// How long the kernel may take to bind its sockets after it starts.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a kernel gets to exit after a `shutdown_request`.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);
/// How often the kernel is asked for `kernel_info` until its iopub
/// messages arrive (a SUB socket misses what's published before it joins,
/// so requests wait until iopub is known to be flowing).
const NUDGE_INTERVAL: Duration = Duration::from_millis(250);
/// Lines of the kernel's stdout/stderr kept for error messages.
const OUTPUT_TAIL_LINES: usize = 40;

pub(crate) type OnEvent = Arc<dyn Fn(KernelEvent) + Send + Sync>;

pub(crate) enum Command {
    Execute {
        id: String,
        code: String,
    },
    /// An `interrupt_request` (for kernels whose interrupt mode is
    /// `message`; signals are sent from the caller's thread).
    InterruptMessage,
    InputReply(String),
    CommMsg {
        comm_id: String,
        data: Value,
        buffers: Vec<Vec<u8>>,
    },
    Restart(std::sync::mpsc::Sender<Result<(), String>>),
    Shutdown,
}

pub(crate) struct Launch {
    pub spec: KernelSpec,
    pub cwd: PathBuf,
    pub path_env: Option<String>,
    pub on_event: OnEvent,
    /// The running process's id (0 while there is none), shared with
    /// [`crate::Kernel`] for `pid()` and signal interrupts.
    pub pid: Arc<AtomicU32>,
}

/// Runs on the kernel's thread until it's shut down. `started` gets the
/// first start's result.
pub(crate) fn run(launch: Launch, commands: UnboundedReceiver<Command>, started: std::sync::mpsc::Sender<Result<(), String>>) {
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = started.send(Err(format!("Couldn't start the kernel's runtime: {error}")));
            return;
        }
    };
    runtime.block_on(async move {
        let (incoming_tx, incoming) = tokio::sync::mpsc::unbounded_channel();
        let mut driver = Driver {
            launch,
            status: None,
            generation: 0,
            incoming_tx,
            process: None,
            pending: Vec::new(),
            outstanding: Vec::new(),
            held_replies: HashMap::new(),
            idle_seen: HashSet::new(),
        };
        let result = driver.start_process();
        let ok = result.is_ok();
        let _ = started.send(result);
        if ok {
            driver.run(commands, incoming).await;
        }
    });
}

/// A message from one of the kernel's sockets, tagged with the process
/// generation it came from (messages from a process that was restarted
/// away are dropped).
type Incoming = (u64, Channel, JupyterMessage);

#[derive(Clone, Copy, Debug)]
enum Channel {
    Shell,
    IoPub,
    Stdin,
    Control,
}

/// The connected sockets' senders and readers, or why they couldn't connect.
type Connected = Result<(Senders, Vec<JoinHandle<()>>), String>;

/// The sending halves of the kernel's sockets.
struct Senders {
    shell: Connection<zeromq::DealerSendHalf>,
    control: Connection<zeromq::DealerSendHalf>,
    stdin: Connection<zeromq::DealerSendHalf>,
}

struct Process {
    child: Option<tokio::process::Child>,
    pid: u32,
    connection_file: PathBuf,
    output_tail: Arc<Mutex<VecDeque<String>>>,
    connecting: Option<JoinHandle<Connected>>,
    senders: Option<Senders>,
    tasks: Vec<JoinHandle<()>>,
    /// iopub messages are arriving: requests can be sent.
    ready: bool,
    next_nudge: Option<Instant>,
    /// The kernel's pending `input_request`, answered by `input_reply`.
    input_request: Option<JupyterMessage>,
}

struct Driver {
    launch: Launch,
    status: Option<KernelStatus>,
    generation: u64,
    incoming_tx: UnboundedSender<Incoming>,
    process: Option<Process>,
    /// Requests waiting for the kernel to be ready.
    pending: Vec<(String, String)>,
    /// Requests sent (or pending) without an `execute_reply` yet.
    outstanding: Vec<String>,
    /// `execute_reply`s waiting for their request's iopub `idle`: the shell
    /// and iopub sockets aren't ordered against each other, and the idle
    /// comes after the request's last output, so holding the reply until
    /// then makes [`KernelEvent::ExecuteReply`] a request's last event.
    held_replies: HashMap<String, KernelEvent>,
    /// Requests whose idle came before their reply.
    idle_seen: HashSet<String>,
}

enum Wake {
    Command(Option<Command>),
    Message(Incoming),
    Exited(std::io::Result<ExitStatus>),
    Connected(Connected),
    Nudge,
}

impl Driver {
    fn emit(&self, event: KernelEvent) {
        (self.launch.on_event)(event);
    }

    fn set_status(&mut self, status: KernelStatus) {
        if self.status != Some(status) {
            self.status = Some(status);
            self.emit(KernelEvent::Status(status));
        }
    }

    async fn run(&mut self, mut commands: UnboundedReceiver<Command>, mut incoming: UnboundedReceiver<Incoming>) {
        loop {
            let wake = {
                let process = self.process.as_mut();
                let (child, connecting, next_nudge) = match process {
                    Some(process) => (process.child.as_mut(), process.connecting.as_mut(), process.next_nudge),
                    None => (None, None, None),
                };
                tokio::select! {
                    command = commands.recv() => Wake::Command(command),
                    Some(message) = incoming.recv() => Wake::Message(message),
                    status = wait_child(child) => Wake::Exited(status),
                    result = wait_connected(connecting) => Wake::Connected(result),
                    _ = wait_until(next_nudge) => Wake::Nudge,
                }
            };
            match wake {
                Wake::Command(None) | Wake::Command(Some(Command::Shutdown)) => {
                    self.stop_process().await;
                    self.set_status(KernelStatus::Dead);
                    return;
                }
                Wake::Command(Some(command)) => self.command(command).await,
                Wake::Message((generation, channel, message)) => {
                    if generation == self.generation {
                        self.message(channel, message).await;
                    }
                }
                Wake::Exited(status) => self.exited(status).await,
                Wake::Connected(result) => self.connected(result).await,
                Wake::Nudge => {
                    if let Some(process) = self.process.as_mut() {
                        process.next_nudge = Some(Instant::now() + NUDGE_INTERVAL);
                        if let Some(senders) = process.senders.as_mut() {
                            send(&mut senders.shell, KernelInfoRequest {}.into()).await;
                        }
                    }
                }
            }
        }
    }

    async fn command(&mut self, command: Command) {
        match command {
            Command::Execute { id, code } => {
                let Some(process) = self.process.as_mut() else {
                    self.emit(KernelEvent::ExecuteReply { parent: id, status: "aborted".into(), execution_count: None });
                    return;
                };
                self.outstanding.push(id.clone());
                if process.ready {
                    self.send_execute(id, code).await;
                } else {
                    self.pending.push((id, code));
                }
            }
            Command::InterruptMessage => {
                if let Some(senders) = self.process.as_mut().and_then(|process| process.senders.as_mut()) {
                    send(&mut senders.control, InterruptRequest {}.into()).await;
                }
            }
            Command::InputReply(value) => {
                let Some(process) = self.process.as_mut() else { return };
                let (Some(request), Some(senders)) = (process.input_request.take(), process.senders.as_mut()) else { return };
                let reply = InputReply { value, ..Default::default() }.as_child_of(&request);
                send(&mut senders.stdin, reply).await;
            }
            Command::CommMsg { comm_id, data, buffers } => {
                let Some(senders) = self.process.as_mut().and_then(|process| process.senders.as_mut()) else { return };
                let data = match data {
                    Value::Object(map) => map,
                    _ => Default::default(),
                };
                let mut message: JupyterMessage = CommMsg { comm_id: CommId(comm_id), data }.into();
                message.header.username = "notolibra".into();
                let message = message.with_buffers(buffers.into_iter().map(Into::into).collect());
                send(&mut senders.shell, message).await;
            }
            Command::Restart(reply) => {
                self.set_status(KernelStatus::Restarting);
                self.stop_process().await;
                let result = self.start_process();
                if let Err(problem) = &result {
                    self.set_status(KernelStatus::Dead);
                    self.emit(KernelEvent::Problem(problem.clone()));
                }
                let _ = reply.send(result);
            }
            Command::Shutdown => unreachable!("handled by run"),
        }
    }

    async fn send_execute(&mut self, id: String, code: String) {
        let request =
            ExecuteRequest { code, silent: false, store_history: true, user_expressions: None, allow_stdin: true, stop_on_error: true };
        let mut message: JupyterMessage = request.into();
        message.header.msg_id = id.clone();
        message.header.username = "notolibra".into();
        let sent = match self.process.as_mut().and_then(|process| process.senders.as_mut()) {
            Some(senders) => send(&mut senders.shell, message).await,
            None => false,
        };
        if !sent {
            self.outstanding.retain(|other| *other != id);
            self.emit(KernelEvent::ExecuteReply { parent: id, status: "aborted".into(), execution_count: None });
        }
    }

    async fn message(&mut self, channel: Channel, message: JupyterMessage) {
        let parent = message.parent_header.as_ref().map(|header| header.msg_id.clone()).unwrap_or_default();
        let msg_type = message.header.msg_type.clone();
        let content = serde_json::to_value(&message.content).unwrap_or_default();
        match channel {
            Channel::IoPub => {
                let became_ready = self.process.as_mut().is_some_and(|process| {
                    let first = !process.ready;
                    process.ready = true;
                    process.next_nudge = None;
                    first
                });
                if became_ready {
                    for (id, code) in std::mem::take(&mut self.pending) {
                        self.send_execute(id, code).await;
                    }
                }
                if msg_type == "status" {
                    let status = messages::status(&content);
                    if status == Some(KernelStatus::Idle) && self.outstanding.contains(&parent) {
                        match self.held_replies.remove(&parent) {
                            Some(reply) => {
                                self.outstanding.retain(|id| *id != parent);
                                self.emit(reply);
                            }
                            None => {
                                self.idle_seen.insert(parent.clone());
                            }
                        }
                    }
                    match status {
                        // The `kernel_info` nudges make the kernel busy
                        // while it's still starting: it's Starting until
                        // its first idle.
                        Some(KernelStatus::Busy) if self.status == Some(KernelStatus::Starting) => {}
                        Some(status) => self.set_status(status),
                        None => {}
                    }
                    return;
                }
            }
            Channel::Shell => {
                if msg_type == "execute_reply" {
                    let Some(reply) = messages::events(&msg_type, &content, &parent).pop() else { return };
                    if self.idle_seen.remove(&parent) || !self.outstanding.contains(&parent) {
                        self.outstanding.retain(|id| *id != parent);
                        self.emit(reply);
                    } else {
                        self.held_replies.insert(parent, reply);
                    }
                    return;
                }
            }
            Channel::Stdin => {
                if msg_type == "input_request"
                    && let Some(process) = self.process.as_mut()
                {
                    process.input_request = Some(message.clone());
                }
            }
            Channel::Control => return,
        }
        if matches!(msg_type.as_str(), "comm_open" | "comm_msg" | "comm_close") {
            let buffers: Vec<Vec<u8>> = message.buffers.iter().map(|b| b.to_vec()).collect();
            if let Some(event) = messages::comm(&msg_type, &content, &parent, buffers) {
                self.emit(event);
            }
            return;
        }
        for event in messages::events(&msg_type, &content, &parent) {
            self.emit(event);
        }
    }

    async fn connected(&mut self, result: Connected) {
        let Some(process) = self.process.as_mut() else { return };
        process.connecting = None;
        match result {
            Ok((mut senders, tasks)) => {
                send(&mut senders.shell, KernelInfoRequest {}.into()).await;
                process.senders = Some(senders);
                process.tasks.extend(tasks);
                process.next_nudge = Some(Instant::now() + NUDGE_INTERVAL);
            }
            Err(problem) => {
                // A kernel that dies while starting usually breaks the
                // connection first; its exit and output say more.
                if let Some(child) = process.child.as_mut()
                    && let Ok(status) = tokio::time::timeout(Duration::from_secs(1), child.wait()).await
                {
                    self.exited(status).await;
                    return;
                }
                self.set_status(KernelStatus::Dead);
                self.emit(KernelEvent::Problem(problem));
                self.stop_process().await;
            }
        }
    }

    /// The process exited on its own (crashed, or failed to start).
    async fn exited(&mut self, status: std::io::Result<ExitStatus>) {
        let Some(process) = self.process.as_mut() else { return };
        process.child = None;
        // Its last output may still be in the pipes.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let tail: Vec<String> = process.output_tail.lock().unwrap().iter().cloned().collect();
        let problem = exit_problem(&self.launch.spec, status.ok(), &tail);
        // Why first, then the requests it took with it.
        self.set_status(KernelStatus::Dead);
        self.emit(KernelEvent::Problem(problem));
        self.stop_process().await;
    }

    /// Starts the process, writing its connection file; its sockets
    /// connect in the background.
    fn start_process(&mut self) -> Result<(), String> {
        self.generation += 1;
        let spec = &self.launch.spec;

        // Ports are held until the kernel is spawned so nothing else takes them.
        let listeners: Vec<TcpListener> = (0..5)
            .map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
            .collect::<Result<_, _>>()
            .map_err(|error| format!("Couldn't reserve ports for the kernel: {error}"))?;
        let ports: Vec<u16> = listeners.iter().map(|listener| listener.local_addr().map(|addr| addr.port()).unwrap_or(0)).collect();
        let info = ConnectionInfo {
            ip: Ipv4Addr::LOCALHOST.to_string(),
            transport: Transport::TCP,
            shell_port: ports[0],
            iopub_port: ports[1],
            stdin_port: ports[2],
            control_port: ports[3],
            hb_port: ports[4],
            key: uuid::Uuid::new_v4().simple().to_string(),
            signature_scheme: "hmac-sha256".into(),
            kernel_name: Some(spec.name.clone()),
        };
        let connection_file = write_connection_file(&info)?;

        let argv = command_line(spec, &connection_file, self.launch.path_env.as_deref());
        let mut command = tokio::process::Command::new(&argv[0]);
        command
            .args(&argv[1..])
            .current_dir(&self.launch.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Its own process group, so interrupts and the final kill reach
            // whatever the kernel itself started.
            .process_group(0)
            .kill_on_drop(true)
            .env("JPY_PARENT_PID", std::process::id().to_string());
        if let Some(path) = &self.launch.path_env {
            command.env("PATH", path);
        }
        command.envs(&spec.env);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                let _ = std::fs::remove_file(&connection_file);
                return Err(format!("Couldn't start the kernel “{}” ({}): {error}", spec.display_name, argv[0]));
            }
        };
        drop(listeners);
        let pid = child.id().unwrap_or(0);
        self.launch.pid.store(pid, Ordering::SeqCst);

        let output_tail = Arc::new(Mutex::new(VecDeque::new()));
        let mut tasks = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            tasks.push(tokio::spawn(keep_tail(stdout, output_tail.clone())));
        }
        if let Some(stderr) = child.stderr.take() {
            tasks.push(tokio::spawn(keep_tail(stderr, output_tail.clone())));
        }
        let connecting = tokio::spawn(connect(info, self.generation, self.incoming_tx.clone()));

        self.process = Some(Process {
            child: Some(child),
            pid,
            connection_file,
            output_tail,
            connecting: Some(connecting),
            senders: None,
            tasks,
            ready: false,
            next_nudge: None,
            input_request: None,
        });
        self.status = None;
        self.set_status(KernelStatus::Starting);
        Ok(())
    }

    /// Shuts the process down (a `shutdown_request`, then a kill after
    /// [`SHUTDOWN_GRACE`]), kills anything left in its process group,
    /// removes its connection file, and aborts every request it had.
    async fn stop_process(&mut self) {
        if let Some(mut process) = self.process.take() {
            if let Some(connecting) = process.connecting.take() {
                connecting.abort();
            }
            if let Some(mut child) = process.child.take() {
                if let Some(senders) = process.senders.as_mut() {
                    send(&mut senders.control, ShutdownRequest { restart: false }.into()).await;
                }
                if tokio::time::timeout(SHUTDOWN_GRACE, child.wait()).await.is_err() {
                    kill_group(process.pid, libc::SIGKILL);
                    let _ = child.kill().await;
                }
            }
            // Children the kernel started (and left behind) die with it.
            kill_group(process.pid, libc::SIGKILL);
            for task in process.tasks {
                task.abort();
            }
            let _ = std::fs::remove_file(&process.connection_file);
        }
        self.launch.pid.store(0, Ordering::SeqCst);
        // Messages still queued from this process are ignored.
        self.generation += 1;
        self.pending.clear();
        self.idle_seen.clear();
        for id in std::mem::take(&mut self.outstanding) {
            let reply = self.held_replies.remove(&id).unwrap_or(KernelEvent::ExecuteReply {
                parent: id,
                status: "aborted".into(),
                execution_count: None,
            });
            self.emit(reply);
        }
        self.held_replies.clear();
    }
}

async fn wait_child(child: Option<&mut tokio::process::Child>) -> std::io::Result<ExitStatus> {
    match child {
        Some(child) => child.wait().await,
        None => std::future::pending().await,
    }
}

async fn wait_connected(connecting: Option<&mut JoinHandle<Connected>>) -> Connected {
    match connecting {
        Some(handle) => handle.await.unwrap_or_else(|error| Err(format!("The kernel's connection failed: {error}"))),
        None => std::future::pending().await,
    }
}

async fn wait_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Sends a message, giving up after a couple of seconds (a dead kernel
/// mustn't hang the thread). Whether it was sent.
async fn send(connection: &mut Connection<zeromq::DealerSendHalf>, message: JupyterMessage) -> bool {
    match tokio::time::timeout(Duration::from_secs(2), connection.send(message)).await {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            log::warn!("kernel: send failed: {error}");
            false
        }
        Err(_) => {
            log::warn!("kernel: send timed out");
            false
        }
    }
}

/// Connects the four sockets (retrying until the kernel has bound them, up
/// to [`CONNECT_TIMEOUT`]) and starts a reader for each.
async fn connect(info: ConnectionInfo, generation: u64, incoming: UnboundedSender<Incoming>) -> Connected {
    let session_id = uuid::Uuid::new_v4().to_string();
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    // The shell and stdin sockets share an identity so the kernel can route
    // `input_request`s to us.
    let identity = jupyter_zmq_client::peer_identity_for_session(&session_id).map_err(|error| error.to_string())?;
    let iopub = retry(deadline, || jupyter_zmq_client::create_client_iopub_connection(&info, "", &session_id)).await?;
    let shell =
        retry(deadline, || jupyter_zmq_client::create_client_shell_connection_with_identity(&info, &session_id, identity.clone())).await?;
    let stdin =
        retry(deadline, || jupyter_zmq_client::create_client_stdin_connection_with_identity(&info, &session_id, identity.clone())).await?;
    let control = retry(deadline, || jupyter_zmq_client::create_client_control_connection(&info, &session_id)).await?;
    let (shell, shell_rx) = shell.split();
    let (stdin, stdin_rx) = stdin.split();
    let (control, control_rx) = control.split();
    let tasks = vec![
        spawn_reader(iopub, Channel::IoPub, generation, incoming.clone()),
        spawn_reader(shell_rx, Channel::Shell, generation, incoming.clone()),
        spawn_reader(stdin_rx, Channel::Stdin, generation, incoming.clone()),
        spawn_reader(control_rx, Channel::Control, generation, incoming),
    ];
    Ok((Senders { shell, control, stdin }, tasks))
}

/// Connects a socket. zeromq only retries a refused connection itself; a
/// kernel that's still starting (more so on a busy machine) can also reset
/// one mid-handshake, which is worth another try too. A kernel that died is
/// noticed by the process watcher, which stops this.
async fn retry<T, F: std::future::Future<Output = jupyter_zmq_client::Result<T>>>(
    deadline: Instant,
    mut connect: impl FnMut() -> F,
) -> Result<T, String> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, connect()).await {
            Ok(Ok(connection)) => return Ok(connection),
            Ok(Err(error)) if Instant::now() < deadline => {
                log::debug!("kernel: connecting failed, retrying: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok(Err(error)) => return Err(format!("Couldn't connect to the kernel: {error}")),
            Err(_) => return Err(format!("The kernel didn't start within {} seconds.", CONNECT_TIMEOUT.as_secs())),
        }
    }
}

fn spawn_reader<S: zeromq::SocketRecv + Send + 'static>(
    mut connection: Connection<S>,
    channel: Channel,
    generation: u64,
    incoming: UnboundedSender<Incoming>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut errors = 0;
        loop {
            match connection.read().await {
                Ok(message) => {
                    errors = 0;
                    if incoming.send((generation, channel, message)).is_err() {
                        return;
                    }
                }
                // A message that doesn't parse is skipped; a socket that
                // keeps failing is given up on.
                Err(error) => {
                    errors += 1;
                    log::debug!("kernel: {channel:?} read failed: {error}");
                    if errors > 20 {
                        return;
                    }
                }
            }
        }
    })
}

async fn keep_tail(pipe: impl AsyncRead + Unpin, tail: Arc<Mutex<VecDeque<String>>>) {
    let mut lines = BufReader::new(pipe).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut tail = tail.lock().unwrap();
        if tail.len() == OUTPUT_TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(line);
    }
}

/// Writes the connection file (it holds the HMAC key: readable only by
/// the user) in a folder of the temp dir.
fn write_connection_file(info: &ConnectionInfo) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("notolibra-kernels");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|error| format!("Couldn't create {}: {error}", dir.display()))?;
    let path = dir.join(format!("kernel-{}.json", uuid::Uuid::new_v4()));
    let json = serde_json::to_vec_pretty(info).map_err(|error| error.to_string())?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut file| file.write_all(&json))
        .map_err(|error| format!("Couldn't write {}: {error}", path.display()))?;
    Ok(path)
}

/// The spec's argv with `{connection_file}` and `{resource_dir}` filled
/// in, and a bare program name resolved against `path_env` (the app's own
/// `PATH` is a GUI app's minimal one).
pub(crate) fn command_line(spec: &KernelSpec, connection_file: &Path, path_env: Option<&str>) -> Vec<String> {
    let connection_file = connection_file.to_string_lossy();
    let resource_dir = spec.source.to_string_lossy();
    let mut argv: Vec<String> =
        spec.argv.iter().map(|arg| arg.replace("{connection_file}", &connection_file).replace("{resource_dir}", &resource_dir)).collect();
    if let (Some(argv0), Some(path)) = (argv.first_mut(), path_env)
        && !argv0.contains('/')
        && let Some(found) = crate::discover::find_on_path(argv0, path)
    {
        *argv0 = found.to_string_lossy().into_owned();
    }
    argv
}

/// A readable message for a kernel that exited on its own, with the last
/// lines it printed.
fn exit_problem(spec: &KernelSpec, status: Option<ExitStatus>, tail: &[String]) -> String {
    let how = match status {
        Some(status) if status.code().is_some() => format!("exited with code {}", status.code().unwrap()),
        Some(status) if status.signal().is_some() => format!("was killed by signal {}", status.signal().unwrap()),
        _ => "stopped".into(),
    };
    let mut message = format!("The kernel “{}” {how}.", spec.display_name);
    if tail.iter().any(|line| line.contains("No module named ipykernel")) {
        let python = spec.argv.first().map(String::as_str).unwrap_or("python");
        message.push_str(&format!(" Its Python ({python}) doesn't have ipykernel; install it with `{python} -m pip install ipykernel`."));
    }
    let last: Vec<&str> = tail.iter().rev().take(12).rev().map(String::as_str).collect();
    if !last.is_empty() {
        message.push_str("\n\n");
        message.push_str(&last.join("\n"));
    }
    message
}

/// Signals a process group (the kernel is its leader), or just the process
/// if it has none.
pub(crate) fn kill_group(pid: u32, signal: i32) {
    if pid == 0 {
        return;
    }
    // SAFETY: plain syscalls on a pid we started; failures (ESRCH) are fine.
    unsafe {
        if libc::killpg(pid as libc::pid_t, signal) != 0 {
            libc::kill(pid as libc::pid_t, signal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InterruptMode;
    use std::collections::HashMap;

    fn spec(argv: &[&str]) -> KernelSpec {
        KernelSpec {
            name: "k".into(),
            display_name: "K".into(),
            language: "python".into(),
            argv: argv.iter().map(|arg| arg.to_string()).collect(),
            env: HashMap::new(),
            interrupt_mode: InterruptMode::Signal,
            source: PathBuf::from("/specs/k"),
        }
    }

    #[test]
    fn substitutes_argv() {
        let argv = command_line(
            &spec(&["sh", "-f", "{connection_file}", "--res={resource_dir}"]),
            Path::new("/tmp/c.json"),
            Some("/nowhere:/bin"),
        );
        assert_eq!(argv, ["/bin/sh", "-f", "/tmp/c.json", "--res=/specs/k"]);
        // Absolute programs and unknown ones are left alone.
        assert_eq!(command_line(&spec(&["/x/python", "{connection_file}"]), Path::new("/c"), Some("/bin"))[0], "/x/python");
        assert_eq!(command_line(&spec(&["no-such-program"]), Path::new("/c"), Some("/bin"))[0], "no-such-program");
        assert_eq!(command_line(&spec(&["sh"]), Path::new("/c"), None)[0], "sh");
    }

    #[test]
    fn exit_problem_names_missing_ipykernel() {
        let tail = vec!["Traceback…".to_string(), "/x/python: No module named ipykernel_launcher".to_string()];
        let message = exit_problem(&spec(&["/x/python"]), Some(ExitStatus::from_raw(1 << 8)), &tail);
        assert!(message.starts_with("The kernel “K” exited with code 1. Its Python (/x/python) doesn't have ipykernel"), "{message}");
        assert!(message.ends_with("No module named ipykernel_launcher"));
    }
}
