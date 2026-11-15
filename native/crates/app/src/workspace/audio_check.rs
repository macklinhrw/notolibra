//! The audio control system's check (`NOTOLIBRA_CAPTURE=<dir/name.png>
//! NOTOLIBRA_AUDIO_TEST=1`, docs/audio.md), in a hidden window with its own
//! `NOTOLIBRA_SUPPORT_DIR`. A local page (`engine_ui_check`'s `/volume`)
//! makes a tone in an `<audio controls>` at its own volume 0.5 and a Web
//! Audio oscillator; with `NOTOLIBRA_ENGINE_SWITCHES=autoplay-policy=no-user-gesture-required`
//! they play, and without it the volume checks hold all the same (the
//! levels are read, not heard). The run:
//!
//! - sets the pane's volume to 50% (the panel's slider calls the same
//!   `audio::set_volume`): the element plays at 0.25 while the page reads
//!   0.5, and the Web Audio destination's gain is 0.5;
//! - has the page set its own volume, and make a new element: both scale;
//! - sets the master to 50%: everything composes (0.3 × 0.5 × 0.5);
//! - mutes the master: the tab is muted (the engine's tab mute), the Audio
//!   panel, opened from the ribbon, shows the master and every row muted;
//! - saves the layout and reads it back: the pane keeps 50%;
//! - and with real keys: ⌃M mutes the pane in regular mode, ⌃. ⌃, step
//!   the page's playback speed and ⌃/ resets it; in Vim mode `)` and `(`
//!   step the pane's volume, `M` mutes it, `Space u j`, `Space u k` and
//!   `Space u m` the master; `Space v` is media mode: `k` `k` `j` step the
//!   pane's volume, `l` `l` `h` `=` the speed, staying in the mode, Escape
//!   leaves, and `m` mutes and leaves; each key says what it did.
//!
//! Each check logs `audio: PASS` or `audio: FAIL`, then a summary.

use super::PaneWorkspace;
use crate::audio::{self, Level, PaneKey, Target};
use crate::browser_pane::BrowserPane;
use crate::checks::code::check::{CTRL, Driver};
use gpui_kit::*;
use std::path::Path;

/// What `AUDIO_SCRIPT`'s `levels()` reports.
#[derive(Debug, Default)]
struct Levels {
    /// Each element: [the page's volume, what it plays at].
    media: Vec<(f64, f64)>,
    graphs: Vec<f64>,
}

async fn levels(d: &Driver, browser: &Entity<BrowserPane>, cx: &mut AsyncApp) -> Levels {
    static NONCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nonce = NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let prefix = format!("levels:{nonce}:");
    cx.update(|cx| browser.read(cx).report_audio_levels(nonce));
    let title = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).page_state().lock().unwrap().title.clone());
    d.until(3000, cx, |cx| title(cx).starts_with(&prefix)).await;
    let text = title(cx);
    let value: serde_json::Value = serde_json::from_str(text.trim_start_matches(&prefix)).unwrap_or_default();
    let number = |v: &serde_json::Value| v.as_f64().unwrap_or(-1.);
    Levels {
        media: value["media"].as_array().map(|m| m.iter().map(|e| (number(&e[0]), number(&e[1]))).collect()).unwrap_or_default(),
        graphs: value["graphs"].as_array().map(|g| g.iter().map(number).collect()).unwrap_or_default(),
    }
}

/// The test page's player's speed, as the page reads it ("1.25").
async fn rate(d: &Driver, browser: &Entity<BrowserPane>, cx: &mut AsyncApp) -> Option<String> {
    static NONCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let prefix = format!("rate:{}:", NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let title = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).page_state().lock().unwrap().title.clone());
    cx.update(|cx| browser.read(cx).run_script(&format!("document.title = '{prefix}' + window.__page.a.playbackRate")));
    d.until(2000, cx, |cx| title(cx).starts_with(&prefix)).await;
    title(cx).strip_prefix(&prefix).map(str::to_owned)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-4
}

