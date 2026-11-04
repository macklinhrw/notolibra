// Modified by Longbridge for gpui-fast.
//! `LayoutStats`: counters and timings describing the work a frame did, for benchmarks and profiling.

use crate::{TaffyLayoutEngine, Window};
use scheduler::Instant;
use std::time::Duration;

/// Counters describing the work the layout engine performed, for benchmarking
/// and profiling.
///
/// Counts accumulate across frames until [`TaffyLayoutEngine::reset_stats`] is
/// called; clearing the tree between frames does not reset them. Counting is
/// cheap enough to leave enabled in release builds: a few integer increments per
/// node. The times that would take a clock read per measurement or per shaped
/// line are kept only once [`TaffyLayoutEngine::reset_stats`] has been called,
/// which is how a benchmark asks for them, and are zero until then.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutStats {
    /// Frames laid out, counted once per `Window::draw`.
    pub frames: u64,
    /// Taffy nodes allocated.
    pub nodes_created: u64,
    /// Taffy nodes carried over from an earlier frame rather than allocated.
    pub nodes_reused: u64,
    /// Taffy nodes released back to the tree.
    pub nodes_freed: u64,
    /// Styles compared against the style a reused node already had.
    pub style_compares: u64,
    /// Styles written to a node. Each write dirties the node and its ancestors.
    pub style_writes: u64,
    /// Child lists written to a node. Each write dirties the node and its ancestors.
    pub children_writes: u64,
    /// Measure closures bound onto a node in a way that dirties it.
    pub measure_rebinds: u64,
    /// Measured nodes whose element took over last frame's measurement, and
    /// were left clean rather than measured again.
    pub measurements_kept: u64,
    /// Measured nodes whose element measured something else than last
    /// frame's — other text — to the same sizes, and were left clean rather
    /// than measured again by Taffy.
    pub measurements_replayed: u64,
    /// Times Taffy actually invoked a measurement. A node can be measured more
    /// than once in a layout — for its intrinsic size and then for its final
    /// one — so this runs ahead of the number of measured nodes.
    pub measure_calls: u64,
    /// Time spent inside those measurements, which is time `compute_layout_time`
    /// also counts. The difference between the two is Taffy's own solving.
    /// Kept only once the stats have been reset.
    pub measure_time: Duration,
    /// Calls to [`TaffyLayoutEngine::compute_layout`].
    pub compute_layout_calls: u64,
    /// Time spent building the element tree: rendering every view and
    /// registering the nodes their elements ask for.
    pub build_time: Duration,
    /// Time spent in the prepaint walk, which is where layout is computed and
    /// where elements decide their bounds, hitboxes and dispatch nodes.
    /// `compute_layout_time` is part of this.
    pub prepaint_time: Duration,
    /// Time spent in the paint walk, turning laid-out elements into the scene.
    pub paint_time: Duration,
    /// Time spent inside Taffy's own layout computation. Kept only once the
    /// stats have been reset.
    pub compute_layout_time: Duration,
    /// Lines of text handed to the platform to be shaped. A line the text
    /// cache still held from this frame or the last one is not counted, so this
    /// is the shaping the cache did not save.
    pub lines_shaped: u64,
    /// Time spent shaping those lines. Shaping done while measuring is also
    /// part of `measure_time`; shaping done while painting is part of
    /// `paint_time`. Kept only once the stats have been reset.
    pub shape_time: Duration,
    /// Views and cached views built, whether rendered, or laid out again
    /// where they moved to.
    pub views_built: u64,
    /// Views and cached views drawn again from what they drew on the last
    /// frame, without being built.
    pub views_reused: u64,
    /// Scroll container frames drawn by compositing a scroll layer's cached
    /// tiles at the new offset, without prepainting or painting its content.
    pub layer_frames_composited: u64,
    /// Scroll container frames whose content was painted into its scroll
    /// layer again, because it changed or scrolled past the painted region.
    pub layer_frames_repainted: u64,
    /// Scroll layer tiles those repaints changed, which the renderer
    /// rasterizes again.
    pub tiles_dirtied: u64,
    /// Scroll layers painted again before an input event, so its listeners
    /// see current positions.
    pub layer_rebuilds_for_input: u64,
    /// Scroll layers dropped because their content kept changing or their
    /// tiles did not fit the budget.
    pub layers_demoted: u64,
}

