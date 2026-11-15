//! `NOTOLIBRA_WEBPDF_TEST=1`: PDFs, downloads and crashed pages in the
//! browser pane, in a hidden window (native/README.md, Browser engine →
//! PDFs, downloads and crashed pages).
//!
//! Run it with `NOTOLIBRA_DOWNLOAD_DIR` a scratch folder (downloads land
//! there), `NOTOLIBRA_VAULT` a scratch vault (Save to vault writes there)
//! and `NOTOLIBRA_ENGINE_SWITCHES=mute-audio`. A server of the run's own
//! serves generated PDFs and pages. Steps:
//! - a link to a PDF opens it in the pane's PDF view (both pages, the
//!   address in the toolbar, the file in the app's PDF cache, not in the
//!   downloads folder); back shows the page again, forward the PDF;
//! - in Vim mode, `+` and `-` zoom the PDF view right after the link's click;
//! - `Content-Disposition: inline` opens in the view under its own name;
//!   `attachment` downloads into the downloads folder and the page stays;
//! - another file (a zip) downloads into the downloads folder and the
//!   toolbar's downloads list has it;
//! - an `<iframe>` of a PDF shows the engine's card, saves nothing, and its
//!   Open PDF opens the PDF in the pane; `<embed>` and `<object>` of a PDF
//!   are reported;
//! - the PDF view's Download and Save to vault copy the PDF;
//! - the toolbar's Mark an area over the PDF marks a box on a page; it
//!   goes to the chat with its page, or to the clipboard linked to the page;
//! - `chrome://kill` shows the crashed page over the page; Reload (a click
//!   through gpui) brings the page back;
//! - closing the page's renderer, as unloading a tab does, shows no
//!   crashed page.
//!
//! Clicks are AppKit events sent to the window (`mac::send_mouse`) or gpui
//! dispatch; nothing goes through the window server. Logs `webpdf: PASS` /
//! `FAIL` lines and a summary; pictures go beside the `NOTOLIBRA_CAPTURE`
//! path.

