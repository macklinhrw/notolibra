//! The Design system applet's off-screen check (`NOTOLIBRA_CAPTURE=<dir/
//! native.png> NOTOLIBRA_DESIGN_TEST=1`): a hidden window and a scratch
//! vault (`/tmp/notolibra-design-test-<pid>/Vault`).
//!
//! It opens the gallery from a new tab's launcher, visits every page from
//! the sidebar (a picture of each: `native-design-<page>.png`), then works
//! the live examples through gpui's event dispatch:
//! - **Buttons:** a click acts; Space and Enter on the focused button act;
//!   a disabled button ignores a click and Space; a loading one ignores clicks.
//! - **Choices:** switches and checkboxes report changes, a mixed parent checks all,
//!   and arrow keys move and choose in a radio group, a segmented control and tabs.
//! - **Select:** chooses from its menu.
//! - **Text field:** takes typing.
//! - **Dialog:** Escape and the backdrop dismiss it, and Enter confirms.
//! - **Themes:** a preview changes the theme without saving it, and closing the gallery
//!   restores the saved one.

use crate::checks::code::check::Driver;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use ui::gallery::{Gallery, Page, story};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-design-test-{}", std::process::id()))
}

pub fn scratch_vault() -> PathBuf {
    let dir = scratch_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let vault = dir.join("Vault");
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n\nNotes.\n");
    vault
}

const SPACE: (u16, &str) = (49, " ");
const ENTER: (u16, &str) = (36, "\r");
const ESCAPE: (u16, &str) = (53, "\u{1b}");
const DOWN: (u16, &str) = (125, "\u{F701}");
const RIGHT: (u16, &str) = (124, "\u{F703}");

struct Run {
    d: Driver,
    view: Entity<Gallery>,
}