/// How long each phase of the frame took, waiting to be folded into the
/// layout engine's statistics. Kept on the window because the phases are
/// driven from the window, not from the engine.
#[derive(Default)]
pub(crate) struct FramePhaseTimes {
    build: Duration,
    prepaint: Duration,
    paint: Duration,
    /// When the phase being timed began.
    phase_started_at: Option<scheduler::Instant>,
}

impl FramePhaseTimes {
    /// Starts timing the first phase of a frame.
    pub(crate) fn begin(&mut self) {
        self.phase_started_at = Some(scheduler::Instant::now());
    }

    /// Ends the build phase, which [`LayoutStats::build_time`] reports, and
    /// starts timing the prepaint phase.
    pub(crate) fn end_build(&mut self) {
        let lap = self.lap();
        self.build += lap;
    }

    /// Ends the prepaint phase, which [`LayoutStats::prepaint_time`]
    /// reports, and starts timing the paint phase.
    pub(crate) fn end_prepaint(&mut self) {
        let lap = self.lap();
        self.prepaint += lap;
    }

    /// Ends the paint phase, which [`LayoutStats::paint_time`] reports.
    pub(crate) fn end_paint(&mut self) {
        let lap = self.lap();
        self.paint += lap;
    }

    /// The time since the phase being timed began, starting the next one.
    fn lap(&mut self) -> Duration {
        let now = scheduler::Instant::now();
        let started_at = self.phase_started_at.replace(now).unwrap_or(now);
        now - started_at
    }

    /// Zeroes the times, leaving a phase being timed to go on being timed.
    #[cfg(any(test, feature = "test-support"))]
    fn reset(&mut self) {
        self.build = Duration::ZERO;
        self.prepaint = Duration::ZERO;
        self.paint = Duration::ZERO;
    }
}

/// Counts and times the measurements Taffy makes during one call to
/// [`TaffyLayoutEngine::compute_layout`]. Accumulated outside the engine,
/// because the measurement closure borrows the tree.
pub(crate) struct MeasureTally {
    timed: bool,
    calls: u64,
    time: Duration,
    compute_started_at: Option<Instant>,
    /// The leaves measured, and the width each was last measured at. See
    /// [`crate::fast::layout::MeasuredLeaves`].
    pub(crate) leaves: crate::fast::layout::MeasuredLeaves,
}

impl MeasureTally {
    /// Starts timing one measurement, if measurements are timed.
    pub(crate) fn start(&self) -> Option<Instant> {
        self.timed.then(Instant::now)
    }

    /// Counts a measurement started by [`Self::start`].
    pub(crate) fn finish(&mut self, started_at: Option<Instant>) {
        self.calls += 1;
        if let Some(started_at) = started_at {
            self.time += started_at.elapsed();
        }
    }
}

impl TaffyLayoutEngine {
    /// Counters for the work performed since the last call to [`Self::reset_stats`].
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn stats(&self) -> LayoutStats {
        self.retention.stats
    }

    /// Zeroes the counters returned by [`Self::stats`].
    /// From then on the times are kept too.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reset_stats(&mut self) {
        self.retention.stats = LayoutStats::default();
        self.retention.timed = true;
    }
}

/// Starts counting the measurements of a layout computation.
#[inline(always)]
pub(crate) fn begin_measure_tally(engine: &mut TaffyLayoutEngine) -> MeasureTally {
    let timed = engine.retention.timed;
    MeasureTally {
        timed,
        calls: 0,
        time: Duration::ZERO,
        compute_started_at: timed.then(Instant::now),
        leaves: std::mem::take(&mut engine.retention.measured_leaves),
    }
}

/// Folds what a layout computation measured into [`TaffyLayoutEngine::stats`].
#[inline(always)]
pub(crate) fn finish_measure_tally(engine: &mut TaffyLayoutEngine, tally: MeasureTally) {
    let stats = &mut engine.retention.stats;
    stats.compute_layout_calls += 1;
    if let Some(started_at) = tally.compute_started_at {
        stats.compute_layout_time += started_at.elapsed();
    }
    stats.measure_calls += tally.calls;
    stats.measure_time += tally.time;
    engine.retention.measured_leaves = tally.leaves;
}

