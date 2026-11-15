//! The vault graph's layout thread (`graph.worker.ts`'s role): it runs
//! `note_model::graph_layout::Simulation` off the main thread and publishes
//! positions for the stage to draw.
//!
//! - **Pacing:** one tick per 8.33 ms (a 120 Hz display's frame) while the
//!   layout is warm; a new graph first runs warm-up ticks for up to 30 ms
//!   (the worker's `tick(40)`), so its first frame isn't the starting spiral.
//! - **Publishing:** each tick swaps in a new `Arc` of positions; the stage
//!   takes the latest when it paints, so neither side waits for the other.
//!   The main thread is woken (`wake`) only when the layout starts moving;
//!   while it moves, the stage asks for frames itself.
//! - **Pausing:** the stage stamps `seen` each time it paints. When no paint
//!   has come for 300 ms (the pane is hidden, the window covered), the
//!   thread parks until the stage paints again and sends `Resume`. A cooled
//!   layout parks too, until a drag or a new graph warms it.
//! - Versions: a published frame carries the version of the graph it was
//!   built for; the stage ignores frames of other versions.

use note_model::graph_layout::Simulation;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_micros(8333);
const WARM_UP: Duration = Duration::from_millis(30);
const WARM_UP_TICKS: usize = 40;
/// How long without a paint counts as hidden.
const UNSEEN: Duration = Duration::from_millis(300);

/// What the stage reads.
#[derive(Clone, Default)]
pub struct Frame {
    pub version: u64,
    /// x, y pairs, one per node of that version's graph.
    pub positions: Arc<Vec<f32>>,
    /// The layout is moving (warm and not paused).
    pub running: bool,
    /// Parked because no paint came: the stage sends `Resume` when it paints.
    pub paused: bool,
    /// Ticks since this version began.
    pub ticks: u64,
    /// When this version's layout cooled, measured from its start.
    pub settled_after: Option<Duration>,
    /// The last tick's work.
    pub tick_ms: f32,
}

enum Command {
    /// A new graph: node ids (positions carry over by id), degrees, links.
    Set {
        version: u64,
        ids: Arc<Vec<String>>,
        degrees: Vec<u32>,
        links: Vec<(u32, u32)>,
    },
    /// Pins a node (`fx`, `fy`) or lets it go.
    Drag {
        version: u64,
        node: usize,
        at: Option<(f32, f32)>,
    },
    Resume,
    Stop,
}

struct Shared {
    frame: Mutex<Frame>,
    /// Milliseconds since `epoch` when the stage last painted.
    seen: AtomicU64,
    epoch: Instant,
    /// A wake is on its way to the main thread.
    waking: AtomicBool,
}

/// The handle the pane holds; dropping it ends the thread.
pub struct Layout {
    commands: Sender<Command>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Layout {
    /// Starts the thread; `wake` runs (on that thread) when the stage
    /// should start drawing frames.
    pub fn start(wake: impl Fn() + Send + 'static) -> Layout {
        let (commands, receiver) = channel();
        let shared = Arc::new(Shared {
            frame: Mutex::new(Frame::default()),
            seen: AtomicU64::new(0),
            epoch: Instant::now(),
            waking: AtomicBool::new(false),
        });
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new().name("vault-graph-layout".into()).spawn(move || run(receiver, shared, wake)).ok()
        };
        Layout { commands, shared, thread }
    }

    pub fn set(&self, version: u64, ids: Arc<Vec<String>>, degrees: Vec<u32>, links: Vec<(u32, u32)>) {
        let _ = self.commands.send(Command::Set { version, ids, degrees, links });
    }

    pub fn drag(&self, version: u64, node: usize, at: Option<(f32, f32)>) {
        let _ = self.commands.send(Command::Drag { version, node, at });
    }

    /// The latest frame.
    pub fn frame(&self) -> Frame {
        self.shared.frame.lock().map(|f| f.clone()).unwrap_or_default()
    }

