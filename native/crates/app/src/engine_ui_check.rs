//! `NOTOLIBRA_ENGINE_UI_TEST=1`: the browser engine's interface surfaces,
//! raised by local test pages and answered through gpui, in a hidden window
//! (docs/research/browser-engine/plan.md, Phase 1's `NOTOLIBRA_ENGINE_UI_TEST`).
//!
//! Run it with `NOTOLIBRA_DOWNLOAD_DIR` a scratch folder and
//! `NOTOLIBRA_TEST_FILE_CHOOSER` a scratch file to "choose".
//! Clicks and keys are real AppKit events posted to the window, so dialogs
//! and menus are answered through gpui's own input handling. Logs
//! `engine-ui: PASS`/`FAIL` lines and a summary; pictures go beside the
//! `NOTOLIBRA_CAPTURE` path.

use crate::browser_pane::BrowserPane;
use crate::capture::mac;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::path::Path;
use std::time::{Duration, Instant};

struct Check {
    passed: Vec<String>,
    failed: Vec<String>,
}

impl Check {
    fn expect(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            log::info!("engine-ui: PASS {name}: {detail}");
            self.passed.push(name.to_owned());
        } else {
            log::error!("engine-ui: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

/// A 1x1 red PNG, the favicon page's icon.
pub(crate) const ICON_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63,
    0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

const DOWNLOAD_BODY: &str = "notolibra download check\n";

fn page(path: &str) -> (&'static str, String, Vec<(&'static str, String)>) {
    let html = |body: &str| format!("<!doctype html><meta charset=utf-8><style>body{{margin:0;font:18px sans-serif}}</style>{body}");
    match path {
        "/link" => (
            "200 OK",
            html(
                "<title>link</title><a id=a href=/target style='position:absolute;left:40px;top:40px;width:240px;height:80px;display:block;background:#ddf'>a link</a>",
            ),
            vec![],
        ),
        "/select" => (
            "200 OK",
            html(
                "<title>select</title><select id=s style='position:absolute;left:40px;top:40px;width:200px;height:36px;font-size:18px' onchange=\"document.title='select:'+this.value\"><option>alpha<option>beta<optgroup label=more><option>gamma</optgroup></select><p style='position:absolute;top:200px;left:40px'>Right-click anywhere</p>",
            ),
            vec![],
        ),
        "/auth" => {
            ("401 Unauthorized", html("<title>needs sign-in</title>"), vec![("WWW-Authenticate", "Basic realm=\"Notolibra check\"".into())])
        }
        "/file" => (
            "200 OK",
            html(
                "<title>file</title><input id=f type=file style='position:absolute;left:40px;top:40px;width:300px;height:40px' onchange=\"document.title='file:'+this.files[0].name+':'+this.files[0].size\">",
            ),
            vec![],
        ),
        "/download" => (
            "200 OK",
            html(
                "<title>download</title><a href=/data.txt download style='position:absolute;left:40px;top:40px;width:240px;height:60px;display:block;background:#dfd'>download</a>",
            ),
            vec![],
        ),
        "/data.txt" => (
            "200 OK",
            DOWNLOAD_BODY.into(),
            vec![("Content-Type", "text/plain".into()), ("Content-Disposition", "attachment; filename=\"check data.txt\"".into())],
        ),
        "/popup" => (
            "200 OK",
            html(
                "<title>popup</title><button style='position:absolute;left:40px;top:40px;width:240px;height:60px' onclick=\"window.open('/opened','_blank')\">open</button>",
            ),
            vec![],
        ),
        // Reports, once it's surely adopted, that it knows its opener.
        "/opened" => (
            "200 OK",
            html("<title>opened</title><script>setTimeout(() => document.title = 'opened:' + !!window.opener, 500)</script>"),
            vec![],
        ),
        "/favicon" => ("200 OK", html("<title>favicon</title><link rel=icon href=/icon.png><p>icon</p>"), vec![]),
        "/icon.png" => ("200 OK", String::new(), vec![("Content-Type", "image/png".into())]),
        // A looping tone (made in the page) and a silent frame from another
        // site: the ribbon's Audio panel (`audio`).
        "/audio" => (
            "200 OK",
            html(
                "<title>audio</title><script>\
            const rate = 8000, n = rate; const b = new ArrayBuffer(44 + n * 2), d = new DataView(b); const w = (o, t) => [...t].forEach((c, i) => d.setUint8(o + i, c.charCodeAt(0)));\
            w(0, 'RIFF'); d.setUint32(4, 36 + n * 2, true); w(8, 'WAVEfmt '); d.setUint32(16, 16, true); d.setUint16(20, 1, true); d.setUint16(22, 1, true); d.setUint32(24, rate, true); d.setUint32(28, rate * 2, true); d.setUint16(32, 2, true); d.setUint16(34, 16, true); w(36, 'data'); d.setUint32(40, n * 2, true);\
            for (let i = 0; i < n; i++) d.setInt16(44 + i * 2, Math.sin(i / rate * 2 * Math.PI * 440) * 16, true);\
            const a = document.createElement('audio'); a.loop = true; a.src = URL.createObjectURL(new Blob([b], { type: 'audio/wav' })); document.documentElement.appendChild(a);\
            a.play().then(() => document.title = 'audio:playing', e => document.title = 'audio:' + e.name);\
            document.write('<iframe src=\"http://localhost:' + location.port + '/inner\"></iframe>');</script>",
            ),
            vec![],
        ),
        // The audio check's page (`workspace::audio_check`): a looping tone
        // in an `<audio controls>` (a player, so it is listed paused too)
        // at the page's own volume 0.5, and a Web Audio oscillator, both
        // made in the page; `play()` and the context may wait for a gesture.
        "/volume" => (
            "200 OK",
            html(
                "<title>volume</title><p>volume</p><script>\
            const rate = 8000, n = rate; const b = new ArrayBuffer(44 + n * 2), d = new DataView(b); const w = (o, t) => [...t].forEach((c, i) => d.setUint8(o + i, c.charCodeAt(0)));\
            w(0, 'RIFF'); d.setUint32(4, 36 + n * 2, true); w(8, 'WAVEfmt '); d.setUint32(16, 16, true); d.setUint16(20, 1, true); d.setUint16(22, 1, true); d.setUint32(24, rate, true); d.setUint32(28, rate * 2, true); d.setUint16(32, 2, true); d.setUint16(34, 16, true); w(36, 'data'); d.setUint32(40, n * 2, true);\
            for (let i = 0; i < n; i++) d.setInt16(44 + i * 2, Math.sin(i / rate * 2 * Math.PI * 440) * 16, true);\
            const src = URL.createObjectURL(new Blob([b], { type: 'audio/wav' }));\
            const a = document.createElement('audio'); a.loop = true; a.controls = true; a.style.width = '300px'; a.src = src; document.body.appendChild(a); a.volume = 0.5;\
            const ctx = new AudioContext(); const o = ctx.createOscillator(), g = ctx.createGain(); g.gain.value = 0.0005; o.connect(g); g.connect(ctx.destination); o.start();\
            window.__page = { a, ctx, more() { const m = new Audio(); m.src = src; m.loop = true; m.volume = 0.8; document.body.appendChild(m); m.play().catch(() => {}); return m; } };\
            a.play().then(() => document.title = 'volume:playing', e => document.title = 'volume:' + e.name);</script>",
            ),
            vec![],
        ),
        "/find" => ("200 OK", html("<title>find</title><p>apple banana apple cherry apple</p>"), vec![]),
        "/tab" => (
            "200 OK",
            html(
                "<title>tab</title><input id=a onfocus=\"document.title='tab:a'\" style='position:absolute;left:40px;top:40px;width:200px;height:36px'><input id=b onfocus=\"document.title='tab:b'\" style='position:absolute;left:40px;top:120px;width:200px;height:36px'>",
            ),
            vec![],
        ),
        // A page on 127.0.0.1 holding a frame from localhost, another site,
        // so it renders in another process (site isolation). The frame
        // posts what happens in it; the page shows it as its title.
        "/frame" => (
            "200 OK",
            html(
                "<title>frame</title><script>addEventListener('message', e => document.title = e.data); document.write('<iframe src=\"http://localhost:' + location.port + '/inner\" style=\"position:absolute;left:40px;top:40px;width:400px;height:300px;border:0;outline:1px solid #888\"></iframe>')</script>",
            ),
            vec![],
        ),
        "/inner" => (
            "200 OK",
            html(
                "<title>inner</title><style>body{height:1500px}</style>\
            <button style='position:absolute;left:0;top:0;width:200px;height:80px;cursor:pointer' onclick=\"parent.postMessage('frame-click:' + event.detail, '*')\">click</button>\
            <input id=i style='position:absolute;left:0;top:100px;width:200px;height:40px;font-size:20px' oninput=\"parent.postMessage('frame-value:' + this.value, '*')\">\
            <script>addEventListener('scroll', () => parent.postMessage('frame-scroll:' + (scrollY > 0), '*')); parent.postMessage('frame-ready', '*')</script>",
            ),
            vec![],
        ),
        // A range input over a cross-site frame (as a player's volume
        // slider lies over its extensions' frame).
        "/range" => (
            "200 OK",
            html(
                "<title>range</title><script>document.write('<iframe src=\"http://localhost:' + location.port + '/inner\" style=\"position:absolute;left:0;top:0;width:600px;height:200px;border:0\"></iframe>')</script>\
            <input id=r type=range min=0 max=100 value=50 style='position:absolute;left:40px;top:40px;width:400px;height:30px;margin:0' oninput=\"document.title = 'range:' + this.value\">",
            ),
            vec![],
        ),
        // Text, a link and a button; the page's drags and the click show
        // in its title.
        "/drag" => (
            "200 OK",
            html(
                "<title>drag</title><p id=t style='position:absolute;left:40px;top:40px;margin:0;font-size:24px'>select this text and drag it</p>\
            <a id=a href=/target style='position:absolute;left:40px;top:120px;width:200px;height:40px;display:block;background:#ddf'>a link</a>\
            <button id=b style='position:absolute;left:40px;top:200px;width:200px;height:50px'>after</button>\
            <script>const seen = []; const note = s => { seen.push(s); document.title = 'drag:' + seen.join(',') }; addEventListener('mousedown', e => note('down-' + (e.target.id || e.target.nodeName)));\
            addEventListener('dragstart', e => note('start-' + (e.target.id || e.target.nodeName))); addEventListener('dragend', e => note('end-' + e.dataTransfer.dropEffect));\
            a.onclick = e => e.preventDefault(); b.onclick = () => note('click')</script>",
            ),
            vec![],
        ),
        "/ime" => (
            "200 OK",
            html(
                "<title>ime</title><input id=i autofocus style='position:absolute;left:40px;top:40px;width:300px;height:40px;font-size:20px' oninput=\"document.title='value:'+this.value\">",
            ),
            vec![],
        ),
        _ => ("200 OK", html("<title>target</title><p>target page</p>"), vec![]),
    }
}

/// A page that reports what Cloudflare's challenge and its kind read of the
/// browser: client hints (script and `Sec-CH-UA*` headers), languages
/// (script and `Accept-Language`), the notification permission and the PDF
/// viewer and `window.chrome`, as `fingerprint:<JSON>` in its title. `request` is the page's
/// own request, whose headers it echoes.
fn fingerprint_page(request: &str) -> String {
    let header = |name: &str| {
        request
            .lines()
            .find_map(|line| {
                line.split_once(':').filter(|(key, _)| key.trim().eq_ignore_ascii_case(name)).map(|(_, value)| value.trim().to_owned())
            })
            .unwrap_or_default()
    };
    let headers = serde_json::json!({
        "ua": header("sec-ch-ua"),
        "mobile": header("sec-ch-ua-mobile"),
        "platform": header("sec-ch-ua-platform"),
        "languages": header("accept-language"),
    });
    format!(
        "<!doctype html><meta charset=utf-8><title>fingerprint</title><script>(async () => {{\
        const d = navigator.userAgentData; const high = d ? await d.getHighEntropyValues(['fullVersionList', 'platformVersion']) : {{}};\
        const query = await navigator.permissions.query({{ name: 'notifications' }}).then(p => p.state, e => 'error ' + e);\
        document.title = 'fingerprint:' + JSON.stringify({{ brands: d ? d.brands : [], full: high.fullVersionList || [], platformVersion: high.platformVersion || '',\
        languages: navigator.languages, notification: typeof Notification === 'undefined' ? 'none' : Notification.permission, query,\
        chrome: typeof window.chrome === 'object' && window.chrome !== null ? Object.keys(window.chrome).sort().join(',') + ':' + typeof chrome.loadTimes().requestTime + ':' + typeof chrome.csi().startE : 'none',\
        plugins: navigator.plugins.length, mimeTypes: navigator.mimeTypes.length, pdf: navigator.pdfViewerEnabled, headers: {headers} }});\
        }})()</script>"
    )
}

/// The fingerprint page's report (`fingerprint_page`), checked: everything
/// a challenge compares agrees, as in Chrome. Until October 19, 2026 none of
/// it did, and Cloudflare's challenge never cleared (README, Browsing).
fn check_fingerprint(check: &mut Check, report: &str) {
    let Ok(fp) = serde_json::from_str::<serde_json::Value>(report) else {
        check.expect("the fingerprint page reports", false, report);
        return;
    };
    let pairs = |key: &str| -> Vec<(String, String)> {
        fp[key]
            .as_array()
            .into_iter()
            .flatten()
            .map(|b| (b["brand"].as_str().unwrap_or("").to_owned(), b["version"].as_str().unwrap_or("").to_owned()))
            .collect()
    };
    let (brands, full) = (pairs("brands"), pairs("full"));
    let grease = |name: &str| name.starts_with("Not") && name.ends_with("Brand") && name.len() >= 11;
    let chromium = brands.iter().any(|(name, _)| name == "Chromium");
    check.expect(
        "client hints: Chromium and a GREASE brand, nothing else",
        brands.len() == 2 && chromium && brands.iter().any(|(name, _)| grease(name)),
        format!("{brands:?}"),
    );
    let names = |list: &[(String, String)]| list.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    let versions_agree = brands.len() == full.len()
        && brands
            .iter()
            .zip(&full)
            .all(|((_, major), (_, version))| version.split('.').next() == Some(major.as_str()) && version.split('.').count() == 4);
    check.expect("client hints: fullVersionList matches brands", names(&brands) == names(&full) && versions_agree, format!("{full:?}"));
    let platform_version = fp["platformVersion"].as_str().unwrap_or("");
    check.expect("client hints: a platform version", !platform_version.is_empty(), platform_version);
    // `"Chromium";v="156", "Not:A-Brand";v="8"`, in the script's order.
    let header = fp["headers"]["ua"].as_str().unwrap_or("");
    let from_header: Vec<(String, String)> = header
        .split(", ")
        .filter_map(|item| {
            let (name, version) = item.split_once(";v=")?;
            Some((name.trim_matches('"').to_owned(), version.trim_matches('"').to_owned()))
        })
        .collect();
    check.expect(
        "Sec-CH-UA headers match the script's brands",
        from_header == brands && fp["headers"]["mobile"] == "?0" && fp["headers"]["platform"] == "\"macOS\"",
        format!("{header} / {} / {}", fp["headers"]["mobile"], fp["headers"]["platform"]),
    );
    let languages: Vec<&str> = fp["languages"].as_array().into_iter().flatten().filter_map(|l| l.as_str()).collect();
    let accept = fp["headers"]["languages"].as_str().unwrap_or("");
    let accepted: Vec<&str> = accept.split(',').map(|l| l.split(';').next().unwrap_or("").trim()).collect();
    check.expect(
        "navigator.languages is the Accept-Language list",
        !languages.is_empty() && languages == accepted && accept.contains(";q="),
        format!("{languages:?} / {accept}"),
    );
    check.expect(
        "Notification.permission is \"default\" before a site asks",
        fp["notification"] == "default" && fp["query"] == "prompt",
        format!("{} / {}", fp["notification"], fp["query"]),
    );
    check.expect(
        "window.chrome: app, csi() and loadTimes(), as in Chrome",
        fp["chrome"] == "app,csi,loadTimes:number:number",
        &fp["chrome"],
    );
    check.expect(
        "the PDF viewer: navigator.plugins, mimeTypes and pdfViewerEnabled",
        fp["plugins"] == 5 && fp["mimeTypes"] == 2 && fp["pdf"] == true,
        format!("{} plugins, {} types, pdfViewerEnabled {}", fp["plugins"], fp["mimeTypes"], fp["pdf"]),
    );
}

/// Serves the test pages on a local port.
pub(crate) fn serve() -> Option<u16> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut request = [0u8; 8192];
                let n = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let target = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                // user:pw
                let signed_in = request.lines().any(|line| line.eq_ignore_ascii_case("authorization: basic dXNlcjpwdw=="));
                let (status, body, headers) = if target == "/auth" && signed_in {
                    ("200 OK", "<!doctype html><title>auth ok</title>".to_owned(), vec![])
                } else if target == "/fingerprint" {
                    ("200 OK", fingerprint_page(&request), vec![])
                } else {
                    page(&target)
                };
                let body: Vec<u8> = if target == "/icon.png" { ICON_PNG.to_vec() } else { body.into_bytes() };
                let mut head =
                    format!("HTTP/1.1 {status}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                if !headers.iter().any(|(name, _)| *name == "Content-Type") {
                    head.push_str("Content-Type: text/html\r\n");
                }
                for (name, value) in headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                head.push_str("\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    Some(port)
}

/// `NOTOLIBRA_ENGINE_UI_TEST=audio` (with `NOTOLIBRA_ENGINE_SWITCHES=autoplay-policy=no-user-gesture-required`; the tone is at about -69 dBFS, just over Chromium's audible threshold, since `mute-audio` makes every page silent to the engine):
/// the ribbon's Audio panel's controls on a page playing a tone. After
/// each, the page stays listed, in the state the control asked for.
async fn audio(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    // The ribbon's Audio button and its count, pictured after a second's count.
    let picture = |name: &str, cx: &mut AsyncApp| {
        if let Some(ns) = mac::ns_window_of(window, cx) {
            mac::draw_frame(ns);
            let file = path.with_file_name(format!("{}-{name}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
            let _ = mac::save_window_png(ns, &file);
            log::info!("engine-ui: saved {}", file.display());
        }
    };
    use crate::audio::Control;
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let mut check = Check { passed: Vec::new(), failed: Vec::new() };
    let Some(port) = serve() else { return };
    let state = cx.update(|cx| browser.read(cx).page_state());
    cx.update(|cx| browser.read(cx).navigate(&format!("http://127.0.0.1:{port}/audio")));
    let listed = |cx: &mut AsyncApp| {
        cx.update(|cx| crate::audio::sources(cx)).into_iter().map(|s| (s.key.clone(), s.playing, s.muted)).collect::<Vec<_>>()
    };
    let mut key = None;
    for i in 0..50 {
        timer(200).await;
        let now = listed(cx);
        log::info!("engine-ui: audio wait {i}: {now:?}");
        if let Some((k, ..)) = now.into_iter().next() {
            key = Some(k);
            break;
        }
    }
    let frames = || {
        let audio = state.lock().unwrap().audio.clone();
        format!("{:?} muted {} paused {}", audio.frames, audio.muted, audio.paused)
    };
    let title = state.lock().unwrap().title.clone();
    log::info!("engine-ui: audio page '{title}' {}", frames());
    check.expect("a playing page is listed", key.is_some(), frames());
    let Some(key) = key else { return };
    timer(1500).await;
    if let Some(ns) = mac::ns_window_of(window, cx) {
        mac::draw_frame(ns);
    }
    timer(500).await;
    picture("audio-playing", cx);
    for (control, playing, muted) in [
        (Control::Pause, false, false),
        (Control::Play, true, false),
        (Control::Mute(true), true, true),
        (Control::Mute(false), true, false),
    ] {
        cx.update(|cx| crate::audio::control(&key, control, cx));
        let mut seen = Vec::new();
        for _ in 0..10 {
            timer(150).await;
            seen.push(format!("{:?} {}", listed(cx), frames()));
        }
        log::info!("engine-ui: after {control:?}:\n  {}", seen.join("\n  "));
        if control == Control::Pause {
            picture("audio-paused", cx);
        }
        if control == Control::Mute(true) {
            // The page unmutes itself, as Twitch's player does: the tab stays muted.
            cx.update(|cx| {
                browser.read(cx).run_script("document.querySelectorAll('audio').forEach(a => { a.muted = false; a.volume = 1 })")
            });
            timer(600).await;
            let audible = cx.update(|cx| browser.read(cx).page_state().lock().unwrap().page.clone()).and_then(|h| h.audible());
            log::info!("engine-ui: page unmuted itself: {:?} audible {audible:?}", listed(cx));
        }
        let now = listed(cx);
        check.expect(
            &format!("{control:?} keeps the page listed"),
            seen.iter().all(|s| !s.starts_with("[]")) && now.len() == 1,
            seen.join(" | "),
        );
        check.expect(
            &format!("{control:?} shows its state"),
            now.first().is_some_and(|(_, p, m)| (*p, *m) == (playing, muted)),
            format!("{now:?}"),
        );
    }
    log::info!("engine-ui: audio {} passed, {} failed {:?}", check.passed.len(), check.failed.len(), check.failed);
}

/// `NOTOLIBRA_ENGINE_UI_TEST=twitch`: Twitch's front page plays its live
/// stream in the pane, muted: the video's time advances, frames decode and
/// no media error (stock Chromium builds have no H.264 or AAC: error #4000).
async fn twitch(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let state = cx.update(|cx| browser.read(cx).page_state());
    cx.update(|cx| browser.read(cx).navigate("https://www.twitch.tv/"));
    const PROBE: &str = "(() => { const v = [...document.querySelectorAll('video')].find(v => v.readyState > 0) || document.querySelector('video'); \
        if (!v) { document.title = 'twitch: no video'; return; } v.muted = true; if (v.paused) v.play().catch(() => {}); \
        const q = v.getVideoPlaybackQuality ? v.getVideoPlaybackQuality() : null; \
        document.title = 'twitch: time ' + v.currentTime.toFixed(1) + ' frames ' + (q ? q.totalVideoFrames : -1) + ' error ' + (v.error ? v.error.code : 0) + ' size ' + v.videoWidth + 'x' + v.videoHeight; })()";
    let started = Instant::now();
    let mut first: Option<(f64, i64)> = None;
    let mut last = String::new();
    while started.elapsed() < Duration::from_secs(45) {
        timer(2000).await;
        cx.update(|cx| browser.read(cx).run_script(PROBE));
        timer(300).await;
        last = state.lock().unwrap().title.clone();
        log::info!("engine-ui: {last}");
        let numbers: Vec<f64> = last.split_whitespace().filter_map(|w| w.parse().ok()).collect();
        if let [time, frames, ..] = numbers[..] {
            match first {
                None if time > 0. => first = Some((time, frames as i64)),
                Some((t0, _)) if time - t0 >= 10. => break,
                _ => {}
            }
        }
    }
    let numbers: Vec<f64> = last.split_whitespace().filter_map(|w| w.parse().ok()).collect();
    let played = match (first, &numbers[..]) {
        (Some((t0, f0)), [time, frames, error, ..]) => (time - t0, *frames as i64 - f0, *error as i64),
        _ => (0., 0, -1),
    };
    let ok = played.0 >= 10. && played.1 > 100 && played.2 == 0;
    if ok {
        log::info!("engine-ui: PASS Twitch plays: {:.1} s and {} frames in the pane, no media error ({last})", played.0, played.1);
    } else {
        log::error!("engine-ui: FAIL Twitch plays: {played:?} ({last})");
    }
    if let Some(ns) = mac::ns_window_of(window, cx) {
        mac::draw_frame(ns);
        let file = path.with_file_name(format!("{}-twitch.png", path.file_stem().unwrap_or_default().to_string_lossy()));
        let _ = mac::save_window_png(ns, &file);
    }
}

/// `NOTOLIBRA_ENGINE_UI_TEST=google` (contacts Google; not part of the
/// default run): Google's sign-in takes a made-up address and answers
/// "Couldn't find this account" instead of refusing the browser
/// (`/signin/rejected`, "This browser or app may not be secure"), as it did
/// until October 19, 2026 for want of `window.chrome`
/// (`browser_engine::CHROME_OBJECT_SCRIPT`). Run it with a scratch profile.
async fn google(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|w| w as usize)).ok().flatten() else {
        return;
    };
    let ns = ns as *mut objc2::runtime::AnyObject;
    let state = cx.update(|cx| browser.read(cx).page_state());
    let title = || state.lock().unwrap().title.clone();
    let url = || state.lock().unwrap().url.clone();
    let shot = |name: &str| {
        mac::draw_frame(ns);
        let file = path.with_file_name(format!("{}-google-{name}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
        let _ = mac::save_window_png(ns, &file);
    };
    cx.update(|cx| browser.read(cx).navigate("https://accounts.google.com/ServiceLogin?continue=https%3A%2F%2Fwww.youtube.com%2F"));
    // The address field's centre, once the page has drawn it.
    const FIELD: &str = "(() => { const e = document.querySelector('#identifierId, input[name=identifier], input[type=email]'); \
        const r = e && e.getBoundingClientRect(); document.title = r && r.width ? 'field:' + (r.x + r.width / 2) + ',' + (r.y + r.height / 2) : 'field:none'; })()";
    let started = Instant::now();
    let mut field = None;
    while field.is_none() && started.elapsed() < Duration::from_secs(20) {
        timer(500).await;
        mac::draw_frame(ns);
        cx.update(|cx| browser.read(cx).run_script(FIELD));
        timer(200).await;
        field = title().strip_prefix("field:").and_then(|xy| {
            let (x, y) = xy.split_once(',')?;
            Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))
        });
    }
    let Some((x, y)) = field else {
        shot("no-field");
        log::error!("engine-ui: FAIL Google's sign-in shows its address field ({})", title());
        return;
    };
    let origin = cx.update(|cx| browser.read(cx).page_origin()).unwrap_or((0., 0.));
    let (x, y) = ((origin.0 + x) as f64, (origin.1 + y) as f64);
    for kind in [mac::MouseKind::Moved, mac::MouseKind::Down, mac::MouseKind::Up] {
        mac::send_mouse(ns, kind, x, y);
        timer(80).await;
    }
    timer(300).await;
    // notolibra.probe3567@gmail.com, key by key.
    let keys: &[(u16, &str, usize)] = &[
        (45, "n", 0),
        (31, "o", 0),
        (17, "t", 0),
        (31, "o", 0),
        (37, "l", 0),
        (34, "i", 0),
        (11, "b", 0),
        (15, "r", 0),
        (0, "a", 0),
        (47, ".", 0),
        (35, "p", 0),
        (15, "r", 0),
        (31, "o", 0),
        (11, "b", 0),
        (14, "e", 0),
        (20, "3", 0),
        (23, "5", 0),
        (22, "6", 0),
        (26, "7", 0),
        (19, "@", 1 << 17),
        (5, "g", 0),
        (46, "m", 0),
        (0, "a", 0),
        (34, "i", 0),
        (37, "l", 0),
        (47, ".", 0),
        (8, "c", 0),
        (31, "o", 0),
        (46, "m", 0),
    ];
    for &(code, text, modifiers) in keys {
        mac::post_key_with(ns, code, text, modifiers);
        timer(60).await;
        mac::draw_frame(ns);
    }
    timer(400).await;
    mac::post_key_with(ns, 36, "\r", 0);
    const ERROR: &str = "(() => { document.title = 'error:' + [...document.querySelectorAll('[aria-live], [role=alert]')].map(e => e.textContent.trim()).filter(Boolean).join(' / '); })()";
    let started = Instant::now();
    let mut answer = String::new();
    while started.elapsed() < Duration::from_secs(15) {
        timer(500).await;
        mac::draw_frame(ns);
        if url().contains("/signin/rejected") {
            break;
        }
        cx.update(|cx| browser.read(cx).run_script(ERROR));
        timer(200).await;
        answer = title().trim_start_matches("error:").to_owned();
        if !answer.is_empty() || url().contains("/challenge/") {
            break;
        }
    }
    let page = url().split('?').next().unwrap_or_default().to_owned();
    shot("after");
    if page.contains("/signin/rejected") {
        log::error!("engine-ui: FAIL Google's sign-in accepts the browser: refused ({page})");
    } else if !answer.is_empty() || page.contains("/challenge/") {
        log::info!("engine-ui: PASS Google's sign-in accepts the browser: {answer} ({page})");
    } else {
        log::error!("engine-ui: FAIL Google's sign-in answered nothing ({page})");
    }
}

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    if std::env::var("NOTOLIBRA_ENGINE_UI_TEST").as_deref() == Ok("google") {
        google(browser, window, path, cx).await;
        return;
    }
    if std::env::var("NOTOLIBRA_ENGINE_UI_TEST").as_deref() == Ok("audio") {
        audio(browser, window, path, cx).await;
        return;
    }
    if std::env::var("NOTOLIBRA_ENGINE_UI_TEST").as_deref() == Ok("twitch") {
        twitch(browser, window, path, cx).await;
        return;
    }
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let mut check = Check { passed: Vec::new(), failed: Vec::new() };
    let Some(port) = serve() else {
        log::error!("engine-ui: cannot start the test server");
        return;
    };
    let base = format!("http://127.0.0.1:{port}");
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|w| w as usize)).ok().flatten() else {
        return;
    };
    let ns = ns as *mut objc2::runtime::AnyObject;
    let state = cx.update(|cx| browser.read(cx).page_state());
    let draw = || mac::draw_frame(ns);
    let picture = |name: &str| {
        mac::draw_frame(ns);
        let file = path.with_file_name(format!("{}-{name}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
        match mac::save_window_png(ns, &file) {
            Ok(()) => log::info!("engine-ui: saved {}", file.display()),
            Err(error) => log::error!("engine-ui: cannot save {}: {error:#}", file.display()),
        }
    };
    let title = || state.lock().unwrap().title.clone();

    // Waits up to `ms` for `done`, drawing as it goes.
    macro_rules! wait_for {
        ($ms:expr, $done:expr) => {{
            let started = Instant::now();
            loop {
                draw();
                if $done {
                    break true;
                }
                if started.elapsed() > Duration::from_millis($ms) {
                    break false;
                }
                timer(20).await;
            }
        }};
    }
    // Loads a test page and waits for its title.
    macro_rules! load {
        ($path:expr, $title:expr) => {{
            let url = format!("{base}{}", $path);
            cx.update(|cx| browser.read(cx).navigate(&url));
            let loaded = wait_for!(8000, title() == $title && !state.lock().unwrap().loading);
            // Chromium holds input for a new page until its first frame is
            // shown: wait for that before clicking.
            let _ = wait_for!(2000, state.lock().unwrap().painted);
            timer(250).await;
            loaded
        }};
    }
    // A point in the page, in window coordinates.
    let origin = cx.update(|cx| browser.read(cx).page_origin()).unwrap_or((0., 0.));
    let at = |x: f32, y: f32| ((origin.0 + x) as f64, (origin.1 + y) as f64);
    let click = |x: f32, y: f32| {
        let (x, y) = at(x, y);
        mac::send_mouse(ns, mac::MouseKind::Moved, x, y);
        mac::send_mouse(ns, mac::MouseKind::Down, x, y);
        mac::send_mouse(ns, mac::MouseKind::Up, x, y);
    };

    // 0. What a bot check reads of the browser agrees, as in Chrome (before
    // 5 grants this origin notifications).
    cx.update(|cx| browser.read(cx).navigate(&format!("{base}/fingerprint")));
    let reported = wait_for!(8000, title().starts_with("fingerprint:"));
    let report = title();
    log::info!("engine-ui: {report}");
    if reported {
        check_fingerprint(&mut check, report.trim_start_matches("fingerprint:"));
    } else {
        check.expect("the fingerprint page reports", false, report);
    }

    // 1. Cursors: a link's hand.
    load!("/link", "link");
    let (x, y) = at(120., 80.);
    mac::send_mouse(ns, mac::MouseKind::Moved, x, y);
    let hand = wait_for!(3000, state.lock().unwrap().cursor == Some(CursorStyle::PointingHand));
    check.expect("cursor over a link", hand, format!("{:?}", state.lock().unwrap().cursor));
    let (x, y) = at(120., 300.);
    mac::send_mouse(ns, mac::MouseKind::Moved, x, y);
    let arrow = wait_for!(3000, state.lock().unwrap().cursor == Some(CursorStyle::Arrow));
    check.expect("cursor off the link", arrow, format!("{:?}", state.lock().unwrap().cursor));

    // 2. <select> as data: a gpui menu, chosen with the keyboard.
    load!("/select", "select");
    click(100., 58.);
    let open = wait_for!(3000, cx.update(|cx| browser.read(cx).requests_for_test().1));
    check.expect("<select> opens a gpui menu", open, format!("{:?}", cx.update(|cx| browser.read(cx).requests_for_test())));
    if open {
        // Keys go to the menu once it has focus.
        let focused = wait_for!(
            2000,
            window
                .update(cx, |_, window, cx| browser
                    .read(cx)
                    .page_menu_for_test()
                    .is_some_and(|menu| menu.focus_handle(cx).is_focused(window)))
                .unwrap_or(false)
        );
        log::info!("engine-ui: <select> menu focused: {focused}");
        timer(200).await;
        picture("select");
        // A click on "beta", the menu's second row (rows are 26 points,
        // starting 4 below the select's bottom edge at 76), through gpui's
        // dispatch: synthetic AppKit clicks in the hidden window land on the
        // page's native surface, not gpui's overlay (README, Settings check).
        let (x, y) = at(100., 119.);
        let position = point(px(x as f32), px(y as f32));
        for input in [
            PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers: Modifiers::default() }),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers: Modifiers::default(), click_count: 1 }),
        ] {
            let _ = window.update(cx, |_, window, cx| {
                window.dispatch_event(input, cx);
            });
            draw();
            timer(50).await;
        }
        let chosen = wait_for!(3000, title().starts_with("select:"));
        if !chosen {
            log::info!("engine-ui: <select> not answered; menu still open: {:?}", cx.update(|cx| browser.read(cx).requests_for_test()));
        }
        check.expect("<select> answered from the menu", chosen && title() == "select:beta", title());
        // Clicked again while open, the select closes its menu and it stays
        // closed (`select_closed`; Macklin, October 27, 2026).
        click(100., 58.);
        let reopened = wait_for!(3000, cx.update(|cx| browser.read(cx).requests_for_test().1));
        timer(200).await;
        click(100., 58.);
        let mut seen = false;
        for _ in 0..40 {
            timer(25).await;
            draw();
            seen |= cx.update(|cx| browser.read(cx).requests_for_test().1);
        }
        let open_now = cx.update(|cx| browser.read(cx).requests_for_test().1);
        check.expect(
            "<select> clicked again closes its menu, without opening it again",
            reopened && !open_now,
            format!("opened {reopened}, seen open after {seen}, open at the end {open_now}"),
        );
        if open_now {
            mac::post_key_with(ns, 53, "\u{1b}", 0);
            timer(200).await;
        }
    }

    // 3. The context menu: data, drawn by gpui; Escape declines it.
    if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
        let input = |kind| crate::browser_engine::MouseInput {
            kind,
            x: 300.,
            y: 300.,
            button: MouseButton::Right,
            pressed: None,
            click_count: 1,
            modifiers: Modifiers::default(),
        };
        page.send_mouse(&input(crate::browser_engine::MouseKind::Down));
        page.send_mouse(&input(crate::browser_engine::MouseKind::Up));
    }
    let open = wait_for!(3000, cx.update(|cx| browser.read(cx).requests_for_test().1));
    check.expect("context menu drawn by gpui", open, format!("{:?}", cx.update(|cx| browser.read(cx).requests_for_test())));
    if open {
        timer(200).await;
        picture("context-menu");
        mac::post_key_with(ns, 53, "\u{1b}", 0);
        let closed = wait_for!(2000, !cx.update(|cx| browser.read(cx).requests_for_test().1));
        check.expect("Escape closes the context menu", closed, "");
    }

    // 3b. The toolbar's ⋯ menu draws over the page (gpui's overlays are
    // above the page's surface), and Escape closes it. Until October 18,
    // 2026 the menu carried "Test page alert" and "This menu draws over the
    // page" for checking these by hand; the alert is 4b.
    match cx.update(|cx| (browser.read(cx).more_button_for_test(), browser.read(cx).page_bounds_for_test())) {
        (Some(more), Some(page)) => {
            let viewport = window.update(cx, |_, window, _| window.viewport_size()).unwrap_or_default();
            // Under the menu's first row, over the page.
            let probe = point(more.right() - px(60.), more.bottom() + px(30.));
            let sample = || {
                let (pixels, width, height) = crate::edges_check::window_pixels(ns)?;
                let scale = width as f32 / f32::from(viewport.width);
                let (x, y) =
                    (((f32::from(probe.x) * scale) as usize).min(width - 1), ((f32::from(probe.y) * scale) as usize).min(height - 1));
                let i = (y * width + x) * 4;
                Some([pixels[i], pixels[i + 1], pixels[i + 2]])
            };
            draw();
            let before = sample();
            let center = more.center();
            mac::send_mouse(ns, mac::MouseKind::Moved, f64::from(f32::from(center.x)), f64::from(f32::from(center.y)));
            mac::send_mouse(ns, mac::MouseKind::Down, f64::from(f32::from(center.x)), f64::from(f32::from(center.y)));
            mac::send_mouse(ns, mac::MouseKind::Up, f64::from(f32::from(center.x)), f64::from(f32::from(center.y)));
            let shown = wait_for!(2000, {
                timer(30).await;
                sample() != before
            });
            picture("more-menu");
            check.expect(
                "the toolbar's ⋯ menu draws over the page",
                page.contains(&probe) && shown,
                format!("at {probe:?} (page {page:?}): {before:?} -> {:?}", sample()),
            );
            // The menu takes focus as it first draws.
            for _ in 0..10 {
                draw();
                timer(30).await;
            }
            mac::post_key_with(ns, 53, "\u{1b}", 0);
            let closed = wait_for!(2000, {
                timer(30).await;
                sample() == before
            });
            if !closed {
                picture("more-menu-escape");
            }
            check.expect("Escape closes the ⋯ menu", closed, format!("{:?}", sample()));
        }
        other => check.expect("the toolbar's ⋯ menu draws over the page", false, format!("not laid out: {other:?}")),
    }

    // 4. A JavaScript confirm, answered with Return through gpui's dialog
    // (not the dialog's handler: the Phase 0 caveat).
    cx.update(|cx| browser.read(cx).run_script("setTimeout(() => document.title = 'confirm:' + confirm('Proceed?'), 10)"));
    let shown = wait_for!(3000, cx.update(|cx| window.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false)));
    check.expect("confirm() drawn by gpui", shown, "");
    if shown {
        timer(200).await;
        picture("confirm");
        mac::post_key_with(ns, 36, "\r", 0);
        let answered = wait_for!(3000, title().starts_with("confirm:"));
        check.expect("confirm() answered through gpui", answered && title() == "confirm:true", title());
    }

    // 4b. A JavaScript alert, drawn by gpui and dismissed with Return.
    cx.update(|cx| {
        browser.read(cx).run_script("setTimeout(() => { alert('A page dialog, drawn by GPUI'); document.title = 'alert:done' }, 10)")
    });
    let shown = wait_for!(3000, cx.update(|cx| window.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false)));
    check.expect("alert() drawn by gpui", shown, "");
    if shown {
        timer(200).await;
        picture("alert");
        mac::post_key_with(ns, 36, "\r", 0);
        let answered = wait_for!(3000, title() == "alert:done");
        check.expect("alert() dismissed through gpui", answered, title());
    }

    // 5. A permission prompt: Allow.
    cx.update(|cx| browser.read(cx).run_script("Notification.requestPermission().then(r => document.title = 'permission:' + r)"));
    let shown = wait_for!(3000, cx.update(|cx| browser.read(cx).request_dialog_shown_for_test()));
    check.expect("permission prompt drawn by gpui", shown, "");
    if shown {
        timer(200).await;
        picture("permission");
        mac::post_key_with(ns, 36, "\r", 0);
        let answered = wait_for!(3000, title().starts_with("permission:"));
        check.expect("permission granted through gpui", answered && title() == "permission:granted", title());
    }

    // 6. HTTP sign-in: user name, Tab, password, Return.
    let url = format!("{base}/auth");
    cx.update(|cx| browser.read(cx).navigate(&url));
    let shown = wait_for!(5000, cx.update(|cx| browser.read(cx).request_dialog_shown_for_test()));
    check.expect("HTTP sign-in drawn by gpui", shown, "");
    if shown {
        timer(300).await;
        for (code, text) in [(32u16, "u"), (1, "s"), (14, "e"), (15, "r")] {
            mac::post_key_with(ns, code, text, 0);
        }
        mac::post_key_with(ns, 48, "\t", 0);
        for (code, text) in [(35u16, "p"), (13, "w")] {
            mac::post_key_with(ns, code, text, 0);
        }
        picture("auth");
        mac::post_key_with(ns, 36, "\r", 0);
        let signed_in = wait_for!(5000, title() == "auth ok");
        check.expect("signed in with the typed credentials", signed_in, title());
    }

    // 7. Files: <input type=file> answered by NOTOLIBRA_TEST_FILE_CHOOSER.
    load!("/file", "file");
    click(120., 60.);
    let chosen = wait_for!(4000, title().starts_with("file:"));
    let expected = std::env::var("NOTOLIBRA_TEST_FILE_CHOOSER").ok().and_then(|p| {
        let path = std::path::PathBuf::from(p);
        Some(format!("file:{}:{}", path.file_name()?.to_string_lossy(), std::fs::metadata(&path).ok()?.len()))
    });
    if !chosen {
        let dialog = cx.update(|cx| window.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false));
        log::info!(
            "engine-ui: file chooser not answered; pending {:?}, a dialog open: {dialog}",
            cx.update(|cx| browser.read(cx).requests_for_test())
        );
        picture("file-chooser-stuck");
    }
    check.expect("file chooser answered", chosen && Some(title()) == expected, format!("{} (expected {expected:?})", title()));

    // 8. Downloads: saved into the downloads folder.
    load!("/download", "download");
    click(120., 60.);
    let done = wait_for!(8000, state.lock().unwrap().downloads.iter().any(|d| d.state == crate::browser_engine::DownloadState::Complete));
    let saved = state.lock().unwrap().downloads.first().map(|d| d.path.clone());
    let content = saved.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
    check.expect("download saved", done && content.as_deref() == Some(DOWNLOAD_BODY), format!("{saved:?}: {content:?}"));

    // 9. New windows open as new tabs: the opener stays, and the engine's
    // page for it, adopted by another pane, keeps its opener.
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let _subscription = cx.update(|cx| {
        let opened = opened.clone();
        cx.subscribe(&browser, move |_, event: &crate::browser_pane::BrowserPaneEvent, _| {
            if let crate::browser_pane::BrowserPaneEvent::OpenTab(tab) = event {
                opened.borrow_mut().push(tab.clone());
            }
        })
    });
    load!("/popup", "popup");
    let workspace = crate::workspace::current();
    let opener = workspace.as_ref().and_then(|w| cx.update(|cx| w.read(cx).active_pane()));
    click(120., 60.);
    let asked = wait_for!(5000, !opened.borrow().is_empty());
    let tab = opened.borrow().first().cloned();
    check.expect(
        "window.open asks for a new tab, adopted; the opener stays",
        asked && tab.as_ref().is_some_and(|t| t.url.ends_with("/opened") && t.tab.is_some() && !t.background) && title() == "popup",
        format!("{tab:?}, opener {}", title()),
    );
    // The workspace opened it as a tab of its own, shown, with the engine's
    // page; closed again, the opener shows for the steps after.
    if let Some(workspace) = &workspace {
        let opened_pane = || cx.update(|cx| workspace.read(cx).recent_browser().filter(|b| *b != browser));
        let shown = wait_for!(3000, opened_pane().is_some());
        match opened_pane() {
            Some(pane) => {
                let adopted = cx.update(|cx| pane.read(cx).page_state());
                let knows = wait_for!(5000, adopted.lock().unwrap().title == "opened:true");
                check.expect("the new tab shows, adopted, and knows its opener", shown && knows, adopted.lock().unwrap().title.clone());
            }
            None => check.expect("the new tab shows, adopted, and knows its opener", false, "no new browser tab"),
        }
        let id = cx.update(|cx| workspace.read(cx).active_pane());
        if let Some(id) = id.filter(|id| Some(id) != opener.as_ref()) {
            let _ = window.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.close(&id, window, cx)));
        }
        let back = wait_for!(3000, cx.update(|cx| workspace.read(cx).active_pane()) == opener);
        timer(300).await;
        picture("new-tab-closed");
        let origin_back = cx.update(|cx| browser.read(cx).page_origin());
        check.expect("closing the new tab shows the opener again", back && origin_back == Some(origin), format!("{origin_back:?}"));
    }

    // 9b. The context menu's Open Link in New Tab: a tab behind this one
    // loads the link; this page stays shown.
    load!("/link", "link");
    let opener = workspace.as_ref().and_then(|w| cx.update(|cx| w.read(cx).active_pane()));
    opened.borrow_mut().clear();
    if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
        for kind in [crate::browser_engine::MouseKind::Down, crate::browser_engine::MouseKind::Up] {
            page.send_mouse(&crate::browser_engine::MouseInput {
                kind,
                x: 120.,
                y: 80.,
                button: MouseButton::Right,
                pressed: None,
                click_count: 1,
                modifiers: Modifiers::default(),
            });
        }
    }
    let menu = wait_for!(3000, cx.update(|cx| browser.read(cx).requests_for_test().1));
    let chosen = menu
        && cx.update(|cx| browser.update(cx, |pane, cx| pane.choose_page_menu_for_test(engine_sys::context::OPEN_LINK_IN_NEW_TAB, cx)));
    let asked = wait_for!(3000, !opened.borrow().is_empty());
    let tab = opened.borrow().first().cloned();
    let active = workspace.as_ref().and_then(|w| cx.update(|cx| w.read(cx).active_pane()));
    check.expect(
        "Open Link in New Tab opens a tab behind this one",
        chosen
            && asked
            && tab.as_ref().is_some_and(|t| t.url.ends_with("/target") && t.tab.is_none() && t.background)
            && title() == "link"
            && active == opener,
        format!("menu {menu}, {tab:?}, opener {}", title()),
    );
    if let Some(workspace) = &workspace {
        let pane = cx.update(|cx| workspace.read(cx).pane_showing_for_test(&format!("{base}/target")));
        check.expect("its tab is added, unshown", pane.is_some(), format!("{pane:?}"));
        if let Some(id) = pane {
            let _ = window.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.close(&id, window, cx)));
        }
        timer(300).await;
    }

    // 9c. ⌘-click and a middle click on a link: the engine's page for it,
    // adopted into a tab behind this one.
    for (name, button, platform) in [("⌘-click", MouseButton::Left, true), ("a middle click", MouseButton::Middle, false)] {
        load!("/link", "link");
        opened.borrow_mut().clear();
        if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
            for kind in [crate::browser_engine::MouseKind::Down, crate::browser_engine::MouseKind::Up] {
                page.send_mouse(&crate::browser_engine::MouseInput {
                    kind,
                    x: 120.,
                    y: 80.,
                    button,
                    pressed: None,
                    click_count: 1,
                    modifiers: Modifiers { platform, ..Modifiers::default() },
                });
            }
        }
        let asked = wait_for!(3000, !opened.borrow().is_empty());
        let tab = opened.borrow().first().cloned();
        let active = workspace.as_ref().and_then(|w| cx.update(|cx| w.read(cx).active_pane()));
        check.expect(
            &format!("{name} opens the link in a tab behind this one"),
            asked
                && tab.as_ref().is_some_and(|t| t.url.ends_with("/target") && t.tab.is_some() && t.background)
                && title() == "link"
                && active == opener,
            format!("{tab:?}, opener {}", title()),
        );
        if let Some(workspace) = &workspace {
            let pane = cx.update(|cx| workspace.read(cx).pane_showing_for_test(&format!("{base}/target")));
            if let Some(id) = pane {
                let _ = window.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.close(&id, window, cx)));
            }
            timer(300).await;
        }
    }

    // 10. The page's icon.
    load!("/favicon", "favicon");
    let icon = wait_for!(5000, state.lock().unwrap().favicon.is_some());
    check.expect("favicon arrives", icon, format!("{} bytes", state.lock().unwrap().favicon.as_ref().map_or(0, |f| f.len())));

    // 11. Input methods: compose にほん, commit 日本, then type "a" plainly.
    load!("/ime", "ime");
    click(120., 60.);
    let _ = window.update(cx, |_, window, cx| browser.read(cx).page_focus_for_test().focus(window, cx));
    let text_input = wait_for!(3000, state.lock().unwrap().text_input);
    check.expect("text field reports text input", text_input, "");
    cx.update(|cx| {
        browser
            .read(cx)
            .run_script("document.title = 'focus:' + document.hasFocus() + ':' + (document.activeElement && document.activeElement.id)")
    });
    let _ = wait_for!(2000, title().starts_with("focus:"));
    log::info!("engine-ui: before composing, {}", title());
    cx.update(|cx| browser.read(cx).run_script("document.title = 'ime'"));
    let _ = wait_for!(2000, title() == "ime");
    let _ = window.update(cx, |_, window, cx| {
        browser.update(cx, |pane, cx| {
            use gpui_kit::EntityInputHandler as _;
            pane.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
            pane.replace_and_mark_text_in_range(None, "にほ", Some(2..2), window, cx);
            pane.replace_and_mark_text_in_range(None, "にほん", Some(3..3), window, cx);
        })
    });
    let composing = wait_for!(3000, title() == "value:にほん");
    check.expect("composition shows in the field", composing, title());
    let _ = window.update(cx, |_, window, cx| {
        browser.update(cx, |pane, cx| {
            use gpui_kit::EntityInputHandler as _;
            pane.replace_text_in_range(None, "日本", window, cx);
        })
    });
    let committed = wait_for!(3000, title() == "value:日本");
    check.expect("input method commits 日本", committed, title());
    picture("ime");
    mac::post_key_with(ns, 0, "a", 0);
    let typed = wait_for!(3000, title() == "value:日本a");
    timer(300).await;
    check.expect("typing after the input method inserts once", typed && title() == "value:日本a", title());

    // 12b. A certificate error (a public self-signed test page): the warning
    // is drawn by gpui, and Return goes back to safety.
    cx.update(|cx| browser.read(cx).navigate("https://self-signed.badssl.com/"));
    let shown = wait_for!(10000, cx.update(|cx| browser.read(cx).request_dialog_shown_for_test()));
    check.expect("certificate warning drawn by gpui", shown, state.lock().unwrap().url.clone());
    if shown {
        timer(200).await;
        picture("certificate");
        mac::post_key_with(ns, 36, "\r", 0);
        let closed = wait_for!(3000, !cx.update(|cx| browser.read(cx).request_dialog_shown_for_test()));
        timer(1000).await;
        // badssl's page has a red background; the refused page is Chromium's error page.
        cx.update(|cx| browser.read(cx).run_script("document.title = 'cert:' + getComputedStyle(document.body).backgroundColor + ':' + document.body.innerText.slice(0, 40).replace(/\\s+/g, ' ')"));
        let _ = wait_for!(3000, title().starts_with("cert:"));
        check.expect(
            "back to safety refuses the page",
            closed && !title().contains("rgb(255, 0, 0)") && title().starts_with("cert:"),
            title(),
        );
    }

    // 11b. Find in page and zoom.
    load!("/find", "find");
    if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
        page.find("apple", true, false);
    }
    let found = wait_for!(3000, state.lock().unwrap().find.is_some_and(|(_, count)| count == 3));
    check.expect("find in page counts matches", found, format!("{:?}", state.lock().unwrap().find));
    if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
        page.find("apple", true, true);
    }
    let next = wait_for!(3000, state.lock().unwrap().find.is_some_and(|(ordinal, _)| ordinal == 2));
    check.expect("find next moves to the second match", next, format!("{:?}", state.lock().unwrap().find));
    cx.update(|cx| browser.read(cx).run_script("window.__width = innerWidth"));
    if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
        page.stop_finding();
        page.set_zoom(2.0);
    }
    timer(500).await;
    cx.update(|cx| browser.read(cx).run_script("document.title = 'zoom:' + (window.__width / innerWidth).toFixed(2)"));
    let zoomed = wait_for!(3000, title().starts_with("zoom:"));
    let factor = cx.update(|cx| browser.read(cx).page().map(|page| page.zoom()));
    check.expect(
        "zoom 200% halves the page's width in CSS pixels",
        zoomed && title() == "zoom:2.00" && factor.is_some_and(|f| (f - 2.0).abs() < 0.01),
        format!("{} (engine reports {factor:?})", title()),
    );
    if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
        page.set_zoom(1.0);
    }

    // 11c. Input into a frame from another site, rendered by another
    // process: pointer, cursor, keys and wheel reach it, routed by the
    // engine's hit testing as Chromium's own Mac view does. Until October
    // 18, 2026 every event went to the main frame's widget, so clicks in
    // cross-site frames (embedded players, sign-in and payment frames) did
    // nothing (native/README.md, Browser engine → Input).
    cx.update(|cx| browser.read(cx).navigate(&format!("{base}/frame")));
    let ready = wait_for!(8000, title() == "frame-ready");
    let _ = wait_for!(2000, state.lock().unwrap().painted);
    timer(500).await;
    check.expect("a cross-site frame loads", ready, title());
    let (x, y) = at(140., 80.);
    mac::send_mouse(ns, mac::MouseKind::Moved, x - 5., y - 5.);
    mac::send_mouse(ns, mac::MouseKind::Moved, x, y);
    let hand = wait_for!(3000, state.lock().unwrap().cursor == Some(CursorStyle::PointingHand));
    check.expect("cursor over a button in a cross-site frame", hand, format!("{:?}", state.lock().unwrap().cursor));
    click(140., 80.);
    let clicked = wait_for!(3000, title() == "frame-click:1");
    check.expect("a click reaches a cross-site frame", clicked, title());
    click(140., 160.);
    timer(300).await;
    for (code, text) in [(4u16, "h"), (34, "i")] {
        mac::post_key_with(ns, code, text, 0);
    }
    let typed = wait_for!(3000, title() == "frame-value:hi");
    check.expect("typing reaches a field in a cross-site frame", typed, title());
    if let Some(page) = cx.update(|cx| browser.read(cx).page()) {
        for _ in 0..5 {
            page.send_wheel(&crate::browser_engine::WheelInput {
                x: 240.,
                y: 300.,
                delta_x: 0.,
                delta_y: -60.,
                precise: false,
                phase: 0,
                momentum_phase: 0,
                modifiers: Modifiers::default(),
            });
            timer(30).await;
        }
    }
    let scrolled = wait_for!(3000, title() == "frame-scroll:true");
    check.expect("the wheel scrolls a cross-site frame", scrolled, title());
    picture("cross-site-frame");

    // Tab and Shift-Tab move between a page's fields, not the app's
    // controls (October 21, 2026: the window's own Tab took them).
    load!("/tab", "tab");
    click(140., 58.);
    let first = wait_for!(3000, title() == "tab:a");
    mac::post_key_with(ns, 48, "\t", 0);
    let next = wait_for!(3000, title() == "tab:b");
    mac::post_key_with(ns, 48, "\t", mac::SHIFT);
    let back = wait_for!(3000, title() == "tab:a");
    check.expect("Tab and Shift-Tab move between a page's fields", first && next && back, format!("{first} {next} {back}: {}", title()));

    // 11d. A range input dragged by its thumb, with real AppKit drags paced
    // as a mouse reports them (a player's volume slider, over its
    // extensions' cross-site frame).
    load!("/range", "range");
    timer(500).await;
    let value = || title().strip_prefix("range:").and_then(|v| v.parse::<i32>().ok());
    let mut ends = Vec::new();
    for (from, to, done) in [(240., 60., 10), (60., 400., 85)] {
        let (x0, y) = at(from, 55.);
        mac::send_mouse(ns, mac::MouseKind::Moved, x0, y);
        mac::send_mouse(ns, mac::MouseKind::Down, x0, y);
        for step in 1..=8 {
            timer(16).await;
            let (x, _) = at(from + (to - from) * step as f32 / 8., 55.);
            mac::send_mouse(ns, mac::MouseKind::Dragged, x, y);
        }
        timer(16).await;
        let (x1, _) = at(to, 55.);
        mac::send_mouse(ns, mac::MouseKind::Up, x1, y);
        let reached = wait_for!(2000, value().is_some_and(|v| if done < 50 { v <= done } else { v >= done }));
        ends.push((reached, title()));
    }
    let (low, after_low) = ends[0].clone();
    let (high, _) = ends[1].clone();
    check.expect("a range input follows a drag of its thumb", low && high, format!("{after_low}, then {}", title()));

    // 11e. A page's drags in the hidden window: selected text and a link,
    // pressed and moved, start the page's drag, but no system drag (the
    // window server would draw its image on the screen; the engine refuses
    // it: notolibra/engine/system_drag.h). The page sees each drag end as
    // cancelled, and takes a click after.
    load!("/drag", "drag");
    let watch = crate::capture::screen_guard::watch();
    cx.update(|cx| browser.read(cx).run_script("getSelection().selectAllChildren(t)"));
    timer(100).await;
    // Blink on macOS drags selected text only after a 150 ms hold.
    for (x, y, hold) in [(100., 55., 250), (120., 140., 16)] {
        let (x, y) = at(x, y);
        mac::send_mouse(ns, mac::MouseKind::Moved, x, y);
        mac::send_mouse(ns, mac::MouseKind::Down, x, y);
        timer(hold).await;
        for step in 1..=8 {
            timer(16).await;
            mac::send_mouse(ns, mac::MouseKind::Dragged, x + step as f64 * 10., y + step as f64 * 4.);
        }
        timer(16).await;
        mac::send_mouse(ns, mac::MouseKind::Up, x + 80., y + 32.);
        timer(300).await;
        draw();
    }
    let _ = wait_for!(2000, title().matches("end-").count() >= 2);
    let drags = title();
    click(140., 225.);
    let clicked = wait_for!(2000, title().ends_with(",click"));
    let shown = watch.finish(Duration::from_millis(300), cx).await;
    check.expect(
        "a page's drags start no system drag in a hidden window",
        shown.is_ok(),
        shown.err().unwrap_or_else(|| "nothing on screen".into()),
    );
    check.expect(
        "the page sees its drags start and end cancelled",
        drags == "drag:down-t,start-#text,end-none,down-a,start-a,end-none",
        &drags,
    );
    check.expect("the page takes a click after its refused drags", clicked, title());

    // 12. The sandbox: every helper process is Seatbelt-sandboxed.
    let helpers = std::process::Command::new("ps")
        .args(["-ax", "-o", "args="])
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let mine: Vec<&str> = helpers
        .lines()
        .filter(|line| {
            line.contains("Notolibra Engine Helper") && line.contains(&format!("{}", std::process::id()))
                || line.contains("Notolibra Engine Helper") && line.contains("--type=renderer")
        })
        .collect();
    let renderers: Vec<&&str> = mine.iter().filter(|line| line.contains("--type=renderer")).collect();
    let sandboxed = renderers.iter().all(|line| line.contains("--seatbelt-client"));
    check.expect(
        "renderers run sandboxed",
        !renderers.is_empty() && sandboxed,
        format!("{} renderers, all with --seatbelt-client: {sandboxed}", renderers.len()),
    );

    log::info!("engine-ui: {} passed, {} failed ({})", check.passed.len(), check.failed.len(), check.failed.join(", "));
}