impl Window {
    /// Counters describing the work the layout engine has performed since the
    /// last call to [`Window::reset_layout_stats`].
    ///
    /// Useful for confirming that a change actually reduced layout work rather
    /// than only moving it around: `nodes_reused` against `nodes_created` shows
    /// how much of the tree survived the frame, and `style_writes` shows how
    /// much of it was dirtied again anyway.
    /// Notolibra patch (diagnostics): the time spent building, prepainting
    /// and painting frames so far, for a verification run to difference
    /// around one frame.
    pub fn frame_phase_totals(&self) -> (Duration, Duration, Duration) {
        let phases = &self.fast_layout.phase_times;
        (phases.build, phases.prepaint, phases.paint)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn layout_stats(&self) -> LayoutStats {
        let phases = &self.fast_layout.phase_times;
        let (lines_shaped, shape_time) = self.text_system().shaping_stats();
        LayoutStats {
            build_time: phases.build,
            prepaint_time: phases.prepaint,
            paint_time: phases.paint,
            lines_shaped,
            shape_time,
            ..self.layout_engine.as_ref().unwrap().stats()
        }
    }

    /// Zeroes the counters reported by [`Window::layout_stats`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_layout_stats(&mut self) {
        self.fast_layout.phase_times.reset();
        self.layout_engine.as_mut().unwrap().reset_stats();
        self.text_system().reset_shaping_stats();
    }

    /// How many layout nodes this window is currently holding on to.
    #[cfg(any(test, feature = "test-support"))]
    pub fn layout_node_count(&self) -> usize {
        self.layout_engine.as_ref().unwrap().node_count()
    }

    /// The glyphs, icons, images and underlines of the most recently rendered
    /// frame, one line each, with their bounds, clip and colour but not their
    /// draw order or atlas tile, which two windows painting the same thing
    /// may number differently. With [`Window::painted_quads`], for comparing
    /// what two windows painted, text included.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_sprites(&self) -> Vec<String> {
        let scene = &self.rendered_frame.scene;
        let mut lines = Vec::new();
        lines.extend(scene.underlines.iter().map(|underline| {
            format!(
                "underline {:?} {:?} {:?} {:?} {:?}",
                underline.bounds,
                underline.content_mask,
                underline.color,
                underline.thickness,
                underline.wavy
            )
        }));
        lines.extend(scene.monochrome_sprites.iter().map(|sprite| {
            format!(
                "monochrome {:?} {:?} {:?}",
                sprite.bounds, sprite.content_mask, sprite.color
            )
        }));
        lines.extend(scene.subpixel_sprites.iter().map(|sprite| {
            format!(
                "subpixel {:?} {:?} {:?}",
                sprite.bounds, sprite.content_mask, sprite.color
            )
        }));
        lines.extend(scene.polychrome_sprites.iter().map(|sprite| {
            format!(
                "polychrome {:?} {:?} {:?}",
                sprite.bounds, sprite.content_mask, sprite.grayscale
            )
        }));
        lines
    }
}

/// Notolibra patch: which views each frame renders, and for how long (their
/// `render` alone; a child view renders separately). Off unless a
/// verification run turns it on ([`set_render_log`]).
pub(crate) static RENDER_LOG_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RENDER_LOG: std::sync::Mutex<Vec<(&'static str, crate::EntityId, Duration)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn log_render(view: &'static str, entity: crate::EntityId, took: Duration) {
    RENDER_LOG.lock().unwrap_or_else(|e| e.into_inner()).push((view, entity, took));
}

/// Notolibra patch: hover changes and the view each one notified, with the
/// hovered element's bounds (verification runs; [`set_hover_log`]).
pub(crate) static HOVER_LOG_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HOVER_LOG: std::sync::Mutex<Vec<(crate::EntityId, crate::Bounds<crate::Pixels>, bool)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn log_hover(view: crate::EntityId, bounds: crate::Bounds<crate::Pixels>, hovered: bool) {
    if HOVER_LOG_ON.load(std::sync::atomic::Ordering::Relaxed) {
        HOVER_LOG.lock().unwrap_or_else(|e| e.into_inner()).push((view, bounds, hovered));
    }
}

