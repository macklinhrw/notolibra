//! The `look` step: pane opacity and blur (`crate::look`, `pane_layers`,
//! `look_panel`), measured in the window server's picture of the window,
//! whose alpha shows what is translucent (nothing is behind a hidden run's
//! window).
//!
//! Opaque, nothing gets a surface of its own; Pane settings opens from the
//! pane menu and Escape closes it; a note pane at 50% is half transparent
//! and its neighbours opaque; a page's pane at 50% fades with its page,
//! which is inside the pane's surface; a 60% default fades the chrome and the
//! other panes, a pane's own opacity staying; a translucent floating pane
//! over a page blurs the page beneath it when blur is on and not when off;
//! a pane's opacity is saved with the layout; and all opaque again, the
//! window is opaque. Pictures: `-look-panel`, `-look-panel-all`, `-look-pane`, `-look-page`,
//! `-look-default`, `-look-blur-off`, `-look-blur-on`.

use super::super::{PaneContent, PaneWorkspace, pane_layers};
use super::{Check, Run, note_group, open_tabs};
use crate::look::Look;
use gpui_kit::*;
use pane_layout::geometry::{self, Bounds as LayoutBounds};
use std::time::{Duration, Instant};

/// The picture `name`, as saved by `Run::shot`, after a few frames: a
/// change shows over two (the window's root draws again after the panes).
async fn picture(run: &Run, name: &str, cx: &mut AsyncApp) -> Option<image::RgbaImage> {
    for _ in 0..6 {
        run.nudge(cx);
        run.draw();
        run.wait(30, cx).await;
    }
    run.shot(name);
    image::open(run.dir.join(format!("{}-{name}.png", run.stem))).ok().map(|i| i.to_rgba8())
}

/// Mean alpha (0–1) of a 9-point square around a window point (the
/// picture is at 2×).
fn alpha_at(image: &image::RgbaImage, at: (f32, f32)) -> f32 {
    let (x, y) = ((at.0 * 2.) as i64, (at.1 * 2.) as i64);
    let mut sum = 0.;
    let mut count = 0.;
    for dy in -9..=9 {
        for dx in -9..=9 {
            let (px, py) = (x + dx, y + dy);
            if px >= 0 && py >= 0 && (px as u32) < image.width() && (py as u32) < image.height() {
                sum += image.get_pixel(px as u32, py as u32)[3] as f32 / 255.;
                count += 1.;
            }
        }
    }
    if count > 0. { sum / count } else { 0. }
}

/// Mean absolute horizontal step in luminance over a window rectangle: how
/// sharp what shows there is.
fn sharpness(image: &image::RgbaImage, rect: LayoutBounds) -> f32 {
    let lum = |x: u32, y: u32| {
        let p = image.get_pixel(x, y);
        (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) * p[3] as f32 / 255.
    };
    let (x0, y0) = ((rect.x * 2.) as u32, (rect.y * 2.) as u32);
    let (x1, y1) = (((rect.x + rect.width) * 2.) as u32, ((rect.y + rect.height) * 2.) as u32);
    let (x1, y1) = (x1.min(image.width() - 1), y1.min(image.height() - 1));
    let mut sum = 0.;
    let mut count = 0.;
    for y in (y0..y1).step_by(2) {
        for x in x0..x1.saturating_sub(1) {
            sum += (lum(x + 1, y) - lum(x, y)).abs();
            count += 1.;
        }
    }
    if count > 0. { sum / count } else { 0. }
}

impl PaneWorkspace {
    /// A group's centre in the window.
    fn centre_of(&self, group: &str) -> Option<(f32, f32)> {
        let rect = self.float_rect(group).or_else(|| geometry::group_bounds(&self.layout).get(group).copied())?;
        let origin = self.drag.origin();
        Some(((rect.x + rect.width / 2.) as f32 + f32::from(origin.x), (rect.y + rect.height / 2.) as f32 + f32::from(origin.y)))
    }
}

fn near(value: f32, wanted: f32) -> bool {
    (value - wanted).abs() < 0.08
}

