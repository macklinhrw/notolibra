//! The document model: PDF.js's core (the Electron app's PDF.js 6.3.289,
//! vendored unmodified in `assets/pdfjs/pdf.worker.mjs`) running in
//! JavaScriptCore on macOS and QuickJS elsewhere (`super::js`), on a thread
//! of its own, driven by `assets/pdfjs/driver.js`.
//!
//! Pages are drawn by the platform's rasterizer (`super::engine`); this
//! thread answers what has to agree with the Electron app exactly: each
//! page's text items in PDF.js order (a source link's `selection=a,b,c,d`
//! counts them), page labels, the outline and link annotations with their
//! destinations resolved to pages. The same JavaScript runs on every
//! platform, so a Windows or Linux rasterizer plugs in under the same model.
//!
//! Requests carry a priority (the visible pages' text first, search last);
//! answers arrive as [`ModelEvent`]s on the pane's channel. Nothing here
//! blocks the UI thread, and the pane starts the model only once the first
//! page is drawn. The text of every page is extracted once per document by
//! `super::textindex`'s workers and cached on disk; this thread serves the
//! outline, links and labels, and visible pages' text until the index has
//! them.

use super::bytes::PdfBytes;
use super::js;
use futures::channel::mpsc::UnboundedSender;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// A text item (`TextItem`): one span of the Electron text layer.
#[derive(Clone, Debug)]
pub struct TextItem {
    pub text: String,
    /// The text's UTF-16 length (selection offsets count UTF-16 units).
    pub units: u32,
    /// `ltr` or `rtl`; PDF.js sets the span's `dir` from it.
    #[allow(dead_code)]
    pub dir: String,
    pub transform: [f64; 6],
    pub width: f64,
    pub height: f64,
    pub has_eol: bool,
    pub font: String,
}

/// A font's text-layer style (`styles[fontName]`).
#[derive(Clone, Debug, Deserialize)]
pub struct TextStyle {
    #[serde(rename = "fontFamily")]
    pub family: String,
    #[serde(default)]
    pub ascent: f64,
    #[serde(default)]
    pub descent: f64,
    #[serde(default)]
    pub vertical: bool,
}

/// One page's text content.
#[derive(Debug)]
pub struct PageText {
    pub view: [f64; 4],
    /// The page's `/Rotate` as PDF.js reads it (the rasterizer's is used).
    #[allow(dead_code)]
    pub rotate: i32,
    pub items: Vec<TextItem>,
    pub styles: HashMap<String, TextStyle>,
}

/// A resolved destination: the page, PDF.js's kind (`XYZ`, `Fit`, `FitH`…)
/// and its numeric arguments (`null` as `None`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Destination {
    pub page: u32,
    pub kind: Option<String>,
    #[serde(default)]
    pub args: Vec<Option<f64>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct OutlineItem {
    pub title: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    pub dest: Option<Destination>,
    /// Outline entries with a URL aren't followed (as in the Electron sidebar).
    #[allow(dead_code)]
    pub url: Option<String>,
    #[serde(default)]
    pub items: Vec<OutlineItem>,
}