/// Turns the hover log on or off, clearing it.
pub fn set_hover_log(on: bool) {
    HOVER_LOG.lock().unwrap_or_else(|e| e.into_inner()).clear();
    HOVER_LOG_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The hover changes since the last call: the view notified, the hovered
/// element's bounds, and whether it became hovered.
pub fn take_hover_log() -> Vec<(crate::EntityId, crate::Bounds<crate::Pixels>, bool)> {
    std::mem::take(&mut *HOVER_LOG.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Turns the render log on or off, clearing it.
pub fn set_render_log(on: bool) {
    RENDER_LOG.lock().unwrap_or_else(|e| e.into_inner()).clear();
    RENDER_LOG_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The views rendered since the last call, with each render's time.
pub fn take_render_log() -> Vec<(&'static str, crate::EntityId, Duration)> {
    std::mem::take(&mut *RENDER_LOG.lock().unwrap_or_else(|e| e.into_inner()))
}

static REBUILD_REASONS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn log_rebuild_reason(why: String) {
    REBUILD_REASONS.lock().unwrap_or_else(|e| e.into_inner()).push(why);
}

/// Why views were built again since the last call (with the render log on).
pub fn take_rebuild_reasons() -> Vec<String> {
    std::mem::take(&mut *REBUILD_REASONS.lock().unwrap_or_else(|e| e.into_inner()))
}

static NOTIFY_LOG: std::sync::Mutex<Vec<(crate::EntityId, &'static std::panic::Location<'static>)>> = std::sync::Mutex::new(Vec::new());

/// Notolibra patch: notifications while the hover log is on, with where
/// they were sent from.
pub(crate) fn log_notify(entity: crate::EntityId, at: &'static std::panic::Location<'static>) {
    if HOVER_LOG_ON.load(std::sync::atomic::Ordering::Relaxed) {
        NOTIFY_LOG.lock().unwrap_or_else(|e| e.into_inner()).push((entity, at));
    }
}

/// The notifications sent since the last call while the hover log was on.
pub fn take_notify_log() -> Vec<(crate::EntityId, &'static std::panic::Location<'static>)> {
    std::mem::take(&mut *NOTIFY_LOG.lock().unwrap_or_else(|e| e.into_inner()))
}

static GLOBAL_NAMES: std::sync::Mutex<Vec<(std::any::TypeId, &'static str)>> = std::sync::Mutex::new(Vec::new());

/// Notolibra patch (diagnostics): remembers a global's type name.
pub(crate) fn note_global_name(id: std::any::TypeId, name: &'static str) {
    let mut names = GLOBAL_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if !names.iter().any(|(known, _)| *known == id) {
        names.push((id, name));
    }
}

pub(crate) fn global_name(id: std::any::TypeId) -> String {
    GLOBAL_NAMES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(known, _)| *known == id).map(|(_, n)| (*n).to_owned()).unwrap_or_else(|| format!("{id:?}"))
}

static GLOBAL_LOG: std::sync::Mutex<Vec<(&'static str, &'static std::panic::Location<'static>)>> = std::sync::Mutex::new(Vec::new());

/// Notolibra patch: a global changed (named for diagnostics), and, while the
/// hover log is on, where from.
pub(crate) fn log_global(id: std::any::TypeId, name: &'static str, at: &'static std::panic::Location<'static>) {
    if HOVER_LOG_ON.load(std::sync::atomic::Ordering::Relaxed) {
        note_global_name(id, name);
        GLOBAL_LOG.lock().unwrap_or_else(|e| e.into_inner()).push((name, at));
    }
}

/// The global changes since the last call while the hover log was on.
pub fn take_global_log() -> Vec<(&'static str, &'static std::panic::Location<'static>)> {
    std::mem::take(&mut *GLOBAL_LOG.lock().unwrap_or_else(|e| e.into_inner()))
}

static AMBIENT_TRACES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Notolibra patch (diagnostics): the first few stacks reading ambient
/// state (the pointer) while a view is recorded.
pub(crate) fn log_ambient_read(what: &'static str) {
    let mut traces = AMBIENT_TRACES.lock().unwrap_or_else(|e| e.into_inner());
    if traces.len() < 4 {
        traces.push(format!("{what}\n{}", std::backtrace::Backtrace::force_capture()));
    }
}

pub fn take_ambient_traces() -> Vec<String> {
    std::mem::take(&mut *AMBIENT_TRACES.lock().unwrap_or_else(|e| e.into_inner()))
}

thread_local! {
    static SPLICE_FAIL: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

/// Notolibra patch (diagnostics): where the last splice attempt gave up.
pub(crate) fn note_splice_fail(at: &'static str) {
    SPLICE_FAIL.with(|cell| cell.set(at));
}

pub(crate) fn take_splice_fail() -> &'static str {
    SPLICE_FAIL.with(|cell| cell.replace(""))
}
