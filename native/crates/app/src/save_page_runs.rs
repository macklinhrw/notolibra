//! Save page over a list of addresses in the real engine, hidden
//! (`NOTOLIBRA_SAVE_PAGES=<file>` with `NOTOLIBRA_CAPTURE`; native/README.md,
//! Saving web pages): each line of the file is an address, optionally
//! followed by a tab and how many seconds to let the page settle (default
//! 6). Each page is loaded, given that long with frames drawn, then read
//! exactly as Save page reads it; its note goes beside the capture path as
//! `<n> <title>.md` (and the HTML it was made from as `<n>.html`), and a line
//! per page is logged (`save pages:`). Nothing
//! is written to a vault. Use it to judge extraction on real pages,
//! including signed-in ones with a copied profile
//! (`NOTOLIBRA_ENGINE_PROFILE_DIR`).

use crate::browser_pane::BrowserPane;
use gpui_kit::*;
use std::path::Path;
use std::time::{Duration, Instant};

pub async fn run(browser: Entity<BrowserPane>, list: &Path, out: &Path, frame: impl Fn(), cx: &mut AsyncApp) {
    let lines = std::fs::read_to_string(list).unwrap_or_default();
    let executor = cx.background_executor().clone();
    for (n, line) in lines.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).enumerate() {
        let (url, settle) = line.split_once('\t').map_or((line, 6.), |(url, s)| (url.trim(), s.trim().parse().unwrap_or(6.)));
        cx.update(|cx| browser.read(cx).navigate(url));
        let started = Instant::now();
        // The load, then the settling time, drawing frames throughout so
        // the page lays out and animates as it would on screen.
        while started.elapsed() < Duration::from_secs_f64(30. + settle) {
            executor.timer(Duration::from_millis(50)).await;
            frame();
            let loaded = cx.update(|cx| browser.read(cx).has_loaded_page());
            if loaded && started.elapsed() > Duration::from_millis(800) {
                break;
            }
        }
        let settled = Instant::now();
        while settled.elapsed() < Duration::from_secs_f64(settle) {
            executor.timer(Duration::from_millis(50)).await;
            frame();
        }
        // `NOTOLIBRA_SAVE_PAGES_SCRIPT=<file>`: run that script instead (to
        // study a page's DOM) and keep its answer as `<n>.json`.
        if let Some(script) = std::env::var_os("NOTOLIBRA_SAVE_PAGES_SCRIPT").and_then(|p| std::fs::read_to_string(p).ok()) {
            let answer = cx.update(|cx| browser.read(cx).evaluate(&script, Duration::from_secs(20), cx)).await;
            let _ = std::fs::write(out.join(format!("{:02}.json", n + 1)), answer.unwrap_or_else(|e| e));
            log::info!("save pages: {} {url}: script answered", n + 1);
            continue;
        }
        let read = Instant::now();
        let answer = cx.update(|cx| browser.read(cx).evaluate(crate::save_page::script(), Duration::from_secs(20), cx)).await;
        let page_ms = read.elapsed().as_secs_f64() * 1000.;
        let shown = cx.update(|cx| browser.read(cx).page.lock().unwrap().url.clone());
        match answer.and_then(|json| crate::save_page::parse_answer(&json)) {
            Ok(extracted) => {
                let note = web_note::make_note(&extracted, &shown);
                let name = format!("{:02} {}.md", n + 1, note.title.chars().take(80).collect::<String>().replace('/', "-"));
                let _ = std::fs::write(out.join(&name), &note.text);
                let _ = std::fs::write(out.join(format!("{:02}.html", n + 1)), &extracted.content);
                log::info!(
                    "save pages: {} {url}: {} ({} words, {} chars), page {page_ms:.0} ms (script {:.0} ms) -> {name}",
                    n + 1,
                    extracted.method,
                    note.words,
                    note.text.len(),
                    extracted.parse_time
                );
            }
            Err(error) => log::error!("save pages: {} {url}: {error}", n + 1),
        }
    }
    log::info!("save pages: done");
}
