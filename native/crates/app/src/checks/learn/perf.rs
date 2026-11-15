//! Learn's responsiveness with one lesson open (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_LEARN_PERF=<lesson title> NOTOLIBRA_VAULT=<vault>`), in a hidden
//! window: opens Learn on that lesson's course page, then its map, and for each
//! measures what a learner would feel:
//! - idle: with nothing happening, how many frames gpui is asked for (a hidden
//!   window has no display link, so the run polls `needs_draw` every 8 ms and
//!   draws when asked, as the display would), their work, the views built and
//!   what notified, the scans, and the process's CPU;
//! - a pointer sweep over the page (each move dispatched, its frame drawn);
//! - wheel turns over the page;
//! - each course-page tab shown;
//! - the ribbon swept while Learn shows the lesson (the rest of the app).
//!
//! Every number is logged as `learn-perf:`; it ends with PASS or FAIL against
//! [`BUDGET`]s. Use a scratch copy of a vault: the run writes Learn's
//! last-lesson file into the support folder, nothing into the vault.

use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

fn cpu_time() -> Duration {
    // SAFETY: getrusage fills the struct it is given.
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        let t = |tv: libc::timeval| Duration::from_secs(tv.tv_sec as u64) + Duration::from_micros(tv.tv_usec as u64);
        t(usage.ru_utime) + t(usage.ru_stime)
    }
}

/// p50, p95 and max of `values`, logged under `name`.
fn stats(name: &str, values: &mut [f64]) -> (f64, f64, f64) {
    if values.is_empty() {
        log::info!("learn-perf: {name}: none");
        return (0., 0., 0.);
    }
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    log::info!("learn-perf: {name}: n {} p50 {:.2} p95 {:.2} max {:.2} ms", values.len(), at(0.5), at(0.95), at(1.));
    (at(0.5), at(0.95), at(1.))
}

#[derive(Default)]
struct Frames {
    /// Each drawn frame's wall time and its work (build + prepaint + paint).
    wall: Vec<f64>,
    work: Vec<f64>,
    renders: HashMap<&'static str, (usize, f64)>,
    reasons: BTreeMap<String, usize>,
    /// The views built, by entity, to name those in `reasons`.
    names: BTreeMap<String, &'static str>,
}

impl Frames {
    /// Draws one frame, timed, with the views it built logged.
    fn draw(&mut self, d: &Driver, cx: &mut AsyncApp) {
        gpui_kit::set_render_log(true);
        let before = d.with_window(cx, |window, _| window.frame_phase_totals()).unwrap_or_default();
        let t = Instant::now();
        d.draw();
        let wall = ms(t.elapsed());
        let after = d.with_window(cx, |window, _| window.frame_phase_totals()).unwrap_or_default();
        let rendered = gpui_kit::take_render_log();
        gpui_kit::set_render_log(false);
        self.wall.push(wall);
        self.work.push(ms(after.0 - before.0) + ms(after.1 - before.1) + ms(after.2 - before.2));
        for (view, entity, took) in rendered {
            self.names.insert(format!("{entity:?}"), view);
            let e = self.renders.entry(view).or_default();
            e.0 += 1;
            e.1 += ms(took);
        }
        for why in gpui_kit::take_rebuild_reasons() {
            *self.reasons.entry(why).or_default() += 1;
        }
    }

    fn report(&mut self, name: &str) -> (f64, f64, f64) {
        let mut by_time: Vec<_> = self.renders.iter().collect();
        by_time.sort_by(|a, b| b.1.1.total_cmp(&a.1.1));
        for (view, (count, total)) in by_time.iter().take(6) {
            log::info!(
                "learn-perf: {name}: rendered {} {count}x, {total:.1} ms ({:.2} each)",
                view.rsplit("::").next().unwrap_or(view),
                total / *count as f64
            );
        }
        for (why, count) in self.reasons.iter().take(6) {
            log::info!("learn-perf: {name}: built again ({why}) {count}x");
        }
        let named: Vec<String> = self.names.iter().map(|(e, v)| format!("{e} {}", v.rsplit("::").next().unwrap_or(v))).collect();
        if !named.is_empty() {
            log::info!("learn-perf: {name}: views built: {}", named.join(", "));
        }
        stats(&format!("{name}: frame wall"), &mut self.wall.clone());
        stats(&format!("{name}: frame work"), &mut self.work)
    }
}