/// Scrolls over the open modal's panel and pushes a notification (which
/// changes the window's dialog state without opening a dialog), drawing
/// between.
async fn stir(run: &Run, cx: &mut AsyncApp) {
    use gpui_kit::component::WindowExt as _;
    let centre = std::cell::Cell::new(None);
    run.act(cx, |_, window, _| centre.set(::ui::dialog_frames(window).first().map(|(b, _)| b.center())));
    if let Some(at) = centre.get() {
        for _ in 0..4 {
            let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            });
            let _ = run.window.update(cx, |_, window, cx| {
                window.dispatch_event(event, cx);
            });
            run.draw();
            run.wait(30, cx).await;
        }
    }
    let _ = run.window.update(cx, |_, window, cx| window.push_notification("Look check", cx));
    for _ in 0..10 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
}

pub(super) async fn look(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    // Opaque, blur off while alpha is measured.
    run.act(cx, |ws, _, cx| ws.set_look(Look { opacity: 1., blur: false, ..Look::default() }, false, cx));
    open_tabs(run, cx).await;
    let (Some(notes), Some(files), Some(browser)) = (
        run.read(cx, |ws, _| note_group(ws, "Welcome")),
        run.read(cx, |ws, _| {
            ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "files").and_then(|id| ws.group_of_pane(&id))
        }),
        run.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.layout.panels[id].kind == "browser")),
    ) else {
        check.ok("look setup", false, "no notes, Files or page");
        return;
    };
    let Some(page_group) = run.read(cx, |ws, _| ws.group_of_pane(&browser)) else { return };
    run.settle(20, cx).await;
    let opaque = run.read(cx, |ws, _| ws.pane_layers.surface_for_check("main").is_none());
    check.ok("opaque, nothing draws on a surface of its own", opaque, "a main surface");

    // Pane settings opens from the pane menu's item, and Escape closes it.
    run.act(cx, |ws, _, cx| ws.open_pane_settings(&notes, cx));
    run.settle(20, cx).await;
    run.shot("look-panel");
    run.act(cx, |ws, _, cx| {
        if let Some(panel) = &mut ws.look_panel {
            panel.tab = 1;
        }
        cx.notify();
    });
    let _ = picture(run, "look-panel-all", cx).await;
    run.act(cx, |ws, window, cx| ws.focus_handle.focus(window, cx));
    run.key(53, "\u{1b}", 0);
    run.settle(10, cx).await;
    check.ok("Escape closes Pane settings", run.read(cx, |ws, _| ws.look_panel.is_none()), "still open");

    // The note pane at 50%.
    run.act(cx, |ws, _, cx| ws.set_pane_opacity(&notes, Some(0.5), true, cx));
    run.settle(30, cx).await;
    if let (Some(image), Some(at), Some(beside)) =
        (picture(run, "look-pane", cx).await, run.read(cx, |ws, _| ws.centre_of(&notes)), run.read(cx, |ws, _| ws.centre_of(&files)))
    {
        let (a, b) = (alpha_at(&image, at), alpha_at(&image, beside));
        check.ok("a pane at 50% is half transparent, its neighbour opaque", near(a, 0.5) && b > 0.97, format!("{a:.2} {b:.2}"));
    }
    let own =
        run.read(cx, |ws, _| ws.pane_layers.surface_for_check(&notes).is_some() && ws.pane_layers.surface_for_check("main").is_some());
    check.ok("it draws on a surface of its own over the main one", own, "no surfaces");

    // The page's pane at 50%: the page fades with it, inside its surface.
    run.act(cx, |ws, _, cx| ws.set_pane_opacity(&page_group, Some(0.5), true, cx));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        run.draw();
        run.wait(50, cx).await;
        if run.read(cx, |ws, cx| matches!(ws.contents.get(&browser), Some(PaneContent::Browser(b)) if b.read(cx).reveal_state_for_test() == (true, true, true))) {
            break;
        }
    }
    run.settle(30, cx).await;
    let page = run.read(cx, |ws, cx| match ws.contents.get(&browser) {
        Some(PaneContent::Browser(b)) => b.read(cx).page_bounds_for_test().map(|b| (f32::from(b.center().x), f32::from(b.center().y))),
        _ => None,
    });
    if let (Some(image), Some(page)) = (picture(run, "look-page", cx).await, page) {
        let a = alpha_at(&image, page);
        check.ok("a page fades with its pane", near(a, 0.5), format!("{a:.2}"));
    }
    let inside = run
        .with_window(cx, |window, cx| {
            let ws = run.workspace.read(cx);
            let surface = ws.pane_layers.surface_for_check(&page_group)?;
            let page = match ws.contents.get(&browser) {
                Some(PaneContent::Browser(b)) => pane_layers::page_surface_for_check(b.entity_id())?,
                _ => return None,
            };
            Some(pane_layers::parent_for_check(window, page) == Some(surface))
        })
        .flatten();
    check.ok("the page is inside its pane's surface", inside == Some(true), format!("{inside:?}"));

    // A 60% default: the chrome and Files fade; the notes keep their 50%.
    run.act(cx, |ws, _, cx| ws.set_look(Look { opacity: 0.6, blur: false, ..Look::default() }, false, cx));
    run.settle(30, cx).await;
    if let (Some(image), Some(notes_at), Some(files_at)) =
        (picture(run, "look-default", cx).await, run.read(cx, |ws, _| ws.centre_of(&notes)), run.read(cx, |ws, _| ws.centre_of(&files)))
    {
        let ribbon = alpha_at(&image, (22., 400.));
        let (n, f) = (alpha_at(&image, notes_at), alpha_at(&image, files_at));
        check.ok(
            "the default fades the chrome and the other panes, not a pane's own",
            near(ribbon, 0.6) && near(f, 0.6) && near(n, 0.5),
            format!("ribbon {ribbon:.2} files {f:.2} notes {n:.2}"),
        );
    }

    // A translucent floating pane over the page: blurred beneath when blur is on.
    run.act(cx, |ws, window, cx| {
        ws.set_look(Look { opacity: 1., blur: false, ..Look::default() }, false, cx);
        ws.set_pane_opacity(&page_group, None, false, cx);
        ws.set_pane_opacity(&notes, None, false, cx);
        if let Some(reference) = ws.pane_titled("Reference").first().cloned() {
            ws.float_tab(&reference, window, cx);
        }
    });
    run.settle(30, cx).await;
    let float = run.read(cx, |ws, _| ws.layout.floating.last().map(|f| f.group.id.clone()));
    let Some(float) = float else {
        check.ok("look: a floating pane", false, "none");
        return;
    };
    let body = run.read(cx, |ws, _| {
        let origin = ws.drag.origin();
        let page = ws.contents.get(&browser).and_then(|c| match c {
            PaneContent::Browser(_) => geometry::group_bounds(&ws.layout).get(&page_group).copied(),
            _ => None,
        })?;
        let rect = LayoutBounds::new(page.x + 20., page.y + 120., (page.width - 40.).min(420.), 300.);
        Some((
            rect,
            LayoutBounds::new(rect.x + f64::from(f32::from(origin.x)), rect.y + f64::from(f32::from(origin.y)), rect.width, rect.height),
        ))
    });
    let Some((rect, in_window)) = body else { return };
    run.act(cx, |ws, _, cx| {
        if let Some(floating) = ws.layout.floating_mut(&float) {
            floating.bounds = rect;
        }
        ws.set_pane_opacity(&float, Some(0.3), false, cx);
    });
    run.settle(40, cx).await;
    // The area under the floating pane's content, clear of its header.
    let probe = LayoutBounds::new(in_window.x + 20., in_window.y + 60., in_window.width - 40., in_window.height - 80.);
    let off = picture(run, "look-blur-off", cx).await.map(|i| sharpness(&i, probe));
    run.act(cx, |ws, _, cx| ws.set_look(Look { opacity: 1., blur: true, strength: 30., ..Look::default() }, false, cx));
    run.settle(40, cx).await;
    for _ in 0..10 {
        run.draw();
        run.wait(30, cx).await;
    }
    let on = picture(run, "look-blur-on", cx).await.map(|i| sharpness(&i, probe));
    let blur = run.read(cx, |ws, _| ws.pane_layers.surface_for_check(&format!("blur-{float}")).is_some());
    check.ok("a translucent floating pane has a blur beneath it", blur, "none");
    check.ok(
        "blur on, what shows through it is blurred",
        matches!((off, on), (Some(off), Some(on)) if on < off * 0.75),
        format!("sharpness off {off:?} on {on:?}"),
    );

    // Blur off for this pane: none beneath it, what shows through is sharp.
    run.act(cx, |ws, _, cx| ws.set_pane_blur(&float, false, cx));
    let unblurred = picture(run, "look-pane-blur-off", cx).await.map(|i| sharpness(&i, probe));
    let none = run.read(cx, |ws, _| ws.pane_layers.surface_for_check(&format!("blur-{float}")).is_none());
    check.ok("a pane's blur off, none is beneath it", none, "a blur");
    check.ok(
        "and what shows through it stays sharp",
        matches!((off, unblurred), (Some(off), Some(u)) if u > off * 0.9),
        format!("off {off:?} pane off {unblurred:?}"),
    );
    run.act(cx, |ws, _, cx| ws.set_pane_blur(&float, true, cx));

    // The floating panes' own default: the floating pane at 40%, the tiled
    // ones opaque (blur off to measure).
    run.act(cx, |ws, _, cx| {
        ws.set_pane_opacity(&float, None, false, cx);
        ws.set_look(Look { opacity: 1., float_opacity: 0.4, blur: false, ..Look::default() }, false, cx);
    });
    // It is over the opaque page, so its fade is read from its surface; the
    // tiled panes' alpha from the picture.
    if let (Some(image), Some(beside)) = (picture(run, "look-float-default", cx).await, run.read(cx, |ws, _| ws.centre_of(&files))) {
        let (a, b) = (run.read(cx, |ws, _| ws.pane_layers.opacity_for_check(&float)), alpha_at(&image, beside));
        check.ok(
            "floating panes take their own default, tiled ones theirs",
            a.is_some_and(|a| near(a, 0.4)) && b > 0.97,
            format!("{a:?} {b:.2}"),
        );
    }

    // A tiled pane's blur off cuts it out of the blur behind the window
    // (counted: a hidden run's window has nothing behind it to look at).
    run.act(cx, |ws, _, cx| {
        ws.set_look(Look { opacity: 0.8, blur: true, ..Look::default() }, false, cx);
        ws.set_pane_blur(&notes, false, cx);
    });
    let _ = picture(run, "look-holes", cx).await;
    let holes = run.read(cx, |ws, _| ws.pane_layers.holes_for_check("window"));
    check.ok("a tiled pane's blur off is cut out of the window's blur", holes == Some(1), format!("{holes:?}"));
    run.act(cx, |ws, _, cx| {
        ws.set_pane_blur(&notes, true, cx);
        ws.set_pane_opacity(&float, Some(0.3), false, cx);
    });

    // Blur off and on again, a few times, frames apart: each time the blurs
    // are made again (a cached grain colour freed with its autorelease pool
    // crashed the second time, October 25, 2026).
    for _ in 0..3 {
        for blur in [false, true] {
            run.act(cx, |ws, _, cx| ws.set_look(Look { opacity: 1., blur, strength: 30., ..Look::default() }, false, cx));
            for _ in 0..6 {
                run.nudge(cx);
                run.draw();
                run.wait(40, cx).await;
            }
        }
    }
    let again = run.read(cx, |ws, _| ws.pane_layers.surface_for_check(&format!("blur-{float}")).is_some());
    check.ok("blur turned off and on again, three times, is made again", again, "no blur");

    // A modal dialog takes the floating panes' opacity and is blurred
    // beneath as one is (Macklin, October 27, 2026); closed, its blur goes.
    run.act(cx, |ws, _, cx| ws.set_look(Look { opacity: 1., float_opacity: 0.7, blur: true, strength: 10., ..Look::default() }, false, cx));
    run.act(cx, |_, window, cx| crate::workspace::launcher_popup::open(cx.entity().downgrade(), None, window, cx));
    for _ in 0..12 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
    let _ = picture(run, "look-dialog", cx).await;
    let frames = std::cell::Cell::new(0);
    run.act(cx, |_, window, _| frames.set(::ui::dialog_frames(window).len()));
    let frames = frames.get();
    let blur = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_some());
    check.ok("an open dialog reports its panel", frames == 1, format!("{frames} panels"));
    check.ok("a translucent dialog has a blur beneath it", blur, "none");
    check.ok("dialogs take the floating panes' opacity", near(::ui::dialog_opacity(), 0.7), format!("{:.2}", ::ui::dialog_opacity()));
    // Scrolled, and the window's other state changing (a notification),
    // it keeps its blur: these once forgot the panel, which didn't report
    // again (Macklin, October 27, 2026: "when scrolling in it the blur
    // dissapears somewhat").
    stir(run, cx).await;
    let kept = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_some());
    check.ok("scrolled, and the window's state changed, the dialog keeps its blur", kept, "lost");
    run.act(cx, |_, window, cx| ::ui::close_dialog(window, cx));
    for _ in 0..8 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
    let left = std::cell::Cell::new(0);
    run.act(cx, |_, window, _| left.set(::ui::dialog_frames(window).len()));
    let gone = left.get() == 0 && run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_none());
    check.ok("closed, the dialog's blur goes", gone, "still there");

    // A dialog closing as another opens, in one update (the launcher's Web
    // page opening the address bar): the closed one's panel and blur go, and
    // only the new one's blur shows (Macklin, October 30, 2026: "the old blur
    // cutout from the applet launcher doesn't dissapear"). Dialogs were
    // followed by their count, which this leaves unchanged.
    run.act(cx, |_, window, cx| crate::workspace::launcher_popup::open(cx.entity().downgrade(), None, window, cx));
    for _ in 0..12 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
    let launcher_panel = std::cell::Cell::new(None);
    run.act(cx, |_, window, _| launcher_panel.set(::ui::dialog_frames(window).first().map(|(b, _)| *b)));
    run.act(cx, |_, window, cx| {
        ::ui::close_dialog(window, cx);
        crate::workspace::address_bar::open(cx.entity().downgrade(), None, window, cx);
    });
    for _ in 0..12 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
    let _ = picture(run, "look-dialog-swap", cx).await;
    let panels = std::cell::RefCell::new(Vec::new());
    run.act(cx, |_, window, _| *panels.borrow_mut() = ::ui::dialog_frames(window).into_iter().map(|(b, _)| b).collect());
    let panels = panels.into_inner();
    let blur = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0"));
    let launcher_panel = launcher_panel.get();
    let swapped = launcher_panel.is_some()
        && !panels.iter().any(|b| Some(*b) == launcher_panel)
        && blur.is_none_or(|b| Some(b) != launcher_panel && panels.contains(&b));
    check.ok(
        "a dialog closing as another opens takes its blur with it; only the new one's shows",
        swapped,
        format!("launcher {launcher_panel:?}, panels now {panels:?}, blur {blur:?}"),
    );
    run.act(cx, |_, window, cx| ::ui::close_dialog(window, cx));
    for _ in 0..8 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }

    // The search palette, its own layer, the same; with no dim behind it.
    run.act(cx, |ws, window, cx| ws.open_palette(crate::tools::palette::Mode::All, window, cx));
    for _ in 0..12 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
    let _ = picture(run, "look-palette", cx).await;
    let shown = std::cell::Cell::new(0);
    run.act(cx, |_, window, _| shown.set(::ui::dialog_frames(window).len()));
    let blurred = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_some());
    check.ok("the search palette is blurred beneath", shown.get() == 1 && blurred, format!("{} panels, blur {blurred}", shown.get()));
    stir(run, cx).await;
    let kept = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_some());
    check.ok("scrolled, and the window's state changed, the palette keeps its blur", kept, "lost");
    check.ok("translucent, a modal dims nothing behind it", run.read(cx, |_, cx| ::ui::modal_scrim(::ui::colors(cx)).a == 0.), "a scrim");
    run.act(cx, |ws, window, cx| ws.close_palette(window, cx));
    for _ in 0..8 {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
    let left = std::cell::Cell::new(0);
    run.act(cx, |_, window, _| left.set(::ui::dialog_frames(window).len()));
    let gone = left.get() == 0 && run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_none());
    check.ok("closed, the palette's blur goes", gone, "still there");

    // A popover (the workspace list, a `ui::Panel` on the overlay) takes the
    // same opacity and blur, and its blur goes when it closes, with nothing
    // telling the workspace (Macklin, October 28, 2026: "standardize the
    // background color of dialogs, popovers, anything floating").
    if let Some(ribbon) = run.read(cx, |ws, _| ws.ribbon_view()) {
        // The window's surfaces before, while open and after: the same, so
        // AppKit's views aren't remounted (which dropped the hover under
        // the pointer: a tooltip hid as its blur came; Macklin, October
        // 29, 2026).
        let order = || std::cell::RefCell::new(Vec::new());
        let (before, during, after) = (order(), order(), order());
        run.act(cx, |_, window, _| *before.borrow_mut() = super::super::pane_layers::order_for_check(window));
        let _ = cx.update(|cx| {
            run.window.update(cx, |_, window, cx| {
                ribbon.update(cx, |r, cx| r.open_switcher(Bounds::new(point(px(48.), px(200.)), size(px(36.), px(36.))), true, window, cx))
            })
        });
        for _ in 0..8 {
            run.nudge(cx);
            run.draw();
            run.wait(40, cx).await;
        }
        let _ = picture(run, "look-popover", cx).await;
        let shown = std::cell::Cell::new(0);
        run.act(cx, |_, window, _| shown.set(::ui::dialog_frames(window).len()));
        let blurred = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("popup-blur-0").is_some());
        check.ok(
            "a popover reports its panel and is blurred beneath",
            shown.get() == 1 && blurred,
            format!("{} panels, blur {blurred}", shown.get()),
        );
        run.act(cx, |_, window, _| *during.borrow_mut() = super::super::pane_layers::order_for_check(window));
        let _ = cx.update(|cx| run.window.update(cx, |_, window, cx| ribbon.update(cx, |r, cx| r.close_switcher(window, cx))));
        for _ in 0..8 {
            run.nudge(cx);
            run.draw();
            run.wait(40, cx).await;
        }
        let left = std::cell::Cell::new(0);
        run.act(cx, |_, window, _| left.set(::ui::dialog_frames(window).len()));
        let gone = left.get() == 0 && run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("popup-blur-0").is_none());
        check.ok("closed, the popover's blur goes", gone, format!("{} panels left", left.get()));
        run.act(cx, |_, window, _| *after.borrow_mut() = super::super::pane_layers::order_for_check(window));
        let (before, during, after) = (before.into_inner(), during.into_inner(), after.into_inner());
        check.ok(
            "opening and closing a popover keeps the window's surfaces as they were",
            before == during && during == after,
            format!("{before:?} {during:?} {after:?}"),
        );
    } else {
        check.ok("a popover reports its panel and is blurred beneath", false, "no ribbon");
    }

    // Saved with the layout.
    run.act(cx, |ws, _, cx| ws.set_pane_opacity(&notes, Some(0.7), true, cx));
    let saved = run.read(cx, |ws, _| pane_layout::layout::encode_layout(&ws.layout)["layout"]["groupOpacity"][notes.as_str()].as_f64());
    check.ok("a pane's opacity is saved with the layout", saved.is_some_and(|v| (v - 0.7).abs() < 0.01), format!("{saved:?}"));

    // All opaque again: the window is opaque.
    run.act(cx, |ws, window, cx| {
        ws.set_pane_opacity(&notes, None, true, cx);
        ws.set_pane_opacity(&float, None, true, cx);
        ws.dock(&float, window, cx);
        ws.set_look(Look::default(), false, cx);
    });
    run.settle(40, cx).await;
    if let (Some(image), Some(at)) = (picture(run, "look-opaque", cx).await, run.read(cx, |ws, _| ws.centre_of(&notes))) {
        let a = alpha_at(&image, at);
        check.ok(
            "all opaque again, the window is",
            a > 0.97 && run.read(cx, |ws, _| ws.pane_layers.surface_for_check("main").is_none()),
            format!("{a:.2}"),
        );
    }

    // No floating pane: the window stays opaque, and a translucent dialog
    // or palette is blurred beneath from its first frames, and while it
    // scrolls. Frames only, nothing nudging the workspace: its panel's
    // report alone has to bring the blur (Macklin, October 27, 2026: "when
    // it first opens the blur is not applied", "while im scrolling, there is
    // no blur").
    run.act(cx, |ws, _, cx| ws.set_look(Look { opacity: 1., float_opacity: 0.7, blur: true, strength: 10., ..Look::default() }, false, cx));
    run.settle(20, cx).await;
    for (name, open) in [("dialog", true), ("palette", false)] {
        run.act(cx, |ws, window, cx| {
            if open {
                crate::workspace::launcher_popup::open(cx.entity().downgrade(), None, window, cx);
            } else {
                ws.open_palette(crate::tools::palette::Mode::All, window, cx);
            }
        });
        for _ in 0..12 {
            run.draw();
            run.wait(30, cx).await;
        }
        let _ = picture(run, &format!("look-{name}-opaque"), cx).await;
        let first = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_some());
        check.ok(&format!("opaque window, the {name} is blurred beneath from the first"), first, "no blur");
        let centre = std::cell::Cell::new(None);
        run.act(cx, |_, window, _| centre.set(::ui::dialog_frames(window).first().map(|(b, _)| b.center())));
        if let Some(at) = centre.get() {
            for _ in 0..8 {
                let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                });
                let _ = run.window.update(cx, |_, window, cx| {
                    window.dispatch_event(event, cx);
                });
                run.draw();
                run.wait(30, cx).await;
            }
        }
        let _ = picture(run, &format!("look-{name}-opaque-scrolled"), cx).await;
        let scrolled = run.read(cx, |ws, _| ws.pane_layers.blur_shown_for_check("dialog-blur-0").is_some());
        check.ok(&format!("opaque window, the {name} keeps its blur while it scrolls"), scrolled, "no blur");
        run.act(cx, |ws, window, cx| if open { ::ui::close_dialog(window, cx) } else { ws.close_palette(window, cx) });
        run.settle(20, cx).await;
    }
    themes(run, check, cx).await;
    run.act(cx, |ws, _, cx| ws.set_look(Look::default(), false, cx));
}