impl Run {
    fn look<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&Gallery, &App) -> R) -> R {
        cx.update(|cx| f(self.view.read(cx), cx))
    }

    fn input(&self, event: PlatformInput, cx: &mut AsyncApp) {
        self.d.with_window(cx, |window, cx| window.dispatch_event(event, cx));
        self.d.draw();
    }

    fn click_at(&self, at: Point<Pixels>, cx: &mut AsyncApp) {
        self.input(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        self.input(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        self.input(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
    }

    /// Clicks the probe `name` at `(dx, dy)` from its top-left corner (its
    /// centre when `None`); whether it was on screen.
    async fn click(&mut self, name: &str, at: Option<(f32, f32)>, cx: &mut AsyncApp) -> bool {
        let Some(bounds) = self.d.until(2000, cx, |_| story::probed(name).is_some()).await.and_then(|_| story::probed(name)) else {
            self.d.ok(&format!("{name} is drawn"), false, "no probe");
            return false;
        };
        let point = match at {
            Some((x, y)) => bounds.origin + point(px(x), px(y)),
            None => bounds.center(),
        };
        self.click_at(point, cx);
        self.d.frames(80, cx).await;
        true
    }

    fn press(&self, (code, chars): (u16, &str)) {
        self.d.key(code, chars, 0);
    }

    fn clicks(&self, cx: &mut AsyncApp) -> (usize, Option<String>) {
        self.look(cx, |g, _| (g.demo.clicks, g.demo.last.as_ref().map(|s| s.to_string())))
    }

    async fn page(&mut self, page: Page, cx: &mut AsyncApp) {
        let view = self.view.clone();
        self.d.with_window(cx, |_, cx| view.update(cx, |g, cx| g.set_page(page, cx)));
        self.d.frames(150, cx).await;
    }
}

/// `NOTOLIBRA_DESIGN_SHOTS=1` (or `only`, which skips the behaviour checks):
/// each page whole, scrolled in parts and joined, in each theme of
/// `NOTOLIBRA_DESIGN_THEMES` (indices into the theme list, default `0,1`),
/// for the pages of `NOTOLIBRA_DESIGN_PAGES` (page ids, default every page).
/// Saved as `full-<theme>-<page>.png` beside the capture.
async fn full_pages(run: &mut Run, cx: &mut AsyncApp) {
    let themes: Vec<usize> = std::env::var("NOTOLIBRA_DESIGN_THEMES")
        .unwrap_or_else(|_| "0,1".into())
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let wanted: Option<Vec<String>> =
        std::env::var("NOTOLIBRA_DESIGN_PAGES").ok().map(|s| s.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect());
    let pages: Vec<Page> = Page::ALL.into_iter().filter(|p| wanted.as_ref().is_none_or(|w| w.iter().any(|id| id == p.id()))).collect();
    let view = run.view.clone();
    for theme in themes {
        run.d.with_window(cx, |_, cx| view.update(cx, |g, cx| g.preview_theme(Some(theme), cx)));
        run.d.frames(150, cx).await;
        let name = cx.update(|cx| ui::theme(cx).name.to_lowercase().replace(' ', "-"));
        for &page in &pages {
            run.page(page, cx).await;
            let (max, shown) = run.look(cx, |g, _| g.page_extent());
            let bounds = run.look(cx, |g, _| g.page_bounds());
            let step = (shown - px(40.)).max(px(100.));
            let mut parts = Vec::new();
            let mut y = px(0.);
            loop {
                let at = y.min(max);
                run.d.with_window(cx, |_, cx| view.update(cx, |g, cx| g.scroll_page_to(at, cx)));
                run.d.frames(60, cx).await;
                let part = format!("part-{name}-{}-{}", page.id(), parts.len());
                run.d.shot(&part, Some(bounds), cx).await;
                parts.push((
                    at,
                    run.d.dir.join(format!("native-{}-{part}.png", run.d.tag)),
                    run.d.dir.join(format!("native-{}-window-{part}.png", run.d.tag)),
                ));
                if at >= max {
                    break;
                }
                y += step;
            }
            let images: Vec<(Pixels, image::RgbaImage)> =
                parts.iter().filter_map(|(at, file, _)| image::open(file).ok().map(|i| (*at, i.to_rgba8()))).collect();
            if let Some((_, first)) = images.first() {
                let scale = first.height() as f32 / f32::from(shown).max(1.);
                let total = (f32::from(max) * scale) as u32 + first.height();
                let mut sheet = image::RgbaImage::new(first.width(), total);
                for (at, part) in &images {
                    image::imageops::overlay(&mut sheet, part, 0, (f32::from(*at) * scale) as i64);
                }
                let file = run.d.dir.join(format!("full-{name}-{}.png", page.id()));
                match sheet.save(&file) {
                    Ok(()) => log::info!("design: saved {}", file.display()),
                    Err(e) => log::error!("design: {}: {e}", file.display()),
                }
            }
            for (_, part, window) in parts {
                let _ = std::fs::remove_file(part);
                let _ = std::fs::remove_file(window);
            }
        }
    }
    run.d.with_window(cx, |_, cx| view.update(cx, |g, cx| g.preview_theme(None, cx)));
    run.page(Page::Button, cx).await;
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(d) = Driver::new("design", workspace, window, path, cx) else {
        log::error!("design: no window");
        return;
    };
    d.frames(500, cx).await;
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    d.type_text("design");
    d.frames(150, cx).await;
    d.key(36, "\r", 0);
    let mut d = d;
    let opened = d.until(3000, cx, |cx| d.active(cx).1 == "design-system").await.is_some();
    let (id, kind, _) = d.active(cx);
    d.ok("the launcher's Design system applet opens in its tab", opened && kind == "design-system", &kind);
    let found = d.until(3000, cx, |cx| d.read(cx, |ws, _| ws.design_view(&id)).is_some()).await.is_some();
    let Some(view) = found.then(|| d.read(cx, |ws, _| ws.design_view(&id))).flatten() else {
        d.summary();
        return;
    };
    let saved_theme = cx.update(|cx| ui::theme(cx).name.clone());
    d.ok("the design system's theme is the vault's", saved_theme == "Notolibra", &saved_theme);
    // The gallery alone in the window, as Macklin would review it.
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    let mut run = Run { d, view };
    run.d.frames(300, cx).await;

    // Whole pages in several themes, for design reviews (`NOTOLIBRA_DESIGN_SHOTS`).
    if let Ok(mode) = std::env::var("NOTOLIBRA_DESIGN_SHOTS") {
        full_pages(&mut run, cx).await;
        if mode == "only" {
            let Run { mut d, view } = run;
            drop(view);
            d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
            d.summary();
            return;
        }
    }

    // Every page, from the sidebar.
    let mut reached = Vec::new();
    for page in Page::ALL {
        cx.update(|cx| run.view.update(cx, |g, cx| g.reveal(page, cx)));
        run.d.frames(60, cx).await;
        if run.click(page.nav_probe(), None, cx).await {
            run.d.frames(120, cx).await;
            if run.look(cx, |g, _| g.page()) == page {
                reached.push(page.id());
            }
            run.d.shot(page.id(), None, cx).await;
        }
    }
    run.d.ok(
        "every page opens from the sidebar",
        reached.len() == Page::ALL.len(),
        format!("{} of {}: {reached:?}", reached.len(), Page::ALL.len()),
    );

    // Buttons.
    run.page(Page::Button, cx).await;
    let (before, _) = run.clicks(cx);
    run.click("demo-ghost", None, cx).await;
    let (after, last) = run.clicks(cx);
    run.d.ok(
        "a click activates a button",
        after == before + 1 && last.as_deref() == Some("Cancel"),
        format!("{before} → {after}, {last:?}"),
    );
    run.click("demo-outline", None, cx).await;
    let gallery = run.view.downgrade();
    let inside = run
        .d
        .with_window(cx, |window, cx| gallery.upgrade().is_some_and(|view| view.read(cx).focus_handle(cx).contains_focused(window, cx)))
        .unwrap_or(false);
    run.d.ok("a pressed button takes focus", inside, "focus is outside the gallery");
    run.press(SPACE);
    run.d.frames(80, cx).await;
    run.press(ENTER);
    run.d.frames(80, cx).await;
    let (keyed, last) = run.clicks(cx);
    run.d.ok(
        "Space and Enter activate the focused button",
        keyed == after + 3 && last.as_deref() == Some("Export"),
        format!("{after} → {keyed}, {last:?}"),
    );
    let disabled_before = ui::gallery::actions::DISABLED_ACTIVATIONS.load(std::sync::atomic::Ordering::Relaxed);
    run.click("btn-disabled", None, cx).await;
    run.press(SPACE);
    run.d.frames(80, cx).await;
    let disabled_after = ui::gallery::actions::DISABLED_ACTIVATIONS.load(std::sync::atomic::Ordering::Relaxed);
    // A press on a disabled button doesn't take focus, so Space goes to the
    // button focused before (Export); only the disabled one's count matters.
    run.d.ok(
        "a disabled button ignores a click and Space",
        disabled_after == disabled_before,
        format!("{disabled_before} → {disabled_after}"),
    );
    run.click("demo-save", None, cx).await;
    let loading = run.look(cx, |g, _| g.demo.loading);
    let (saved, _) = run.clicks(cx);
    run.click("demo-save", None, cx).await;
    let (again, _) = run.clicks(cx);
    run.d.ok("a loading button ignores clicks", loading && again == saved, format!("loading {loading}, {saved} → {again}"));
    run.d.shot("button-loading", None, cx).await;
    // A button held narrower than its label ends the label with an ellipsis, inside its edge.
    // It's low on the page: scroll the page there first.
    if let Some(b) = ui::gallery::story::probed("btn-narrow") {
        let at = point(px(1000.), px(600.));
        run.input(
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(500.) - b.origin.y)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
            }),
            cx,
        );
        run.d.frames(80, cx).await;
    }
    let narrow = run
        .d
        .until(2000, cx, |_| ui::gallery::story::probed("btn-narrow").is_some())
        .await
        .and_then(|_| ui::gallery::story::probed("btn-narrow"));
    run.d.ok(
        "a button held narrower than its label stays at its width",
        narrow.is_some_and(|b| b.size.width <= px(240.5)),
        format!("{narrow:?}"),
    );
    if let Some(b) = narrow {
        run.d
            .shot(
                "button-narrow",
                Some(Bounds::new(point(b.origin.x - px(16.), b.origin.y - px(12.)), size(px(280.), b.size.height + px(24.)))),
                cx,
            )
            .await;
    }

    // Switches and checkboxes.
    run.page(Page::Switch, cx).await;
    let was = run.look(cx, |g, _| g.demo.switches[1]);
    run.click("switch-1", Some((16., 10.)), cx).await;
    let now = run.look(cx, |g, _| g.demo.switches[1]);
    run.press(SPACE);
    run.d.frames(80, cx).await;
    let back = run.look(cx, |g, _| g.demo.switches[1]);
    run.d.ok("a switch toggles by click and by Space", now == !was && back == was, format!("{was} → {now} → {back}"));
    run.page(Page::Checkbox, cx).await;
    run.click("check-all", Some((8., 10.)), cx).await;
    let all = run.look(cx, |g, _| g.demo.checks);
    run.click("check-0", Some((8., 10.)), cx).await;
    let one_off = run.look(cx, |g, _| g.demo.checks);
    run.click("check-all", Some((8., 10.)), cx).await;
    let mixed_to_all = run.look(cx, |g, _| g.demo.checks);
    run.d.ok(
        "a mixed parent checks all, a child unchecks one",
        all == [true; 3] && one_off == [false, true, true] && mixed_to_all == [true; 3],
        format!("{all:?} {one_off:?} {mixed_to_all:?}"),
    );
    run.d.shot("checkbox-after", None, cx).await;

    // Roving focus: radios, segments, tabs.
    run.page(Page::Radio, cx).await;
    run.click("radio-live", Some((8., 10.)), cx).await;
    run.press(DOWN);
    run.d.frames(80, cx).await;
    let first = run.look(cx, |g, _| g.demo.radio);
    run.press(DOWN);
    run.d.frames(80, cx).await;
    run.press(DOWN);
    run.d.frames(80, cx).await;
    let wrapped = run.look(cx, |g, _| g.demo.radio);
    run.d.ok(
        "↓ moves and chooses in a radio group, wrapping",
        first == Some(1) && wrapped == Some(0),
        format!("{first:?}, then {wrapped:?}"),
    );
    run.d.shot("radio-focus", None, cx).await;
    run.page(Page::Segmented, cx).await;
    let start = run.look(cx, |g, _| g.demo.segment);
    run.click("seg-live", Some((20., 14.)), cx).await;
    let clicked = run.look(cx, |g, _| g.demo.segment);
    run.press(RIGHT);
    run.d.frames(80, cx).await;
    let moved = run.look(cx, |g, _| g.demo.segment);
    run.d.ok("a segment chooses by click, → moves", clicked == 0 && moved == 1 && start == 1, format!("{start} → {clicked} → {moved}"));
    run.page(Page::Tabs, cx).await;
    run.click("tabs-live", Some((20., 14.)), cx).await;
    // A click on the current tab only focuses it.
    run.press(RIGHT);
    run.d.frames(80, cx).await;
    let tab = run.look(cx, |g, _| g.demo.tab);
    run.d.ok("→ moves to the next tab", tab == 1, tab);

    // Select.
    run.page(Page::Select, cx).await;
    run.click("select-live", None, cx).await;
    run.d.frames(200, cx).await;
    run.d.shot("select-open", None, cx).await;
    run.press(DOWN);
    run.d.frames(60, cx).await;
    run.press(DOWN);
    run.d.frames(60, cx).await;
    run.press(ENTER);
    run.d.frames(200, cx).await;
    let chosen = run.look(cx, |g, _| g.demo.select);
    run.d.ok("a select chooses from its menu by keyboard", chosen.is_some_and(|i| i > 0), format!("{chosen:?}"));

    // Text field.
    run.page(Page::TextField, cx).await;
    run.click("query", Some((60., 14.)), cx).await;
    run.d.type_text("tasks");
    run.d.frames(120, cx).await;
    let typed = run.look(cx, |g, cx| g.demo.query.read(cx).value().to_string());
    run.d.ok("a text field takes typing", typed == "tasks", &typed);
    run.d.shot("text-field-focused", None, cx).await;

    // Dialog.
    run.page(Page::Dialog, cx).await;
    run.click("dialog-open", None, cx).await;
    run.d.frames(200, cx).await;
    let open = run.look(cx, |g, _| g.demo.dialog_open);
    run.d.shot("dialog-open", None, cx).await;
    run.press(ESCAPE);
    run.d.frames(150, cx).await;
    let (escaped, last) = run.look(cx, |g, _| (!g.demo.dialog_open, g.demo.last.as_ref().map(|s| s.to_string())));
    run.d.ok(
        "a dialog opens, and Escape dismisses it",
        open && escaped && last.as_deref() == Some("Dismissed"),
        format!("open {open}, closed {escaped}, {last:?}"),
    );
    run.click("dialog-open", None, cx).await;
    run.d.frames(200, cx).await;
    run.press(ENTER);
    run.d.frames(150, cx).await;
    let last = run.look(cx, |g, _| (g.demo.dialog_open, g.demo.last.as_ref().map(|s| s.to_string())));
    run.d.ok("Enter confirms a dialog", last == (false, Some("Confirmed".into())), format!("{last:?}"));
    run.click("dialog-open", None, cx).await;
    run.d.frames(200, cx).await;
    run.click_at(point(px(30.), px(860.)), cx);
    run.d.frames(150, cx).await;
    let last = run.look(cx, |g, _| (g.demo.dialog_open, g.demo.last.as_ref().map(|s| s.to_string())));
    run.d.ok("a press on the backdrop dismisses a dialog", last == (false, Some("Dismissed".into())), format!("{last:?}"));

    // Theme preview, not saved; closing the gallery restores the saved theme.
    let view = run.view.clone();
    run.d.with_window(cx, |_, cx| view.update(cx, |g, cx| g.preview_theme(Some(2), cx)));
    run.d.frames(150, cx).await;
    let previewed = cx.update(|cx| ui::theme(cx).name.clone());
    let setting = run.d.read(cx, |_, cx| crate::appearance::settings(cx).theme.label());
    run.page(Page::Colour, cx).await;
    run.d.shot("colour-gruvbox", None, cx).await;
    run.d.ok(
        "a theme preview applies without saving",
        previewed == "Gruvbox Dark" && setting == "Notolibra",
        format!("{previewed} / saved {setting}"),
    );
    drop(view);
    // The check's own handle would keep the gallery alive.
    let Run { mut d, view } = run;
    drop(view);
    d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    // The gallery is released a few frames after its tab closes.
    d.until(3000, cx, |cx| cx.update(|cx| ui::theme(cx).name == "Notolibra")).await;
    let restored = cx.update(|cx| ui::theme(cx).name.clone());
    d.ok("closing the gallery restores the saved theme", restored == "Notolibra", &restored);
    d.summary();
}