fn dirty(d: &Driver, cx: &mut AsyncApp) -> bool {
    d.with_window(cx, |window, _| window.needs_draw_for_test()).unwrap_or(false)
}

fn notifies(name: &str) {
    let mut sites: BTreeMap<String, usize> = BTreeMap::new();
    for (entity, at) in gpui_kit::take_notify_log() {
        *sites.entry(format!("{entity:?} {}:{}", at.file().rsplit("/src/").next().unwrap_or(at.file()), at.line())).or_default() += 1;
    }
    for (global, at) in gpui_kit::take_global_log() {
        *sites
            .entry(format!(
                "global {} {}:{}",
                global.rsplit("::").next().unwrap_or(global),
                at.file().rsplit("/src/").next().unwrap_or(at.file()),
                at.line()
            ))
            .or_default() += 1;
    }
    let mut sites: Vec<_> = sites.into_iter().collect();
    sites.sort_by(|a, b| b.1.cmp(&a.1));
    for (site, count) in sites.iter().take(8) {
        log::info!("learn-perf: {name}: notify from {site} {count}x");
    }
}

/// Frames drawn until a second passes with none building a view (a
/// scrollbar fading after the last step's scroll), at most 6 s.
async fn settle(d: &Driver, name: &str, cx: &mut AsyncApp) {
    let start = Instant::now();
    let mut quiet = Instant::now();
    while quiet.elapsed() < Duration::from_millis(1000) && start.elapsed() < Duration::from_secs(6) {
        gpui_kit::set_render_log(true);
        d.draw();
        let built = !gpui_kit::take_render_log().is_empty();
        gpui_kit::set_render_log(false);
        let _ = gpui_kit::take_rebuild_reasons();
        if built {
            quiet = Instant::now();
        }
        d.wait(8, cx).await;
    }
    log::info!("learn-perf: {name}: settled in {:.0} ms", ms(start.elapsed()) - 1000.);
}

/// Idle for `millis`, once settled: frames asked for (drawn as the display would), scans, CPU.
async fn idle(d: &Driver, view: &Entity<LearnPane>, name: &str, millis: u64, cx: &mut AsyncApp) -> (usize, f64, f64) {
    settle(d, name, cx).await;
    gpui_kit::set_hover_log(true);
    let _ = gpui_kit::take_notify_log();
    let _ = gpui_kit::take_global_log();
    let scans = cx.update(|cx| view.read(cx).scans);
    let cpu = cpu_time();
    let start = Instant::now();
    let mut frames = Frames::default();
    // Drawn every 8 ms whether or not asked, as a display link would while
    // anything asks for the next frame (an animation's `on_next_frame` asks
    // without dirtying the window): a frame that built a view counts.
    let mut built = 0;
    while start.elapsed() < Duration::from_millis(millis) {
        let asked = dirty(d, cx);
        let before = frames.renders.values().map(|r| r.0).sum::<usize>();
        frames.draw(d, cx);
        if asked || frames.renders.values().map(|r| r.0).sum::<usize>() > before {
            built += 1;
        }
        d.wait(8, cx).await;
    }
    let wall = start.elapsed();
    let cpu = (cpu_time() - cpu).as_secs_f64() / wall.as_secs_f64() * 100.;
    let scans = cx.update(|cx| view.read(cx).scans) - scans;
    let count = built;
    let work: f64 = frames.work.iter().sum();
    log::info!(
        "learn-perf: {name}: idle {millis} ms: {count} frames asked for or building a view ({work:.1} ms of frame work in {} drawn), {scans} scans, process CPU {cpu:.0}%",
        frames.wall.len()
    );
    frames.report(&format!("{name} idle"));
    notifies(&format!("{name} idle"));
    gpui_kit::set_hover_log(false);
    (count, work, cpu)
}