/// Every theme, at 70% with blur: the launcher and the palette, pictured
/// (`look-<theme>-launcher`, `-palette`), and their fills alike (Macklin,
/// October 29, 2026: the launcher "has such a darker background than the
/// search"; "we should still be fitting the current theme").
async fn themes(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let before = cx.update(|cx| crate::appearance::settings(cx).theme);
    let mut fills = Vec::new();
    for theme in note_model::palette::ThemeId::ALL {
        let _ = cx.update(|cx| crate::appearance::choose_theme(theme, cx));
        run.settle(20, cx).await;
        for (name, launcher) in [("launcher", true), ("palette", false)] {
            run.act(cx, |ws, window, cx| {
                if launcher {
                    crate::workspace::launcher_popup::open(cx.entity().downgrade(), None, window, cx);
                } else {
                    ws.open_palette(crate::tools::palette::Mode::All, window, cx);
                }
            });
            for _ in 0..12 {
                run.draw();
                run.wait(30, cx).await;
            }
            let image = picture(run, &format!("look-{}-{name}", theme.id()), cx).await;
            fills.push(image.map(|image| SPOTS.map(|(x, y)| image.get_pixel(x, y).0)));
            run.act(cx, |ws, window, cx| if launcher { ::ui::close_dialog(window, cx) } else { ws.close_palette(window, cx) });
            run.settle(20, cx).await;
        }
        // Spots empty in both panels, over the same note.
        let alike = match (&fills[fills.len() - 2], &fills[fills.len() - 1]) {
            (Some(launcher), Some(palette)) => {
                launcher.iter().zip(palette).all(|(a, b)| a.iter().zip(b).take(3).all(|(x, y)| x.abs_diff(*y) <= 3))
            }
            _ => false,
        };
        check.ok(&format!("{}: the launcher and the palette have one fill", theme.id()), alike, format!("{:?}", &fills[fills.len() - 2..]));
    }
    let _ = cx.update(|cx| crate::appearance::choose_theme(before, cx));
    run.settle(20, cx).await;
}

/// Picture points (2×) inside both the launcher and the palette, clear of
/// their content, for `themes`.
const SPOTS: [(u32, u32); 3] = [(1540, 462), (1700, 462), (1900, 462)];