fn message(d: &Driver, cx: &mut AsyncApp) -> Option<String> {
    d.with_window(cx, |window, cx| crate::vim_layer::message_for_test(window, cx)).flatten()
}

/// Waits for the deferred volume key and its message.
async fn settle(d: &Driver, cx: &mut AsyncApp) {
    d.frames(250, cx).await;
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("audio", workspace, window, path, cx) else {
        log::error!("audio: no window");
        return;
    };
    let Some(port) = crate::engine_ui_check::serve() else {
        log::error!("audio: cannot start the test server");
        return;
    };
    d.frames(400, cx).await;
    let url = format!("http://127.0.0.1:{port}/volume");
    d.act(cx, |ws, window, cx| ws.open_web(&url, browser_data::Transition::Typed, None, window, cx));
    let Some(id) = d.read(cx, |ws, _| ws.active_pane()) else {
        log::error!("audio: no pane");
        return;
    };
    let Some(browser) = d.read(cx, |ws, _| ws.browser_for_test(&id)) else {
        d.ok("a web page opens", false, "none");
        return;
    };
    let title = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).page_state().lock().unwrap().title.clone());
    d.until(15000, cx, |cx| title(cx).starts_with("volume:")).await;
    let started = title(cx);
    log::info!("audio: page {started}");
    let pane = Target::Pane(PaneKey::Pane(id.clone()));
    let state = cx.update(|cx| browser.read(cx).page_state());

    // ---- baseline ----
    let base = levels(&d, &browser, cx).await;
    d.ok(
        "at full volume the page's element plays at its own volume",
        base.media.first().is_some_and(|m| near(m.0, 0.5) && near(m.1, 0.5)) && base.graphs.iter().all(|g| near(*g, 1.)),
        format!("{base:?}"),
    );

    // ---- the pane at 50% ----
    cx.update(|cx| audio::set_volume(&pane, 50, true, cx));
    d.frames(200, cx).await;
    let half = levels(&d, &browser, cx).await;
    d.ok(
        "the pane at 50%: the element plays at 0.25 and the page reads back its 0.5",
        half.media.first().is_some_and(|m| near(m.0, 0.5) && near(m.1, 0.25)),
        format!("{half:?}"),
    );
    d.ok(
        "the pane at 50%: Web Audio's destination gain is 0.5",
        !half.graphs.is_empty() && half.graphs.iter().all(|g| near(*g, 0.5)),
        format!("{half:?}"),
    );

    // The page's own volume control composes; a new element starts scaled.
    cx.update(|cx| browser.read(cx).run_script("window.__page.a.volume = 0.3; window.__page.more()"));
    d.frames(200, cx).await;
    let own = levels(&d, &browser, cx).await;
    let has = |l: &Levels, page: f64, plays: f64| l.media.iter().any(|m| near(m.0, page) && near(m.1, plays));
    d.ok(
        "the page sets its own volume (0.3) and makes a new element (0.8): both play at half",
        has(&own, 0.3, 0.15) && has(&own, 0.8, 0.4),
        format!("{own:?}"),
    );
    let read_back = {
        cx.update(|cx| browser.read(cx).run_script("document.title = 'volume-read:' + window.__page.a.volume"));
        d.until(2000, cx, |cx| title(cx).starts_with("volume-read:")).await;
        title(cx)
    };
    d.ok("the page's `volume` reads back what it set", read_back == "volume-read:0.3", &read_back);

    // ---- the master at 50% composes ----
    cx.update(|cx| audio::set_master(Level::new(50, false), true, cx));
    d.frames(200, cx).await;
    let both = levels(&d, &browser, cx).await;
    d.ok(
        "master 50% × pane 50%: the element plays at 0.3 × 0.25, Web Audio at 0.25",
        has(&both, 0.3, 0.075) && both.graphs.iter().all(|g| near(*g, 0.25)),
        format!("{both:?}"),
    );

    // ---- master mute: the tab, and the panel ----
    cx.update(|cx| audio::set_muted(&Target::Master, true, cx));
    d.frames(300, cx).await;
    let silenced = state.lock().unwrap().audio.silenced;
    d.ok("master mute mutes the tab", silenced, format!("{:?}", state.lock().unwrap().audio));
    let ribbon = d.act(cx, |ws, _, cx| ws.ribbon_entity(cx));
    if let Some(ribbon) = &ribbon {
        let ribbon = ribbon.clone();
        d.with_window(cx, |window, cx| ribbon.update(cx, |r, cx| r.activate("audio", window, cx)));
    }
    let rows = |cx: &mut AsyncApp| ribbon.as_ref().and_then(|r| cx.update(|cx| r.update(cx, |r, cx| r.audio_rows_for_test(cx))));
    d.until(6000, cx, |cx| rows(cx).is_some_and(|(_, rows)| !rows.is_empty())).await;
    let shown = rows(cx);
    d.shot("panel-master-muted", None, cx).await;
    d.ok(
        "master mute shows in the Audio panel: the master muted, the page's row muted, in its pane",
        shown.as_ref().is_some_and(|(master, rows)| {
            master.muted && !rows.is_empty() && rows.iter().all(|r| r.2) && rows.iter().any(|r| r.1 == PaneKey::Pane(id.clone()))
        }),
        format!("{shown:?}"),
    );
    cx.update(|cx| audio::set_master(Level::new(100, false), true, cx));
    d.frames(300, cx).await;
    let after = rows(cx);
    d.ok(
        "unmuting the master shows at once, and unmutes the tab",
        after.as_ref().is_some_and(|(master, rows)| !master.muted && rows.iter().all(|r| !r.2)) && !state.lock().unwrap().audio.silenced,
        format!("{after:?}"),
    );
    if let Some(ribbon) = &ribbon {
        let ribbon = ribbon.clone();
        d.with_window(cx, |window, cx| ribbon.update(cx, |r, cx| r.activate("audio", window, cx)));
    }
    d.frames(200, cx).await;

    // ---- a pane's volume is saved with the pane ----
    super::store::flush();
    let file = d.read(cx, |ws, _| ws.store.file().to_owned());
    let (dir, vault) = (file.parent().map(Path::to_owned).unwrap_or_default(), d.read(cx, |ws, _| ws.vault.clone()));
    let mut store = super::store::LayoutStore::new(&dir, &vault);
    let saved = store.load();
    let level = saved.layout.as_ref().and_then(|l| l.panels.get(&id)).map(|p| Level::from_value(p.state.get(super::audio_host::STATE_KEY)));
    d.ok(
        "the pane's volume survives saving and reading the layout again",
        level == Some(Level::new(50, false)),
        format!("{level:?} in {}", file.display()),
    );
    // A closed tab reopened keeps it (its saved state comes back).
    d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    d.frames(300, cx).await;
    // Something may still hold the closed view (this check does): its page
    // is gone, so the Audio panel doesn't list it.
    let closed_owner = browser.entity_id();
    let lingering: Vec<String> =
        cx.update(|cx| audio::sources(cx)).into_iter().filter(|s| s.owner == Some(closed_owner)).map(|s| s.title).collect();
    d.ok("a closed tab drops out of the Audio panel", lingering.is_empty(), format!("{lingering:?}"));
    d.act(cx, |ws, window, cx| ws.reopen_closed(0, window, cx));
    d.frames(400, cx).await;
    let reopened = d.read(cx, |ws, _| ws.active_pane());
    let reopened_level = match &reopened {
        Some(pane) => {
            let pane = PaneKey::Pane(pane.clone());
            cx.update(|cx| audio::pane_level(&pane, cx))
        }
        None => Level::default(),
    };
    d.ok("a closed tab reopened keeps its volume", reopened_level == Level::new(50, false), format!("{reopened:?} {reopened_level:?}"));
    let id = reopened.unwrap_or(id);
    let pane = Target::Pane(PaneKey::Pane(id.clone()));
    let Some(browser) = d.read(cx, |ws, _| ws.browser_for_test(&id)) else {
        d.ok("the reopened page", false, "none");
        return;
    };
    d.until(15000, cx, |cx| cx.update(|cx| browser.read(cx).has_loaded_page())).await;
    d.frames(400, cx).await;
    let state = cx.update(|cx| browser.read(cx).page_state());
    let restored = levels(&d, &browser, cx).await;
    d.ok(
        "the reopened page starts at its pane's volume",
        restored.media.first().is_some_and(|m| near(m.0, 0.5) && near(m.1, 0.25)),
        format!("{restored:?}"),
    );

    // ---- keys ----
    let level_of = |target: &Target, cx: &mut AsyncApp| cx.update(|cx| audio::level(target, cx));
    let page_focus = cx.update(|cx| browser.read(cx).page_focus_for_test());
    d.with_window(cx, |window, cx| window.focus(&page_focus, cx));
    d.frames(200, cx).await;
    // Regular mode: ⌃M, Firefox's Mute Tab.
    d.key(46, "m", CTRL);
    settle(&d, cx).await;
    let muted = level_of(&pane, cx);
    let said = message(&d, cx);
    d.ok(
        "regular mode: ⌃M on a page mutes its pane, and says so",
        muted.muted && said.as_deref() == Some("Muted"),
        format!("{muted:?} {said:?}"),
    );
    d.key(46, "m", CTRL);
    settle(&d, cx).await;
    d.ok("⌃M again unmutes it", !level_of(&pane, cx).muted, format!("{:?}", level_of(&pane, cx)));

    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    d.frames(300, cx).await;
    d.with_window(cx, |window, cx| window.focus(&page_focus, cx));
    d.frames(200, cx).await;
    let typed = |d: &Driver, text: &str| d.type_text(text);
    typed(&d, ")");
    settle(&d, cx).await;
    let up = (level_of(&pane, cx), message(&d, cx));
    typed(&d, "(");
    typed(&d, "(");
    settle(&d, cx).await;
    let down = (level_of(&pane, cx), message(&d, cx));
    d.ok(
        "Vim mode: `)` and `(` on a page step its pane's volume by 10%, saying it",
        up.0.volume == 60 && up.1.as_deref() == Some("Volume 60%") && down.0.volume == 40 && down.1.as_deref() == Some("Volume 40%"),
        format!("{up:?} {down:?}"),
    );
    let page = levels(&d, &browser, cx).await;
    d.ok("the page follows the keys (40%)", page.media.first().is_some_and(|m| near(m.1, 0.2)), format!("{page:?}"));
    typed(&d, "M");
    settle(&d, cx).await;
    let m = (level_of(&pane, cx), message(&d, cx), state.lock().unwrap().audio.silenced);
    typed(&d, "M");
    settle(&d, cx).await;
    d.ok(
        "`M` mutes the pane (the tab is muted) and unmutes it",
        m.0.muted && m.1.as_deref() == Some("Muted") && m.2 && !level_of(&pane, cx).muted,
        format!("{m:?}"),
    );
    typed(&d, " uj");
    settle(&d, cx).await;
    let master_down = (level_of(&Target::Master, cx), message(&d, cx));
    typed(&d, " uk");
    settle(&d, cx).await;
    let master_up = level_of(&Target::Master, cx);
    typed(&d, " um");
    settle(&d, cx).await;
    let master_muted = (level_of(&Target::Master, cx), message(&d, cx), state.lock().unwrap().audio.silenced);
    typed(&d, " um");
    settle(&d, cx).await;
    d.ok(
        "`Space u j` `Space u k` step the master, `Space u m` mutes everything",
        master_down.0.volume == 90
            && master_down.1.as_deref() == Some("Master volume 90%")
            && master_up.volume == 100
            && master_muted.0.muted
            && master_muted.1.as_deref() == Some("All audio muted")
            && master_muted.2
            && !level_of(&Target::Master, cx).muted,
        format!("{master_down:?} {master_up:?} {master_muted:?}"),
    );

    // ---- media mode (`Space v`) ----
    let sticky = |d: &Driver, cx: &mut AsyncApp| d.with_window(cx, |window, cx| crate::vim_layer::sticky_for_test(window, cx)).flatten();
    typed(&d, " v");
    settle(&d, cx).await;
    let entered = sticky(&d, cx);
    typed(&d, "k");
    typed(&d, "k");
    typed(&d, "j");
    settle(&d, cx).await;
    let stepped = (level_of(&pane, cx), message(&d, cx), sticky(&d, cx));
    d.shot("media-mode", None, cx).await;
    d.ok(
        "`Space v` opens media mode; `k` `k` `j` step the pane's volume (40 → 50) and the mode stays",
        entered == Some("media") && stepped.0.volume == 50 && stepped.1.as_deref() == Some("Volume 50%") && stepped.2 == Some("media"),
        format!("{entered:?} {stepped:?}"),
    );
    typed(&d, "l");
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Speed 1.25×")).await;
    typed(&d, "l");
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Speed 1.5×")).await;
    typed(&d, "h");
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Speed 1.25×")).await;
    let slower = (rate(&d, &browser, cx).await, message(&d, cx), sticky(&d, cx));
    typed(&d, "=");
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Normal speed")).await;
    let normal = (rate(&d, &browser, cx).await, message(&d, cx));
    d.ok(
        "media mode: `l` `l` `h` step the page's speed to 1.25×, `=` back to 1×, each said, the mode staying",
        slower.0.as_deref() == Some("1.25")
            && slower.1.as_deref() == Some("Speed 1.25×")
            && slower.2 == Some("media")
            && normal.0.as_deref() == Some("1")
            && normal.1.as_deref() == Some("Normal speed"),
        format!("{slower:?} {normal:?}"),
    );
    d.key(53, "\u{1b}", 0);
    settle(&d, cx).await;
    let left = sticky(&d, cx);
    typed(&d, "k");
    settle(&d, cx).await;
    d.ok(
        "Escape leaves media mode (a `k` after it is the page's again)",
        left.is_none() && level_of(&pane, cx).volume == 50,
        format!("{left:?} {:?}", level_of(&pane, cx)),
    );
    typed(&d, " v");
    settle(&d, cx).await;
    typed(&d, "m");
    settle(&d, cx).await;
    let muted_out = (level_of(&pane, cx), message(&d, cx), sticky(&d, cx));
    d.ok(
        "`m` in media mode mutes the pane and leaves the mode",
        muted_out.0.muted && muted_out.1.as_deref() == Some("Muted") && muted_out.2.is_none(),
        format!("{muted_out:?}"),
    );
    typed(&d, "M");
    settle(&d, cx).await;
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
    d.frames(300, cx).await;

    // ---- playback speed in regular mode: ⌃. ⌃, ⌃/ ----
    d.with_window(cx, |window, cx| window.focus(&page_focus, cx));
    d.frames(200, cx).await;
    d.key(47, ".", CTRL);
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Speed 1.25×")).await;
    d.key(47, ".", CTRL);
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Speed 1.5×")).await;
    let faster = (rate(&d, &browser, cx).await, message(&d, cx));
    d.key(43, ",", CTRL);
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Speed 1.25×")).await;
    let slower = (rate(&d, &browser, cx).await, message(&d, cx));
    d.key(44, "/", CTRL);
    d.until(3000, cx, |cx| message(&d, cx).as_deref() == Some("Normal speed")).await;
    let reset = (rate(&d, &browser, cx).await, message(&d, cx));
    d.ok(
        "regular mode: ⌃. ⌃. make the page's player 1.5×, ⌃, 1.25×, ⌃/ 1×, each said",
        faster.0.as_deref() == Some("1.5")
            && slower.0.as_deref() == Some("1.25")
            && reset.0.as_deref() == Some("1")
            && reset.1.as_deref() == Some("Normal speed"),
        format!("{faster:?} {slower:?} {reset:?}"),
    );
    cx.update(|cx| audio::set_volume(&pane, 100, true, cx));
    d.frames(200, cx).await;

    log::info!("audio: {} passed, {} failed {:?}", d.passed, d.failed.len(), d.failed);
}