/// A pointer swept from `from` to `to` and back, a frame after each move.
async fn sweep(d: &Driver, name: &str, from: Point<Pixels>, to: Point<Pixels>, cx: &mut AsyncApp) -> (f64, f64, f64) {
    let mut frames = Frames::default();
    let mut dispatch = Vec::new();
    gpui_kit::set_hover_log(true);
    let _ = gpui_kit::take_notify_log();
    let steps = 60;
    for pass in 0..2 {
        for step in 0..=steps {
            let t = if pass == 0 { step as f32 / steps as f32 } else { 1. - step as f32 / steps as f32 };
            let at = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            let sent = Instant::now();
            d.with_window(cx, |window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                    cx,
                );
            });
            dispatch.push(ms(sent.elapsed()));
            frames.draw(d, cx);
            d.wait(8, cx).await;
        }
    }
    stats(&format!("{name}: dispatch"), &mut dispatch);
    notifies(name);
    gpui_kit::set_hover_log(false);
    frames.report(name)
}

/// `turns` wheel turns of `dy` at `at`, each handled and drawn.
async fn wheel(d: &Driver, name: &str, at: Point<Pixels>, dy: f32, turns: usize, cx: &mut AsyncApp) -> (f64, f64, f64) {
    let mut frames = Frames::default();
    let mut handled = Vec::new();
    d.with_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
            cx,
        );
    });
    d.frames(100, cx).await;
    gpui_kit::set_hover_log(true);
    let _ = gpui_kit::take_notify_log();
    for i in 0..turns {
        let dy = if i < turns / 2 { dy } else { -dy };
        let t = Instant::now();
        d.with_window(cx, |window, cx| {
            window.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                }),
                cx,
            );
        });
        handled.push(ms(t.elapsed()));
        frames.draw(d, cx);
        d.wait(16, cx).await;
    }
    stats(&format!("{name}: handled"), &mut handled);
    notifies(name);
    gpui_kit::set_hover_log(false);
    frames.report(name)
}

/// A change made by `f`, then its frame: the change's own time plus the frame's.
async fn step(
    d: &Driver,
    view: &Entity<LearnPane>,
    name: &str,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut LearnPane, &mut Context<LearnPane>),
) -> f64 {
    let view2 = view.clone();
    let t = Instant::now();
    d.with_window(cx, |_, cx| view2.update(cx, |p, cx| f(p, cx)));
    let mut frames = Frames::default();
    frames.draw(d, cx);
    let total = ms(t.elapsed());
    let work = frames.work.first().copied().unwrap_or(0.);
    let (page, parts) = cx.update(|cx| (view.read(cx).cards_for_test().map_or(0., |l| l.4), view.read(cx).course_parts_for_test()));
    log::info!(
        "learn-perf: {name}: {total:.1} ms to its first frame (frame work {work:.1} ms; the course page's last render {page:.1} ms, in parts {parts:?})"
    );
    d.frames(200, cx).await;
    total
}

/// Budgets that a lesson's open course page and map stay within, in the
/// development build: the daily app is one (native/README.md). Measured
/// November 5, 2026 on a copy of Macklin's TOBIRA course in the
/// development build: before the fixes a hover took 339–416 ms (p95), a
/// wheel turn 342–345 ms (p50), the page 400–532 ms to show, Home 347 ms, a
/// map zoom 81 ms; after, 8.1–8.3, 4.3–4.4 (13.6–14.1 p95), 65–66, 13–14
/// and 6.8–6.9 ms. The release build measured 8–11 ms a hover before these
/// fixes, which is why the development build's lag went unseen. A frame's
/// budget is a 60 Hz frame; the machine is usually loaded (Macklin's
/// models), as it was for these measurements.
pub struct Budget;
impl Budget {
    /// Frames asked for in 3 s with nothing happening, once settled.
    pub const IDLE_FRAMES: usize = 3;
    /// A pointer move's frame work, p95.
    pub const HOVER_P95: f64 = 16.;
    /// A wheel turn's frame work, p95.
    pub const WHEEL_P95: f64 = 16.;
    /// A map zoom's frame work, p50 (the first steps to a new label size
    /// shape the labels).
    pub const MAP_WHEEL_P50: f64 = 16.;
    /// A course-page tab, or another lesson's page, to its first frame.
    pub const TAB_MS: f64 = 100.;
    /// The course page or the map shown, to its first frame.
    pub const SHOWN_MS: f64 = 150.;
}