use crate::browser_engine::DownloadState;
use crate::browser_pane::BrowserPane;
use crate::capture::mac;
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
            log::info!("webpdf: PASS {name}: {detail}");
            self.passed.push(name.to_owned());
        } else {
            log::error!("webpdf: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

/// A valid PDF with one page per text, in Helvetica.
pub fn make_pdf(pages: &[&str]) -> Vec<u8> {
    let mut objects: Vec<String> = Vec::new();
    let n = pages.len();
    // 1 catalog, 2 pages, 3 font, then a page and its contents per page.
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    for (i, text) in pages.iter().enumerate() {
        let escaped = text.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        let stream = format!("BT /F1 28 Tf 72 700 Td ({escaped}) Tj ET");
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
            5 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    out.into_bytes()
}

const ZIP_BODY: &[u8] = b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

fn page(path: &str) -> (&'static str, Vec<u8>, Vec<(&'static str, String)>) {
    let html = |body: &str| {
        format!("<!doctype html><meta charset=utf-8><style>body{{margin:0;font:18px sans-serif;background:#f4f0e6}}</style>{body}")
            .into_bytes()
    };
    let pdf = |name: &str| make_pdf(&[&format!("{name}, page one"), &format!("{name}, page two")]);
    let link = |title: &str, href: &str| {
        html(&format!(
            "<title>{title}</title><a id=a href={href} style='position:absolute;left:40px;top:40px;width:260px;height:80px;display:block;background:#ddf'>{href}</a>"
        ))
    };
    match path {
        "/start" => ("200 OK", link("start", "/doc.pdf"), vec![]),
        "/doc.pdf" => ("200 OK", pdf("Notolibra web PDF"), vec![("Content-Type", "application/pdf".into())]),
        "/inline" => (
            "200 OK",
            pdf("Inline PDF"),
            vec![("Content-Type", "application/pdf".into()), ("Content-Disposition", "inline; filename=\"Inline name.pdf\"".into())],
        ),
        "/attached" => (
            "200 OK",
            pdf("Attached PDF"),
            vec![("Content-Type", "application/pdf".into()), ("Content-Disposition", "attachment; filename=\"attached.pdf\"".into())],
        ),
        "/data.zip" => ("200 OK", ZIP_BODY.to_vec(), vec![("Content-Type", "application/zip".into())]),
        "/links" => (
            "200 OK",
            html(
                "<title>links</title>\
            <a id=inline href=/inline style='position:absolute;left:40px;top:40px;width:200px;height:60px;display:block;background:#ddf'>inline</a>\
            <a id=attached href=/attached style='position:absolute;left:40px;top:120px;width:200px;height:60px;display:block;background:#dfd'>attached</a>\
            <a id=zip href=/data.zip style='position:absolute;left:40px;top:200px;width:200px;height:60px;display:block;background:#fdd'>zip</a>",
            ),
            vec![],
        ),
        "/iframe" => (
            "200 OK",
            html(
                "<title>iframe</title><iframe id=f src=/doc.pdf style='position:absolute;left:40px;top:40px;width:420px;height:300px;border:1px solid #888'></iframe>",
            ),
            vec![],
        ),
        "/embed" => (
            "200 OK",
            html(
                "<title>embed</title>\
            <embed id=e src=/doc.pdf type=application/pdf style='position:absolute;left:40px;top:40px;width:300px;height:200px'>\
            <object id=o data=/doc.pdf type=application/pdf style='position:absolute;left:380px;top:40px;width:300px;height:200px'></object>\
            <object id=fb data=/doc.pdf type=application/pdf style='position:absolute;left:40px;top:300px;width:300px;height:100px'><a href=/doc.pdf>fallback link</a></object>",
            ),
            vec![],
        ),
        _ => ("404 Not Found", html("<title>missing</title>"), vec![]),
    }
}

fn serve() -> Option<u16> {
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
                let (status, body, headers) = page(target.split('#').next().unwrap_or("/"));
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

/// Files in `dir` (names), sorted.
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

pub async fn run(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let mut check = Check { passed: Vec::new(), failed: Vec::new() };
    let Some(port) = serve() else {
        log::error!("webpdf: cannot start the test server");
        return;
    };
    let base = format!("http://127.0.0.1:{port}");
    let downloads_dir = std::env::var_os("NOTOLIBRA_DOWNLOAD_DIR").map(std::path::PathBuf::from);
    let Some(downloads_dir) = downloads_dir else {
        log::error!("webpdf: set NOTOLIBRA_DOWNLOAD_DIR to a scratch folder");
        return;
    };
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|w| w as usize)).ok().flatten() else {
        return;
    };
    let ns = ns as *mut objc2::runtime::AnyObject;
    let state = cx.update(|cx| browser.read(cx).page_state());
    let draw = || mac::draw_frame(ns);
    let snap = |name: &str| {
        mac::draw_frame(ns);
        let file = path.with_file_name(format!("{}-{name}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
        match mac::save_window_png(ns, &file) {
            Ok(()) => log::info!("webpdf: saved {}", file.display()),
            Err(error) => log::error!("webpdf: cannot save {}: {error:#}", file.display()),
        }
    };
    // The window server's picture lags gpui's frame: draw a few first.
    macro_rules! picture {
        ($name:expr) => {{
            for _ in 0..4 {
                draw();
                timer(60).await;
            }
            snap($name);
        }};
    }
    let title = || state.lock().unwrap().title.clone();
    let url = || state.lock().unwrap().url.clone();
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
    // The PDF view's state: shown, ready, its page count and address.
    let pdf_view = |cx: &mut AsyncApp| -> Option<(bool, usize, Option<String>)> {
        cx.update(|cx| {
            let pdf = browser.read(cx).web_pdf_for_test()?;
            let pdf = pdf.read(cx);
            Some((pdf.is_ready(), pdf.page_count(), pdf.web_url().map(str::to_owned)))
        })
    };
    let covered = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).covered_for_test());
    macro_rules! load {
        ($path:expr, $title:expr) => {{
            let target = format!("{base}{}", $path);
            cx.update(|cx| browser.read(cx).navigate(&target));
            let loaded = wait_for!(8000, title() == $title && !state.lock().unwrap().loading && !covered(cx));
            let _ = wait_for!(2000, state.lock().unwrap().painted);
            timer(300).await;
            loaded
        }};
    }
    let origin = cx.update(|cx| browser.read(cx).page_origin()).unwrap_or((0., 0.));
    let click = |x: f32, y: f32| {
        let (x, y) = ((origin.0 + x) as f64, (origin.1 + y) as f64);
        mac::send_mouse(ns, mac::MouseKind::Moved, x, y);
        mac::send_mouse(ns, mac::MouseKind::Down, x, y);
        mac::send_mouse(ns, mac::MouseKind::Up, x, y);
    };
    let downloads_before = files_in(&downloads_dir);

    // 1. A link to a PDF opens it in the pane's PDF view.
    let loaded = load!("/start", "start");
    check.expect("start page", loaded, title());
    click(120., 80.);
    let shown = wait_for!(10000, pdf_view(cx).is_some_and(|(ready, pages, _)| ready && pages == 2));
    let pdf = state.lock().unwrap().pdf.clone();
    check.expect("a PDF link opens in the PDF view", shown && covered(cx), format!("{:?}; {pdf:?}", pdf_view(cx)));
    let doc_url = format!("{base}/doc.pdf");
    check.expect("the toolbar shows the PDF's address", url() == doc_url, url());
    check.expect("the tab is titled with the file", title() == "doc.pdf", title());
    let cached = pdf.as_ref().is_some_and(|pdf| {
        pdf.path.exists() && std::fs::read(&pdf.path).ok() == Some(page("/doc.pdf").1) && !pdf.path.starts_with(&downloads_dir)
    });
    check.expect(
        "the PDF is in the app's cache, not the downloads folder",
        cached && files_in(&downloads_dir) == downloads_before,
        format!("{:?}; downloads {:?}", pdf.as_ref().map(|p| p.path.clone()), files_in(&downloads_dir)),
    );
    let surface_hidden = cx.update(|cx| browser.read(cx).reveal_state_for_test());
    log::info!("webpdf: reveal state under the PDF view {surface_hidden:?}");
    timer(400).await;
    let _ = wait_for!(3000, cx.update(|cx| browser.read(cx).web_pdf_for_test().is_some_and(|pdf| pdf.read(cx).render_idle())));
    picture!("pdf-view");

    // 1b. Vim mode: zathura's `+` and `-` zoom the PDF view straight after
    // the link's click, as in a PDF opened from the vault.
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    let scale = |cx: &mut AsyncApp| cx.update(|cx| browser.read(cx).web_pdf_for_test().map(|pdf| pdf.read(cx).scale())).unwrap_or_default();
    let before = scale(cx);
    mac::post_key_with(ns as *mut _, 24, "+", 1 << 17);
    let zoomed_in = wait_for!(2000, scale(cx) > before + 1e-6);
    let after_in = scale(cx);
    mac::post_key_with(ns as *mut _, 27, "-", 0);
    let zoomed_out = wait_for!(2000, scale(cx) < after_in - 1e-6);
    check.expect("in Vim mode `+` and `-` zoom the PDF view", zoomed_in && zoomed_out, format!("{before} → {after_in} → {}", scale(cx)));
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));

    // 2. Back shows the page; forward the PDF again.
    let can_back = state.lock().unwrap().can_go_back;
    check.expect("back is possible from the PDF", can_back, can_back);
    cx.update(|cx| browser.read(cx).page().map(|page| page.go_back()));
    let back = wait_for!(8000, title() == "start" && !covered(cx));
    check.expect(
        "back returns to the page",
        back && state.lock().unwrap().pdf.is_none() && url() == format!("{base}/start"),
        format!("{} {} covered {}", title(), url(), covered(cx)),
    );
    let revealed = wait_for!(3000, cx.update(|cx| browser.read(cx).reveal_state_for_test().1));
    check.expect("the page's surface shows again", revealed, format!("{:?}", cx.update(|cx| browser.read(cx).reveal_state_for_test())));
    cx.update(|cx| browser.read(cx).page().map(|page| page.go_forward()));
    let forward = wait_for!(10000, pdf_view(cx).is_some_and(|(ready, pages, _)| ready && pages == 2) && url() == doc_url);
    check.expect("forward shows the PDF again", forward, format!("{:?} {}", pdf_view(cx), url()));

    // 3. The PDF view's Download and Save to vault.
    if let Some(view) = cx.update(|cx| browser.read(cx).web_pdf_for_test()) {
        let _ = view.update(cx, |_, cx| cx.emit(crate::pdf::PdfPaneEvent::Download));
        let downloaded = wait_for!(3000, downloads_dir.join("doc.pdf").exists());
        let listed = crate::browser_engine::downloads().iter().any(|d| d.file_name == "doc.pdf" && d.state == DownloadState::Complete);
        check.expect(
            "Download copies the PDF into the downloads folder",
            downloaded && listed && std::fs::read(downloads_dir.join("doc.pdf")).ok() == Some(page("/doc.pdf").1),
            format!("{:?}", files_in(&downloads_dir)),
        );
        if let Some(vault) = std::env::var_os("NOTOLIBRA_VAULT").map(std::path::PathBuf::from) {
            let _ = view.update(cx, |_, cx| cx.emit(crate::pdf::PdfPaneEvent::SaveToVault));
            let folder = crate::attachments::attachment_folder(&vault, "");
            let target = if folder.is_empty() { vault.join("doc.pdf") } else { vault.join(&folder).join("doc.pdf") };
            let saved = wait_for!(3000, target.exists());
            check.expect("Save to vault copies the PDF into the vault", saved, target.display());
        } else {
            log::info!("webpdf: no NOTOLIBRA_VAULT; Save to vault not checked");
        }
    }

    // 3b. The toolbar's Mark an area over the PDF (Macklin, October 31,
    // 2026: "the area select is not working on this page"): it starts the
    // PDF view's own area tool; a box dragged on a page goes to the chat
    // with its page, and Copy puts its picture on the clipboard.
    crate::app_clipboard::use_test_clipboard();
    let marks: std::rc::Rc<std::cell::RefCell<Vec<crate::browser_pane::MarkedArea>>> = Default::default();
    let _marks = cx.update(|cx| {
        let marks = marks.clone();
        cx.subscribe(&browser, move |_, event: &crate::browser_pane::BrowserPaneEvent, _| {
            if let crate::browser_pane::BrowserPaneEvent::MarkedArea(area) = event {
                marks.borrow_mut().push(area.clone());
            }
        })
    });
    if let Some(view) = cx.update(|cx| browser.read(cx).web_pdf_for_test()) {
        let _ = window.update(cx, |_, window, cx| browser.update(cx, |browser, cx| browser.toggle_annotation(window, cx)));
        let marking = cx.update(|cx| view.read(cx).marking_area() && browser.read(cx).annotating());
        check.expect("Mark an area over a PDF starts the PDF view's area tool", marking, marking);
        let start = cx.update(|cx| view.read(cx).page_point_for_test(0, 60., 60.));
        let drag = |start: Point<Pixels>| {
            let (x, y) = (f32::from(start.x) as f64 - 10., f32::from(start.y) as f64 - 12.);
            mac::send_mouse(ns, mac::MouseKind::Moved, x, y);
            mac::send_mouse(ns, mac::MouseKind::Down, x, y);
            for step in 1..=6 {
                mac::send_mouse(ns, mac::MouseKind::Dragged, x + 30. * step as f64, y + 8. * step as f64);
            }
            mac::send_mouse(ns, mac::MouseKind::Up, x + 180., y + 48.);
        };
        match start {
            Some(start) => drag(start),
            None => check.expect("the PDF's first page is laid out", false, "no layout"),
        }
        let marked = wait_for!(2000, cx.update(|cx| view.read(cx).marked_area().is_some()));
        picture!("pdf-mark-bar");
        let _ = view.update(cx, |_, cx| cx.emit(crate::pdf::PdfPaneEvent::MarkedArea { chat: true }));
        let sent = wait_for!(3000, !marks.borrow().is_empty());
        let mark = marks.borrow().first().cloned();
        let lit = cx.update(|cx| browser.read(cx).annotating());
        check.expect(
            "a box marked on the PDF goes to the chat as a picture with its page",
            marked
                && sent
                && !lit
                && mark.as_ref().is_some_and(|m| m.png.starts_with(b"\x89PNG") && m.pdf.as_ref().is_some_and(|p| p.page == 1)),
            format!("marked {marked} sent {sent} still marking {lit} {:?}", mark.map(|m| (m.png.len(), m.pdf))),
        );
        // Again, to the clipboard: pasted into a note it links to the page.
        let _ = window.update(cx, |_, window, cx| browser.update(cx, |browser, cx| browser.toggle_annotation(window, cx)));
        if let Some(start) = start {
            drag(start);
        }
        let marked = wait_for!(2000, cx.update(|cx| view.read(cx).marked_area().is_some()));
        let copies = crate::app_clipboard::test_copied().len();
        let _ = view.update(cx, |_, cx| cx.emit(crate::pdf::PdfPaneEvent::MarkedArea { chat: false }));
        let copied = wait_for!(3000, crate::app_clipboard::test_copied().len() > copies);
        let png = crate::app_clipboard::test_copied().last().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(image.bytes().to_vec()),
                _ => None,
            })
        });
        let origin = png.as_deref().and_then(crate::browser_pane::mark_source);
        check.expect(
            "Copy puts the PDF area's picture on the clipboard, linked to its page",
            marked && copied && origin.as_ref().is_some_and(|o| o.url == format!("{doc_url}#page=1") && o.title.contains("page 1")),
            format!("marked {marked} copied {copied} {origin:?}"),
        );
        let _ = view.update(cx, |pdf, cx| pdf.clear_marked_area(cx));
    }

    // 4. Content-Disposition: inline opens, attachment downloads, other files download.
    let loaded = load!("/links", "links");
    check.expect("links page", loaded, title());
    click(100., 70.);
    let inline = wait_for!(10000, pdf_view(cx).is_some_and(|(ready, _, _)| ready));
    let name = state.lock().unwrap().pdf.as_ref().map(|pdf| pdf.file_name.clone());
    check.expect(
        "Content-Disposition: inline opens in the PDF view under its name",
        inline && name.as_deref() == Some("Inline name.pdf") && title() == "Inline name.pdf",
        format!("{name:?} {}", title()),
    );
    cx.update(|cx| browser.read(cx).page().map(|page| page.go_back()));
    let back = wait_for!(8000, title() == "links" && !covered(cx));
    check.expect("back from the inline PDF", back, title());
    timer(300).await;
    click(100., 150.);
    let attached = wait_for!(
        8000,
        downloads_dir.join("attached.pdf").exists()
            && crate::browser_engine::downloads().iter().any(|d| d.file_name == "attached.pdf" && d.state == DownloadState::Complete)
    );
    timer(500).await;
    check.expect(
        "Content-Disposition: attachment downloads; the page stays",
        attached && title() == "links" && !covered(cx) && state.lock().unwrap().pdf.is_none(),
        format!("{:?}, {}", files_in(&downloads_dir), title()),
    );
    click(100., 230.);
    let zip = wait_for!(
        8000,
        downloads_dir.join("data.zip").exists()
            && crate::browser_engine::downloads().iter().any(|d| d.file_name == "data.zip" && d.state == DownloadState::Complete)
    );
    let zip_ok = std::fs::read(downloads_dir.join("data.zip")).ok().as_deref() == Some(ZIP_BODY);
    check.expect(
        "another file downloads into the downloads folder, listed",
        zip && zip_ok && title() == "links",
        format!("{:?}", crate::browser_engine::downloads().iter().map(|d| (d.file_name.clone(), d.state)).collect::<Vec<_>>()),
    );
    timer(300).await;
    picture!("downloads-button");
    let _ = cx.update(|cx| browser.update(cx, |browser, cx| browser.set_downloads_open_for_test(true, cx)));
    timer(300).await;
    picture!("downloads-list");
    let _ = cx.update(|cx| browser.update(cx, |browser, cx| browser.set_downloads_open_for_test(false, cx)));

    // 5. An <iframe> of a PDF: the engine's card; its Open PDF opens it here.
    let pdfs_before = state.lock().unwrap().pdf_files.len();
    let loaded = load!("/iframe", "iframe");
    timer(800).await;
    let frames = cx.update(|cx| browser.read(cx).page()).map(|page| page.frames()).unwrap_or_default();
    let frame = frames.iter().find(|frame| !frame.main && frame.url.ends_with("/doc.pdf")).cloned();
    let downloads_now = files_in(&downloads_dir);
    check.expect(
        "an <iframe> of a PDF shows the card, nothing saved or downloaded",
        loaded && frame.is_some() && state.lock().unwrap().pdf_files.len() == pdfs_before && !covered(cx),
        format!("{frames:?}; downloads {downloads_now:?}"),
    );
    picture!("iframe-card");
    if let (Some(frame), Some(page)) = (&frame, cx.update(|cx| browser.read(cx).page())) {
        state.lock().unwrap().test_reports.clear();
        page.run_script_in_frame(&frame.id, "(() => { const a = document.querySelector('a'); const r = a ? a.getBoundingClientRect() : null; console.log('\\u0001notolibra-test card ' + (r ? [r.left + r.width / 2, r.top + r.height / 2, a.textContent].join(',') : 'none')); })()");
        let reported = wait_for!(3000, state.lock().unwrap().test_reports.iter().any(|r| r.starts_with("card ")));
        let report = state.lock().unwrap().test_reports.iter().find(|r| r.starts_with("card ")).cloned().unwrap_or_default();
        let parts: Vec<&str> = report.trim_start_matches("card ").split(',').collect();
        check.expect("the card has Open PDF", reported && parts.get(2) == Some(&"Open PDF"), &report);
        if let (Some(x), Some(y)) = (parts.first().and_then(|v| v.parse::<f32>().ok()), parts.get(1).and_then(|v| v.parse::<f32>().ok())) {
            // The frame sits at 41, 41 (its border).
            click(41. + x, 41. + y);
            let opened = wait_for!(10000, pdf_view(cx).is_some_and(|(ready, _, _)| ready) && url() == doc_url);
            check.expect("the card's Open PDF opens the PDF in the pane", opened, format!("{} {:?}", url(), pdf_view(cx)));
            cx.update(|cx| browser.read(cx).page().map(|page| page.go_back()));
            let back = wait_for!(8000, title() == "iframe" && !covered(cx));
            check.expect("back to the page with the frame", back, title());
        }
    }

    // 6. <embed> and <object> of a PDF (reported).
    let loaded = load!("/embed", "embed");
    timer(1200).await;
    let frames = cx.update(|cx| browser.read(cx).page()).map(|page| page.frames()).unwrap_or_default();
    state.lock().unwrap().test_reports.clear();
    cx.update(|cx| browser.read(cx).run_script("(() => { const r = id => { const e = document.getElementById(id); if (!e) return id + ':gone'; const b = e.getBoundingClientRect(); return id + ':' + e.nodeName + ':' + Math.round(b.width) + 'x' + Math.round(b.height); }; console.log('\\u0001notolibra-test embed ' + ['e', 'o', 'fb'].map(r).join(' ') + ' iframes:' + document.querySelectorAll('iframe').length + ' script:' + typeof window.__notolibraPdfEmbeds + ' dark:' + typeof window.DarkReader); })()"));
    let _ = wait_for!(3000, state.lock().unwrap().test_reports.iter().any(|r| r.starts_with("embed ")));
    let report = state.lock().unwrap().test_reports.iter().find(|r| r.starts_with("embed ")).cloned().unwrap_or_default();
    let cards = frames.iter().filter(|frame| !frame.main && frame.url.ends_with("/doc.pdf")).count();
    let swapped = report.contains("e:IFRAME:300x200") && report.contains("o:IFRAME:300x200") && report.contains("fb:OBJECT");
    check.expect(
        "<embed> and <object> of a PDF show the card; an <object> with fallback content keeps it",
        loaded && swapped && cards == 2 && files_in(&downloads_dir) == downloads_now && !covered(cx),
        format!("{report}; {cards} card frames; {frames:?}"),
    );
    picture!("embed");

    // 7. A killed renderer shows the crashed page; Reload brings the page back.
    let loaded = load!("/start", "start");
    check.expect("start page again", loaded, title());
    cx.update(|cx| browser.read(cx).navigate("chrome://kill"));
    let crashed = wait_for!(8000, state.lock().unwrap().crashed.is_some() && covered(cx));
    check.expect("a killed renderer shows the crashed page", crashed, format!("{:?}", state.lock().unwrap().crashed));
    let hidden = !cx.update(|cx| browser.read(cx).reveal_state_for_test().1) || covered(cx);
    check.expect("the page's last frame is hidden", hidden, format!("{:?}", cx.update(|cx| browser.read(cx).reveal_state_for_test())));
    timer(300).await;
    picture!("crashed");
    let button = wait_for!(2000, cx.update(|cx| browser.read(cx).crash_reload_bounds_for_test()).is_some());
    if let (true, Some(bounds)) = (button, cx.update(|cx| browser.read(cx).crash_reload_bounds_for_test())) {
        let position = bounds.center();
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
            timer(30).await;
        }
        let recovered = wait_for!(10000, state.lock().unwrap().crashed.is_none() && !covered(cx) && title() == "start");
        let shown = wait_for!(3000, cx.update(|cx| browser.read(cx).reveal_state_for_test().1));
        let crashed_now = state.lock().unwrap().crashed;
        check.expect(
            "Reload brings the page back",
            recovered && shown,
            format!("crashed {crashed_now:?}, covered {}, {}", covered(cx), title()),
        );
        picture!("after-reload");
    } else {
        check.expect("Reload brings the page back", false, "no Reload button drawn");
    }

    // 8. Closing the renderer as unloading a tab does: no crashed page.
    cx.update(|cx| browser.update(cx, |browser, _| browser.close_page()));
    timer(1500).await;
    let quiet = state.lock().unwrap().crashed.is_none() && !covered(cx);
    check.expect("a discarded page doesn't show the crashed page", quiet, format!("{:?}", state.lock().unwrap().crashed));

    log::info!(
        "webpdf: {} passed, {} failed{}",
        check.passed.len(),
        check.failed.len(),
        if check.failed.is_empty() { String::new() } else { format!(" ({})", check.failed.join(", ")) }
    );
}
