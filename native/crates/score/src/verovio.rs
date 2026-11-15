//! Verovio, loaded at run time from `libverovio.dylib` (vendor/verovio,
//! built by scripts/build-verovio.sh; the app's Frameworks folder in the
//! bundle), so it stays a replaceable library as the LGPL asks. Verovio's
//! resources are process-wide and its toolkit isn't thread-safe, so one
//! thread owns the only toolkit and renders requests in turn.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

/// What to draw.
#[derive(Clone, Debug)]
pub enum Input {
    Mei(String),
    MusicXml(String),
    /// A compressed MusicXML file's bytes.
    Mxl(Vec<u8>),
}

/// A drawing: every page's SVG, in Verovio's units at `scale`.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub pages: Vec<String>,
    /// The performance as a Standard MIDI file, when asked for.
    pub midi: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub input: Input,
    /// Verovio's options (`--help` names), as JSON.
    pub options: serde_json::Value,
    /// Pages drawn at most.
    pub max_pages: usize,
    pub midi: bool,
}

type Job = (Request, Sender<Result<Drawn, String>>);

fn worker() -> Result<&'static Mutex<Sender<Job>>, String> {
    static WORKER: OnceLock<Result<Mutex<Sender<Job>>, String>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (library, resources) = locate().ok_or_else(|| "Verovio isn't installed (libverovio.dylib wasn't found).".to_string())?;
            let (ready_send, ready) = channel();
            let (send, jobs) = channel::<Job>();
            std::thread::Builder::new()
                .name("verovio".into())
                .spawn(move || {
                    let toolkit = match Toolkit::open(&library, &resources) {
                        Ok(toolkit) => {
                            let _ = ready_send.send(Ok(()));
                            toolkit
                        }
                        Err(error) => {
                            let _ = ready_send.send(Err(error));
                            return;
                        }
                    };
                    for (request, reply) in jobs {
                        let _ = reply.send(toolkit.draw(&request));
                    }
                })
                .map_err(|error| error.to_string())?;
            ready.recv().map_err(|_| "Verovio's thread stopped.".to_string())??;
            Ok(Mutex::new(send))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Draws `request` on Verovio's thread, waiting for it.
pub fn draw(request: Request) -> Result<Drawn, String> {
    let (reply, answer) = channel();
    worker()?
        .lock()
        .map_err(|_| "Verovio's thread stopped.".to_string())?
        .send((request, reply))
        .map_err(|_| "Verovio's thread stopped.".to_string())?;
    answer.recv().map_err(|_| "Verovio's thread stopped.".to_string())?
}

/// Whether Verovio could be found.
pub fn available() -> bool {
    locate().is_some()
}