/// A link annotation.
#[derive(Clone, Debug, Deserialize)]
pub struct Link {
    pub rect: [f64; 4],
    pub url: Option<String>,
    pub dest: Option<Destination>,
    pub action: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DocumentInfo {
    pub pages: usize,
    pub labels: Option<Vec<String>>,
    pub opened_ms: f64,
}

/// What the model thread reports.
pub enum ModelEvent {
    Opened(Result<DocumentInfo, String>),
    Text(usize, Result<Arc<PageText>, String>),
    Outline(Result<Arc<Vec<OutlineItem>>, String>),
    Links(usize, Arc<Vec<Link>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Request {
    Text(usize),
    Outline,
    Links(usize),
}

/// Request priorities: lower runs first.
pub mod priority {
    pub const VISIBLE: u8 = 0;
    pub const NEAR: u8 = 1;
    pub const SIDEBAR: u8 = 2;
    pub const SEARCH: u8 = 3;
}

#[derive(Default)]
struct Queue {
    jobs: Vec<(u8, u64, Request)>,
    sequence: u64,
    closed: bool,
}

/// The pane's handle on its model thread. Dropping it ends the thread
/// after its current job.
pub struct DocumentModel {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl Drop for DocumentModel {
    fn drop(&mut self) {
        let (queue, wake) = &*self.shared;
        if let Ok(mut queue) = queue.lock() {
            queue.closed = true;
            queue.jobs.clear();
        }
        wake.notify_all();
    }
}

impl DocumentModel {
    /// Starts the thread, which opens `bytes` and then serves requests.
    pub fn open(bytes: Arc<PdfBytes>, events: UnboundedSender<ModelEvent>) -> DocumentModel {
        let shared: Arc<(Mutex<Queue>, Condvar)> = Default::default();
        let thread_shared = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("pdf-model".into())
            // PDF.js recurses through content streams and fonts; QuickJS's
            // own limit is set below this.
            .stack_size(32 * 1024 * 1024)
            .spawn(move || serve(bytes, thread_shared, events));
        if let Err(error) = spawned {
            log::error!("pdf: cannot start the model thread: {error}");
        }
        DocumentModel { shared }
    }

    /// Asks for `request` at `priority`; a pending request keeps the more
    /// urgent of its priorities.
    pub fn request(&self, request: Request, priority: u8) {
        let (queue, wake) = &*self.shared;
        let mut queue = queue.lock().unwrap();
        if let Some(job) = queue.jobs.iter_mut().find(|job| job.2 == request) {
            job.0 = job.0.min(priority);
            return;
        }
        queue.sequence += 1;
        let sequence = queue.sequence;
        queue.jobs.push((priority, sequence, request));
        wake.notify_one();
    }

    /// Drops pending requests at `priority` (an abandoned search).
    pub fn cancel(&self, priority: u8) {
        let (queue, _) = &*self.shared;
        queue.lock().unwrap().jobs.retain(|job| job.0 != priority);
    }
}

fn next(shared: &(Mutex<Queue>, Condvar)) -> Option<Request> {
    let (queue, wake) = shared;
    let mut queue = queue.lock().unwrap();
    loop {
        if queue.closed {
            return None;
        }
        if let Some(at) = (0..queue.jobs.len()).min_by_key(|&i| (queue.jobs[i].0, queue.jobs[i].1)) {
            return Some(queue.jobs.remove(at).2);
        }
        queue = wake.wait(queue).unwrap();
    }
}

#[derive(Deserialize)]
struct RawText {
    view: [f64; 4],
    rotate: i32,
    items: Vec<(String, String, f64, f64, f64, f64, f64, f64, f64, f64, bool, String)>,
    styles: HashMap<String, TextStyle>,
}

pub(super) fn page_text(json: &str) -> Result<PageText, String> {
    let raw: RawText = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let items = raw
        .items
        .into_iter()
        .map(|(text, dir, a, b, c, d, e, f, width, height, has_eol, font)| TextItem {
            units: text.encode_utf16().count() as u32,
            text,
            dir,
            transform: [a, b, c, d, e, f],
            width,
            height,
            has_eol,
            font,
        })
        .collect();
    Ok(PageText { view: raw.view, rotate: raw.rotate, items, styles: raw.styles })
}

fn serve(bytes: Arc<PdfBytes>, shared: Arc<(Mutex<Queue>, Condvar)>, events: UnboundedSender<ModelEvent>) {
    let started = Instant::now();
    let send = |event: ModelEvent| {
        let _ = events.unbounded_send(event);
    };
    let (mut engine, opened) = match js::start(bytes) {
        Ok(started) => started,
        Err(error) => return send(ModelEvent::Opened(Err(error))),
    };
    let info = (|| {
        #[derive(Deserialize)]
        struct Opened {
            pages: usize,
            labels: Option<Vec<String>>,
        }
        let opened: Opened = serde_json::from_str(&opened).map_err(|e| e.to_string())?;
        Ok(DocumentInfo { pages: opened.pages, labels: opened.labels, opened_ms: started.elapsed().as_secs_f64() * 1000. })
    })();
    if let Ok(info) = &info {
        log::info!("pdf: model ({}) opened {} pages in {:.0} ms", engine.name(), info.pages, info.opened_ms);
    }
    let ok = info.is_ok();
    send(ModelEvent::Opened(info));
    if !ok {
        return;
    }
    let mut since_cleanup = 0;
    while let Some(request) = next(&shared) {
        let event = match request {
            Request::Text(page) => {
                let started = Instant::now();
                let result = engine.call("text", Some(page)).and_then(|json| page_text(&json)).map(Arc::new);
                log::debug!("pdf: text of page {} in {:.1} ms", page + 1, started.elapsed().as_secs_f64() * 1000.);
                ModelEvent::Text(page, result)
            }
            Request::Outline => ModelEvent::Outline(
                engine
                    .call("outline", None)
                    .and_then(|json| serde_json::from_str::<Vec<OutlineItem>>(&json).map_err(|e| e.to_string()))
                    .map(Arc::new),
            ),
            Request::Links(page) => {
                let links =
                    engine.call("links", Some(page)).and_then(|json| serde_json::from_str::<Vec<Link>>(&json).map_err(|e| e.to_string()));
                ModelEvent::Links(page, Arc::new(links.unwrap_or_default()))
            }
        };
        if events.unbounded_send(event).is_err() {
            break;
        }
        // PDF.js keeps every page it has read, with its fonts; let it go
        // now and then (`PDFDocument.cleanup`).
        since_cleanup += 1;
        if since_cleanup >= 32 {
            since_cleanup = 0;
            let _ = engine.call("cleanup", None);
        }
    }
}

/// Text items of every page, synchronously, for tests and measurements.
#[cfg(test)]
pub fn extract_all(bytes: &[u8]) -> Result<Vec<PageText>, String> {
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let model = DocumentModel::open(Arc::new(PdfBytes::from_vec(bytes.to_vec())), tx);
    let pages = match futures::executor::block_on(futures::StreamExt::next(&mut rx)) {
        Some(ModelEvent::Opened(Ok(info))) => info.pages,
        Some(ModelEvent::Opened(Err(error))) => return Err(error),
        _ => return Err("no answer".into()),
    };
    for page in 0..pages {
        model.request(Request::Text(page), priority::VISIBLE);
    }
    let mut out: Vec<Option<PageText>> = (0..pages).map(|_| None).collect();
    let mut left = pages;
    while left > 0 {
        match futures::executor::block_on(futures::StreamExt::next(&mut rx)) {
            Some(ModelEvent::Text(page, result)) => {
                out[page] = Some(Arc::try_unwrap(result?).map_err(|_| "shared")?);
                left -= 1;
            }
            Some(_) => {}
            None => return Err("model ended".into()),
        }
    }
    Ok(out.into_iter().map(Option::unwrap).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixture's items, as the Electron app's PDF.js gives them (an empty
    /// end-of-line item before the 16 pt lines).
    #[test]
    fn items_match_pdfjs_for_the_fixture() {
        let pages = extract_all(&crate::pdf::fixture::fixture(false)).unwrap();
        assert_eq!(pages.len(), 3);
        let texts: Vec<(&str, bool)> = pages[1].items.iter().map(|i| (i.text.as_str(), i.has_eol)).collect();
        assert_eq!(
            texts,
            [
                ("Reading and remembering - 2", false),
                ("", true),
                ("A useful passage on page 2.", true),
                ("Knowledge grows through connections.", true),
                ("Copy a quote and return to its source.", false)
            ]
        );
        assert_eq!(pages[1].items[2].transform, [16., 0., 0., 16., 60., 650.]);
        assert!((pages[1].items[2].width - 202.8).abs() < 0.01);
    }

    /// Every item of a PDF, compared with a dump from Node's PDF.js
    /// (`NOTOLIBRA_PDFJS_DUMP=<json> NOTOLIBRA_PDFJS_PDF=<pdf>`; see
    /// native/README.md, "PDF pane"): QuickJS and V8 must agree exactly.
    #[test]
    #[ignore]
    fn items_match_a_node_dump() {
        let (Ok(dump), Ok(pdf)) = (std::env::var("NOTOLIBRA_PDFJS_DUMP"), std::env::var("NOTOLIBRA_PDFJS_PDF")) else { return };
        let expected: Vec<Vec<(String, [f64; 6], f64, bool)>> = serde_json::from_str(&std::fs::read_to_string(dump).unwrap()).unwrap();
        let pages = extract_all(&std::fs::read(pdf).unwrap()).unwrap();
        assert_eq!(pages.len(), expected.len());
        let mut items = 0;
        for (page, (got, want)) in pages.iter().zip(&expected).enumerate() {
            let got: Vec<(String, [f64; 6], f64, bool)> =
                got.items.iter().map(|i| (i.text.clone(), i.transform, i.width, i.has_eol)).collect();
            assert_eq!(&got, want, "page {}", page + 1);
            items += got.len();
        }
        eprintln!("{} pages, {items} items identical", pages.len());
    }
}
