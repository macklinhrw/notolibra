//! Resources for book documents: the book's own files and `data:` URLs,
//! never the network. The Electron reader gets the same boundary from its
//! content security policy (`src/epub/security.ts`: no network, no
//! subframes; local blob and data images, styles and fonts only); here the
//! only way a document can load anything is this provider.

use base64::Engine as _;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use std::sync::{Arc, Mutex};

/// The scheme and host chapter documents are based on: a chapter at
/// `OEBPS/text/one.xhtml` is `epub://book/OEBPS/text/one.xhtml`, so relative
/// references resolve inside the book and nowhere else.
pub const BASE: &str = "epub://book/";

/// A book's files, read with the archive's limits.
pub trait BookFiles: Send + Sync {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String>;
}

/// `data:` resources are capped like a cover (`library.ts`: 8 MB).
const DATA_LIMIT: usize = 8 * 1024 * 1024;

/// Serves `epub://book/…` from the archive and `data:` URLs; refuses
/// everything else, and records what it refused (for the security check).
pub struct BookNet {
    files: Arc<dyn BookFiles>,
    refused: Mutex<Vec<String>>,
    /// A stylesheet asked for vertical writing, which Blitz lays out
    /// horizontally (its `writing-mode` support is off).
    vertical: std::sync::atomic::AtomicBool,
}

impl BookNet {
    pub fn new(files: Arc<dyn BookFiles>) -> BookNet {
        BookNet { files, refused: Mutex::new(Vec::new()), vertical: Default::default() }
    }

    /// URLs a document asked for that are outside the book.
    pub fn refused(&self) -> Vec<String> {
        self.refused.lock().unwrap().clone()
    }

    pub fn vertical(&self) -> bool {
        self.vertical.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn load(&self, url: &url::Url) -> Option<Vec<u8>> {
        match url.scheme() {
            "epub" if url.host_str() == Some("book") => {
                let path = book_path(url)?;
                match self.files.read(&path) {
                    Ok(Some(bytes)) => {
                        if !path.to_ascii_lowercase().ends_with(".css") {
                            return Some(bytes);
                        }
                        if asks_vertical(&bytes) {
                            self.vertical.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        // As the paginator rewrites the CSS files it loads,
                        // then the properties Stylo doesn't parse (`crate::css`).
                        match String::from_utf8(bytes) {
                            Ok(text) => Some(crate::css::capture(&crate::css::foliate(&text)).into_owned().into_bytes()),
                            Err(error) => Some(error.into_bytes()),
                        }
                    }
                    Ok(None) => None,
                    Err(error) => {
                        log::warn!("epub: {path}: {error}");
                        None
                    }
                }
            }
            "data" => decode_data_url(url.as_str()),
            _ => {
                self.refused.lock().unwrap().push(url.to_string());
                None
            }
        }
    }
}

impl NetProvider for BookNet {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        if let Some(bytes) = self.load(&request.url) {
            handler.bytes(request.url.to_string(), Bytes::from(bytes));
        }
    }
}

/// Whether CSS text sets a vertical writing mode.
pub fn asks_vertical(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    text.contains("vertical-rl") || text.contains("vertical-lr")
}

/// The archive path an `epub://book/` URL names (percent-decoded; the
/// manifest's hrefs are decoded too, as `resolveURL` decodes them).
pub fn book_path(url: &url::Url) -> Option<String> {
    let raw = url.path().trim_start_matches('/');
    let decoded = percent_decode(raw)?;
    (!decoded.is_empty() && !decoded.split('/').any(|part| part == "..")).then_some(decoded)
}

/// The URL of an archive path.
pub fn book_url(path: &str) -> String {
    let mut out = String::from(BASE);
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'/'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
            | b':'
            | b'@' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(value) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).ok()
}

/// `data:[<type>][;base64],<data>`.
pub fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("data:")?;
    let (header, data) = rest.split_once(',')?;
    let bytes = if header.to_ascii_lowercase().ends_with(";base64") {
        let cleaned: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let cleaned = percent_decode(&cleaned).unwrap_or(cleaned);
        let engine = base64::engine::GeneralPurpose::new(
            &base64::alphabet::STANDARD,
            base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
        );
        engine.decode(cleaned).ok()?
    } else {
        percent_decode_bytes(data)
    };
    (bytes.len() <= DATA_LIMIT).then_some(bytes)
}

fn percent_decode_bytes(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Some(value) = std::str::from_utf8(&bytes[index + 1..index + 3]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_urls_round_trip() {
        let url = url::Url::parse(&book_url("OEBPS/my chapter%.xhtml")).unwrap();
        assert_eq!(book_path(&url).as_deref(), Some("OEBPS/my chapter%.xhtml"));
        let relative = url.join("../images/a b.png").unwrap();
        assert_eq!(book_path(&relative).as_deref(), Some("images/a b.png"));
    }

    #[test]
    fn data_urls_decode() {
        assert_eq!(decode_data_url("data:text/css,p%20%7Bcolor:red%7D").unwrap(), b"p {color:red}");
        assert_eq!(decode_data_url("data:image/png;base64,aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_data_url("data:image/png;base64,aGVsbG8").unwrap(), b"hello");
    }

    #[test]
    fn the_network_is_refused() {
        struct Empty;
        impl BookFiles for Empty {
            fn read(&self, _: &str) -> Result<Option<Vec<u8>>, String> {
                Ok(None)
            }
        }
        let net = BookNet::new(Arc::new(Empty));
        assert!(net.load(&url::Url::parse("https://example.com/x.css").unwrap()).is_none());
        assert!(net.load(&url::Url::parse("file:///etc/passwd").unwrap()).is_none());
        assert_eq!(net.refused().len(), 2);
    }
}