    /// Called as the stage paints: marks the graph seen, wakes a paused
    /// layout, and allows the next wake.
    pub fn painted(&self) {
        self.shared.seen.store((self.shared.epoch.elapsed().as_millis() as u64).max(1), Ordering::Relaxed);
        self.shared.waking.store(false, Ordering::Relaxed);
        if self.shared.frame.lock().is_ok_and(|f| f.paused) {
            let _ = self.commands.send(Command::Resume);
        }
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct State {
    version: u64,
    ids: Arc<Vec<String>>,
    sim: Option<Simulation>,
    started: Instant,
    ticks: u64,
    settled_after: Option<Duration>,
    scratch: Vec<f32>,
}

fn run(receiver: Receiver<Command>, shared: Arc<Shared>, wake: impl Fn()) {
    let mut state = State {
        version: 0,
        ids: Arc::new(Vec::new()),
        sim: None,
        started: Instant::now(),
        ticks: 0,
        settled_after: None,
        scratch: Vec::new(),
    };
    let mut next = Instant::now();
    let unseen =
        |shared: &Shared| shared.epoch.elapsed().saturating_sub(Duration::from_millis(shared.seen.load(Ordering::Relaxed))) > UNSEEN;
    loop {
        let warm = state.sim.as_ref().is_some_and(|s| !s.settled());
        let hidden = warm && unseen(&shared);
        if hidden {
            publish(&shared, &state, false, true, 0.);
        }
        // Parked (cold or hidden): wait for a command. Warm: wait until the
        // next tick is due, still taking commands.
        let command = if !warm || hidden {
            match receiver.recv() {
                Ok(command) => Some(command),
                Err(_) => return,
            }
        } else {
            match receiver.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        if let Some(command) = command {
            match command {
                Command::Stop => return,
                Command::Resume => {
                    // The paint that sent this stamped `seen`.
                    next = Instant::now();
                }
                Command::Set { version, ids, degrees, links } => {
                    let previous: HashMap<&str, (f64, f64)> = match &state.sim {
                        Some(sim) => state
                            .ids
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| *i < sim.len())
                            .map(|(i, id)| (id.as_str(), (sim.x[i], sim.y[i])))
                            .collect(),
                        None => HashMap::new(),
                    };
                    let mut sim = Simulation::new(&degrees, links, |i| previous.get(ids[i].as_str()).copied());
                    // Warm-up off screen, bounded in time.
                    let began = Instant::now();
                    let mut ticks = 0;
                    while ticks < WARM_UP_TICKS && began.elapsed() < WARM_UP && !sim.settled() {
                        sim.tick();
                        ticks += 1;
                    }
                    state = State {
                        version,
                        ids,
                        sim: Some(sim),
                        started: began,
                        ticks: ticks as u64,
                        settled_after: None,
                        scratch: std::mem::take(&mut state.scratch),
                    };
                    let running = !state.sim.as_ref().is_some_and(Simulation::settled);
                    publish(&shared, &state, running, false, 0.);
                    wake_main(&shared, &wake);
                    next = Instant::now() + TICK;
                }
                Command::Drag { version, node, at } => {
                    if version == state.version
                        && let Some(sim) = &mut state.sim
                    {
                        let was_cold = sim.settled();
                        sim.pin(node, at.map(|(x, y)| (f64::from(x), f64::from(y))));
                        if was_cold {
                            state.settled_after = None;
                            next = Instant::now();
                            wake_main(&shared, &wake);
                        }
                    }
                }
            }
            continue;
        }
        // A tick is due.
        let Some(sim) = &mut state.sim else { continue };
        let began = Instant::now();
        sim.tick();
        state.ticks += 1;
        let tick_ms = began.elapsed().as_secs_f32() * 1000.;
        let settled = sim.settled();
        if settled && state.settled_after.is_none() {
            state.settled_after = Some(state.started.elapsed());
            log::info!(
                "graph layout: {} nodes settled after {} ticks, {:.0} ms",
                sim.len(),
                state.ticks,
                state.started.elapsed().as_secs_f64() * 1000.
            );
        }
        publish(&shared, &state, !settled, false, tick_ms);
        next += TICK;
        let now = Instant::now();
        if next < now {
            next = now;
        }
    }
}

fn publish(shared: &Shared, state: &State, running: bool, paused: bool, tick_ms: f32) {
    let mut positions = Vec::new();
    if let Some(sim) = &state.sim {
        sim.positions(&mut positions);
    }
    if let Ok(mut frame) = shared.frame.lock() {
        *frame = Frame {
            version: state.version,
            positions: Arc::new(positions),
            running,
            paused,
            ticks: state.ticks,
            settled_after: state.settled_after,
            tick_ms,
        };
    }
}

fn wake_main(shared: &Shared, wake: &impl Fn()) {
    if !shared.waking.swap(true, Ordering::Relaxed) {
        wake();
    }
}