/// The library and its resources folder: `NOTOLIBRA_VEROVIO_DIR`
/// (`lib/` and `data/`, as vendor/verovio), the app bundle's Frameworks
/// and `Resources/verovio`, then the repository's vendor/verovio.
fn locate() -> Option<(PathBuf, PathBuf)> {
    let vendored = |dir: &Path| (dir.join("lib/aarch64-apple-darwin/libverovio.dylib"), dir.join("data"));
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::var_os("NOTOLIBRA_VEROVIO_DIR") {
        candidates.push(vendored(Path::new(&dir)));
    }
    if let Some(contents) = std::env::current_exe().ok().and_then(|exe| exe.parent()?.parent().map(Path::to_path_buf)) {
        candidates.push((contents.join("Frameworks/libverovio.dylib"), contents.join("Resources/verovio")));
    }
    candidates.push(vendored(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/verovio")));
    candidates.into_iter().find(|(library, data)| library.is_file() && data.join("Bravura.xml").is_file())
}

struct Toolkit {
    _library: libloading::Library,
    handle: *mut c_void,
    set_options: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
    reset_options: unsafe extern "C" fn(*mut c_void),
    load_data: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
    load_zip: unsafe extern "C" fn(*mut c_void, *const u8, i32) -> bool,
    page_count: unsafe extern "C" fn(*mut c_void) -> i32,
    render_svg: unsafe extern "C" fn(*mut c_void, i32, bool) -> *const c_char,
    render_midi: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    get_log: unsafe extern "C" fn(*mut c_void) -> *const c_char,
}

impl Toolkit {
    fn open(library: &Path, resources: &Path) -> Result<Toolkit, String> {
        // SAFETY: the symbols are Verovio's C API (tools/c_wrapper.h), with
        // the signatures declared there.
        unsafe {
            let lib = libloading::Library::new(library).map_err(|error| format!("Verovio couldn't be loaded: {error}"))?;
            macro_rules! symbol {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes()).map_err(|error| format!("Verovio lacks {}: {error}", $name))?
                };
            }
            let enable_log: unsafe extern "C" fn(bool) = symbol!("enableLog");
            enable_log(false);
            let enable_log_buffer: unsafe extern "C" fn(bool) = symbol!("enableLogToBuffer");
            enable_log_buffer(true);
            let construct: unsafe extern "C" fn(*const c_char) -> *mut c_void = symbol!("vrvToolkit_constructorResourcePath");
            let path = CString::new(resources.to_string_lossy().as_bytes()).map_err(|error| error.to_string())?;
            let handle = construct(path.as_ptr());
            if handle.is_null() {
                return Err("Verovio's toolkit couldn't start.".into());
            }
            Ok(Toolkit {
                set_options: symbol!("vrvToolkit_setOptions"),
                reset_options: symbol!("vrvToolkit_resetOptions"),
                load_data: symbol!("vrvToolkit_loadData"),
                load_zip: symbol!("vrvToolkit_loadZipDataBuffer"),
                page_count: symbol!("vrvToolkit_getPageCount"),
                render_svg: symbol!("vrvToolkit_renderToSVG"),
                render_midi: symbol!("vrvToolkit_renderToMIDI"),
                get_log: symbol!("vrvToolkit_getLog"),
                handle,
                _library: lib,
            })
        }
    }

    fn text(&self, raw: *const c_char) -> String {
        if raw.is_null() { String::new() } else { unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned() }
    }

    fn draw(&self, request: &Request) -> Result<Drawn, String> {
        // SAFETY: `handle` is a live toolkit used only on this thread; the
        // strings Verovio returns stay valid until its next call, and are
        // copied before then.
        unsafe {
            (self.reset_options)(self.handle);
            let options = CString::new(request.options.to_string()).map_err(|error| error.to_string())?;
            if !(self.set_options)(self.handle, options.as_ptr()) {
                return Err("Verovio refused the drawing options.".into());
            }
            let loaded = match &request.input {
                Input::Mei(text) | Input::MusicXml(text) => {
                    let data = CString::new(text.as_bytes()).map_err(|_| "The score contains a NUL character.".to_string())?;
                    (self.load_data)(self.handle, data.as_ptr())
                }
                Input::Mxl(bytes) => (self.load_zip)(self.handle, bytes.as_ptr(), bytes.len() as i32),
            };
            let log = self.text((self.get_log)(self.handle));
            if !loaded {
                let reason = log.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("Verovio couldn't read the score.");
                return Err(reason.to_owned());
            }
            if !log.trim().is_empty() {
                log::debug!("verovio: {}", log.trim());
            }
            let count = (self.page_count)(self.handle).max(0) as usize;
            if count == 0 {
                return Err("The score has no pages.".into());
            }
            let pages = (1..=count.min(request.max_pages.max(1)))
                .map(|page| self.text((self.render_svg)(self.handle, page as i32, false)))
                .collect();
            let midi = request.midi.then(|| decode_base64(&self.text((self.render_midi)(self.handle)))).flatten();
            Ok(Drawn { pages, midi })
        }
    }
}

// SAFETY: the toolkit moves to its thread once and is used only there.
unsafe impl Send for Toolkit {}

/// Verovio's MIDI comes as standard Base64.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        buffer = (buffer << 6) | value(c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64() {
        assert_eq!(super::decode_base64("TVRoZA==").unwrap(), b"MThd");
    }
}