/// What [`measure`] found, in ms (frames: counts).
#[derive(Debug, Default)]
pub struct Report {
    pub course_shown: f64,
    pub course_idle_frames: usize,
    pub course_hover_p95: f64,
    pub course_wheel_p50: f64,
    pub course_wheel_p95: f64,
    pub tabs: Vec<(&'static str, f64)>,
    pub cards_wheel_p50: f64,
    pub cards_wheel_p95: f64,
    /// The lesson list open (docked on a wide pane, a drawer here: every
    /// page draws it, with each lesson's count): a hover over it and the
    /// page, on this lesson's page and another's.
    pub list_hover_p95: f64,
    pub other_hover_p95: f64,
    pub ribbon_course_p95: f64,
    pub map_shown: f64,
    pub map_settled: f64,
    pub map_idle_frames: usize,
    pub map_hover_p95: f64,
    pub map_wheel_p50: f64,
    pub ribbon_map_p95: f64,
    pub map_idle_after: usize,
}

impl Report {
    /// Each budget missed, named.
    pub fn over_budget(&self) -> Vec<String> {
        let mut failed = Vec::new();
        let mut check = |ok: bool, what: String| {
            if !ok {
                failed.push(what);
            }
        };
        check(self.course_idle_frames <= Budget::IDLE_FRAMES, format!("course page idle: {} frames", self.course_idle_frames));
        check(self.course_hover_p95 <= Budget::HOVER_P95, format!("course page hover p95 {:.1} ms", self.course_hover_p95));
        check(self.course_wheel_p95 <= Budget::WHEEL_P95, format!("course page wheel p95 {:.1} ms", self.course_wheel_p95));
        check(self.course_shown <= Budget::SHOWN_MS, format!("course page shown in {:.1} ms", self.course_shown));
        for (tab, took) in &self.tabs {
            check(*took <= Budget::TAB_MS, format!("course tab {tab} {took:.1} ms"));
        }
        check(self.cards_wheel_p95 <= Budget::WHEEL_P95, format!("cards tab wheel p95 {:.1} ms", self.cards_wheel_p95));
        check(self.list_hover_p95 <= Budget::HOVER_P95, format!("lesson list hover p95 {:.1} ms", self.list_hover_p95));
        check(self.other_hover_p95 <= Budget::HOVER_P95, format!("another lesson's page hover p95 {:.1} ms", self.other_hover_p95));
        check(self.ribbon_course_p95 <= Budget::HOVER_P95, format!("ribbon hover (course page) p95 {:.1} ms", self.ribbon_course_p95));
        check(self.map_shown <= Budget::SHOWN_MS, format!("map shown in {:.1} ms", self.map_shown));
        check(self.map_idle_frames <= Budget::IDLE_FRAMES, format!("map idle: {} frames", self.map_idle_frames));
        check(self.map_hover_p95 <= Budget::HOVER_P95, format!("map hover p95 {:.1} ms", self.map_hover_p95));
        check(self.map_wheel_p50 <= Budget::MAP_WHEEL_P50, format!("map wheel p50 {:.1} ms", self.map_wheel_p50));
        check(self.ribbon_map_p95 <= Budget::HOVER_P95, format!("ribbon hover (map) p95 {:.1} ms", self.ribbon_map_p95));
        check(self.map_idle_after <= Budget::IDLE_FRAMES, format!("map idle after use: {} frames", self.map_idle_after));
        failed
    }
}

/// Opens `lesson` (a note's path) in Learn's course page, then its map,
/// and measures each interaction (the module's list).
pub async fn measure(d: &Driver, view: &Entity<LearnPane>, lesson: &str, cx: &mut AsyncApp) -> Report {
    let mut r = Report::default();
    let pane = cx.update(|cx| view.read(cx).bounds.get());
    let middle = point(pane.origin.x + pane.size.width / 2., pane.origin.y + pane.size.height / 2.);
    let lesson = lesson.to_owned();
    // The course page.
    r.course_shown = step(d, view, "course page shown", cx, |p, cx| p.show_course(&lesson, cx)).await;
    d.frames(1500, cx).await;
    r.course_idle_frames = idle(d, view, "course page", 3000, cx).await.0;
    r.course_hover_p95 = sweep(
        d,
        "course page hover",
        point(pane.origin.x + px(60.), pane.origin.y + px(80.)),
        point(pane.right() - px(60.), pane.bottom() - px(80.)),
        cx,
    )
    .await
    .1;
    (r.course_wheel_p50, r.course_wheel_p95, _) = wheel(d, "course page wheel", middle, -120., 20, cx).await;
    for (i, tab) in crate::learn::course_page::TABS.iter().enumerate() {
        let took = step(d, view, &format!("course tab {tab}"), cx, |p, cx| p.set_course_tab_for_test(i, cx)).await;
        r.tabs.push((tab, took));
        if *tab == "Cards" {
            (r.cards_wheel_p50, r.cards_wheel_p95, _) = wheel(d, "cards tab wheel", middle, -200., 20, cx).await;
        }
    }
    let took = step(d, view, "course tab Home, again", cx, |p, cx| p.set_course_tab_for_test(0, cx)).await;
    r.tabs.push(("Home, again", took));
    // The lesson list open over the page, then over another lesson's page.
    let sweep_from = point(pane.origin.x + px(40.), pane.origin.y + px(80.));
    let sweep_to = point(pane.right() - px(60.), pane.bottom() - px(80.));
    step(d, view, "lesson list opened", cx, |p, cx| p.set_list_open_for_test(true, cx)).await;
    r.list_hover_p95 = sweep(d, "lesson list hover, course page", sweep_from, sweep_to, cx).await.1;
    let other = cx.update(|cx| view.read(cx).library_for_test().lessons.iter().map(|l| l.lesson.path.clone()).find(|p| *p != lesson));
    if let Some(other) = other {
        let took = step(d, view, "another lesson's course page", cx, |p, cx| p.show_course(&other, cx)).await;
        r.tabs.push(("another lesson", took));
        step(d, view, "lesson list opened over it", cx, |p, cx| p.set_list_open_for_test(true, cx)).await;
        r.other_hover_p95 = sweep(d, "lesson list hover, another lesson's page", sweep_from, sweep_to, cx).await.1;
        let took = step(d, view, "back to the course page", cx, |p, cx| p.show_course(&lesson, cx)).await;
        r.tabs.push(("back to the course", took));
    }
    step(d, view, "lesson list closed", cx, |p, cx| p.set_list_open_for_test(false, cx)).await;
    r.ribbon_course_p95 = sweep(d, "ribbon hover, course page open", point(px(22.), px(60.)), point(px(22.), px(760.)), cx).await.1;
    // The map.
    r.map_shown = step(d, view, "map shown", cx, |p, cx| p.show_lesson(&lesson, cx)).await;
    let graph = cx.update(|cx| view.read(cx).graph.clone());
    let t = Instant::now();
    let settled = d.until(10000, cx, |cx| cx.update(|cx| !graph.read(cx).nodes_for_test().1)).await.is_some();
    r.map_settled = ms(t.elapsed());
    log::info!(
        "learn-perf: map settled: {settled} after {:.0} ms ({} nodes)",
        r.map_settled,
        cx.update(|cx| graph.read(cx).nodes_for_test().0.len())
    );
    d.frames(1000, cx).await;
    r.map_idle_frames = idle(d, view, "map", 3000, cx).await.0;
    r.map_hover_p95 = sweep(
        d,
        "map hover",
        point(pane.origin.x + px(60.), pane.origin.y + px(80.)),
        point(pane.right() - px(60.), pane.bottom() - px(120.)),
        cx,
    )
    .await
    .1;
    r.map_wheel_p50 = wheel(d, "map wheel (zoom)", middle, -60., 20, cx).await.0;
    r.ribbon_map_p95 = sweep(d, "ribbon hover, map open", point(px(22.), px(60.)), point(px(22.), px(760.)), cx).await.1;
    r.map_idle_after = idle(d, view, "map after", 3000, cx).await.0;
    log::info!("learn-perf: {r:?}");
    r
}

/// The Learn check's step: a generated course the size of a real language
/// course ([`super::big_course`]) opened, measured within budget, removed.
pub async fn check(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, cx: &mut AsyncApp) {
    let title = "Generated language course";
    let scans = cx.update(|cx| view.read(cx).scans);
    let lesson = super::big_course::write(vault, title);
    crate::index::of(vault).touched([lesson.clone()]);
    let read = d
        .until(20000, cx, |cx| {
            cx.update(|cx| {
                view.read(cx).scans > scans
                    && view
                        .read(cx)
                        .library_for_test()
                        .lessons
                        .iter()
                        .any(|l| l.lesson.path == lesson && l.decks.len() == super::big_course::DECKS)
            })
        })
        .await
        .is_some();
    let atoms =
        cx.update(|cx| view.read(cx).library_for_test().lessons.iter().find(|l| l.lesson.path == lesson).map_or(0, |l| l.atoms.len()));
    let report = measure(d, view, &lesson, cx).await;
    let over = report.over_budget();
    d.ok(
        &format!("a course of {} skills, {} decks and {} cards (~11,000 reviews) and a placement stays responsive in this build: nothing redraws while idle, a hover's frame under {} ms (p95, the lesson list open too, and on another lesson's page), a wheel turn's under {} ms (p95) on the course page and its Cards tab, a map zoom's under {} ms (p50), a tab under {} ms, the page and the map shown under {} ms", super::big_course::SKILLS, super::big_course::DECKS, super::big_course::CARDS, Budget::HOVER_P95, Budget::WHEEL_P95, Budget::MAP_WHEEL_P50, Budget::TAB_MS, Budget::SHOWN_MS),
        read && atoms > 10_000 && over.is_empty(),
        format!("read {read}, {atoms} atoms; over budget: {}", over.join("; ")),
    );
    // Gone again, for the steps after.
    let scans = cx.update(|cx| view.read(cx).scans);
    let _ = std::fs::remove_dir_all(vault.join("Learning").join(title));
    crate::index::of(vault).touched([lesson]);
    let _ = d.until(8000, cx, |cx| cx.update(|cx| view.read(cx).scans > scans)).await;
    cx.update(|cx| view.update(cx, |p, cx| p.show_today(cx)));
    d.frames(200, cx).await;
}

/// `NOTOLIBRA_LEARN_PERF=<lesson title>` (else `generate`: [`super::big_course`]
/// written into the vault first).
pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let title = std::env::var("NOTOLIBRA_LEARN_PERF").ok().filter(|t| !t.is_empty() && t != "1").unwrap_or_else(|| "generate".to_owned());
    let Some(d) = Driver::new("learn-perf", workspace, window, path, cx) else {
        log::error!("learn-perf: no window");
        return;
    };
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let title = if title == "generate" {
        let title = "Generated language course".to_owned();
        super::big_course::write(&vault, &title);
        title
    } else {
        title
    };
    let lesson = format!("Learning/{title}/{title}.md");
    if !vault.join(&lesson).exists() {
        log::error!("learn-perf: FAIL no lesson at {}", vault.join(&lesson).display());
        return;
    }
    d.frames(800, cx).await;
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    d.type_text("learn");
    d.frames(150, cx).await;
    d.key(36, "\r", 0);
    let opened = d.until(3000, cx, |cx| d.active(cx).1 == "learn").await.is_some();
    let (id, _, _) = d.active(cx);
    let Some(view) =
        d.until(3000, cx, |cx| d.read(cx, |ws, _| ws.learn_view(&id)).is_some()).await.and_then(|_| d.read(cx, |ws, _| ws.learn_view(&id)))
    else {
        log::error!("learn-perf: FAIL Learn didn't open ({opened})");
        return;
    };
    let t = Instant::now();
    let loaded = d
        .until(20000, cx, |cx| cx.update(|cx| view.read(cx).library_for_test().lessons.iter().any(|l| l.lesson.path == lesson)))
        .await
        .is_some();
    let atoms = cx.update(|cx| {
        view.read(cx)
            .library_for_test()
            .lessons
            .iter()
            .find(|l| l.lesson.path == lesson)
            .map(|l| (l.atoms.len(), l.decks.len(), l.units(&Default::default(), chrono::Utc::now()).len()))
    });
    log::info!("learn-perf: the library scanned with {title} in {:.0} ms ({loaded}; atoms, decks, units: {atoms:?})", ms(t.elapsed()));
    let report = measure(&d, &view, &lesson, cx).await;
    d.shot("map", None, cx).await;
    let failed = report.over_budget();
    if failed.is_empty() {
        log::info!("learn-perf: PASS {title} within budget");
    } else {
        log::error!("learn-perf: FAIL {title}: {}", failed.join("; "));
    }
}
