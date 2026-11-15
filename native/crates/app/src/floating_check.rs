//! `NOTOLIBRA_FLOATING_TEST=1` (with `NOTOLIBRA_CAPTURE`): every dropdown and
//! picker in Settings opened at translucent floating panes (80%, blur on),
//! with gpui-fast's floating guard on (`fast::floating_guard`). A surface drawn
//! over the window that skips the floating material, and so the floating
//! panes' opacity and blur, is a `floating: FAIL`; the check fails on any.
//!
//! Macklin, October 31, 2026: "some dropdowns in the settings menu do not get
//! their blurred applied like how the pane settings does have blur …
//! none of these kinds of components/ui should ever be inconsistent with the
//! rest of the app or uncaught." The guard runs in every hidden run
//! (`capture::move_offscreen`); this check opens what the others don't.

use std::time::Duration;

use crate::capture::mac;
use crate::settings_dialog::{self, Category, TextPart};
use crate::text_models::TextFeature;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms: u64| executor.timer(Duration::from_millis(ms));
    timer(1500).await;
    let Some(ns) = mac::ns_window_of(window, cx) else {
        log::error!("floating: no window");
        return;
    };
    let dir = std::env::var_os("NOTOLIBRA_CAPTURE")
        .map(std::path::PathBuf::from)
        .and_then(|p| p.parent().map(|d| d.to_owned()))
        .unwrap_or_else(std::env::temp_dir);
    let _ = window.update(cx, |_, window, _| window.resize(size(px(1400.), px(900.))));
    let _ = window.update(cx, |_, _, cx| {
        workspace.update(cx, |ws, cx| {
            ws.set_look(
                crate::look::Look { opacity: 1., float_opacity: 0.8, blur: true, strength: 15., ..crate::look::Look::default() },
                false,
                cx,
            )
        })
    });
    timer(300).await;
    let _ = window.update(cx, |_, window, cx| settings_dialog::open_in(window, cx));
    let frames = |n: usize| {
        for _ in 0..n {
            mac::draw_frame(ns);
        }
    };
    timer(400).await;
    frames(3);
    let dialog = window.update(cx, |_, window, cx| settings_dialog::dialog_in(window, cx)).ok().flatten();
    let Some(dialog) = dialog else {
        log::error!("floating: FAIL Settings didn't open");
        return;
    };
    let click = |at: Point<Pixels>, cx: &mut AsyncApp| {
        let _ = window.update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
        });
    };
    let mut opened = 0;
    let mut unblurred: Vec<String> = Vec::new();
    for category in Category::ALL {
        let _ = window.update(cx, |_, window, cx| {
            dialog.update(cx, |d, cx| {
                d.forget_bounds_for_test();
                d.set_category(category, window, cx);
            })
        });
        timer(150).await;
        frames(3);
        let selects = cx.update(|cx| dialog.read(cx).selects_for_test());
        for (key, bounds) in selects {
            // Only what's on screen.
            if f32::from(bounds.bottom()) > 880. || f32::from(bounds.top()) < 0. {
                continue;
            }
            click(bounds.center(), cx);
            // Menus fade in.
            for _ in 0..8 {
                timer(50).await;
                frames(1);
            }
            opened += 1;
            // Its blur is asked for (over the overlay), and Settings' own.
            let (popups, modals) =
                window.update(cx, |_, window, _| (ui::popup_frames(window).len(), ui::modal_frames(window).len())).unwrap_or_default();
            let detail = window.update(cx, |_, window, _| (ui::popup_frames(window), window.surface_primitives_for_test())).ok();
            log::info!("floating: {key} open: {detail:?}");
            if popups == 0 || modals == 0 {
                unblurred.push(format!("{key}: {popups} popup blurs, {modals} dialog blurs"));
            }
            let _ = mac::save_window_png(ns, &dir.join(format!("floating-{}-{key}.png", category.label().replace(' ', "-"))));
            // A press beside it (the row's label) closes the menu.
            click(point(bounds.left() - px(260.), bounds.center().y), cx);
            timer(80).await;
            frames(2);
        }
    }
    // A menu on the popups surface takes clicks: Editor's Default note view
    // set to Read through its menu.
    let _ = window.update(cx, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.forget_bounds_for_test();
            d.set_category(Category::Editor, window, cx)
        })
    });
    timer(150).await;
    frames(3);
    let trigger = cx.update(|cx| dialog.read(cx).bounds_for_test("defaultMode"));
    let mut chose = false;
    if let Some(trigger) = trigger {
        click(trigger.center(), cx);
        for _ in 0..8 {
            timer(50).await;
            frames(1);
        }
        let menu = window.update(cx, |_, window, _| ui::popup_frames(window).first().map(|(b, _)| *b)).ok().flatten();
        if let Some(menu) = menu {
            // Its second row (4 px of padding, rows about 26 px).
            click(point(menu.center().x, menu.top() + px(4. + 26. + 13.)), cx);
            for _ in 0..4 {
                timer(60).await;
                frames(1);
            }
            let vault = cx.update(|cx| workspace.read(cx).vault().to_owned());
            let text = std::fs::read_to_string(vault.join(".second-brain/settings.md")).unwrap_or_default();
            chose = text.contains("defaultMode: read");
            log::info!("floating: chose from the menu: {chose}");
        }
    }
    if !chose {
        unblurred.push("a click on a lifted menu's row didn't choose it".into());
    }
    // Text generation: the model picker and the traits menu.
    let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_category(Category::TextGeneration, window, cx)));
    timer(150).await;
    frames(3);
    for feature in [TextFeature::Text, TextFeature::Suggestions] {
        for part in [TextPart::Model, TextPart::Traits] {
            let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.toggle_text_popup(feature, part, window, cx)));
            timer(150).await;
            frames(4);
            if cx.update(|cx| dialog.read(cx).text_popup_for_test()).is_some() {
                opened += 1;
                let _ = mac::save_window_png(ns, &dir.join(format!("floating-text-{}-{part:?}.png", feature.key())));
                let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.toggle_text_popup(feature, part, window, cx)));
                timer(80).await;
                frames(2);
            }
        }
    }
    let faults = gpui_kit::floating_faults();
    log::info!("floating: opened {opened} dropdowns and pickers");
    if !unblurred.is_empty() {
        log::error!("floating: FAIL dropdowns without a blur: {unblurred:?}");
    }
    if faults.is_empty() && unblurred.is_empty() && opened > 0 {
        log::info!("floating: PASS every surface over the window has the floating material");
    } else {
        log::error!("floating: FAIL {} surfaces without the floating material (opened {opened})", faults.len());
    }
}
