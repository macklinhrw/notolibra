//! JSON-RPC 2.0 framing as the Language Server Protocol sends it: a
//! `Content-Length` header counting bytes, a blank line, then JSON
//! (`electron/code/lsp.ts`'s `send` and `receive`).

use serde_json::Value;

/// One message with its header, ready to write.
pub fn frame(message: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(message).unwrap_or_default();
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(&body);
    out
}

/// Reads messages out of a byte stream as it arrives. Nothing a server
/// sends can make it fail: a header without a length is skipped up to the
/// next header, and a body that isn't JSON is dropped.
#[derive(Default)]
pub struct Decoder {
    input: Vec<u8>,
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder::default()
    }

    /// Adds bytes and returns every message now complete, in order.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Value> {
        self.input.extend_from_slice(bytes);
        let mut messages = Vec::new();
        let mut consumed = 0;
        loop {
            let rest = &self.input[consumed..];
            let Some(header_end) = find(rest, b"\r\n\r\n") else { break };
            let start = header_end + 4;
            let header = String::from_utf8_lossy(&rest[..header_end]);
            let Some(length) = content_length(&header) else {
                // Junk: resync at the next header.
                consumed += start;
                continue;
            };
            if rest.len() < start + length {
                // Wait for the rest of the body.
                break;
            }
            if let Ok(message) = serde_json::from_slice::<Value>(&rest[start..start + length]) {
                messages.push(message);
            }
            consumed += start + length;
        }
        self.input.drain(..consumed);
        messages
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

/// `/Content-Length: *(\d+)/i`.
fn content_length(header: &str) -> Option<usize> {
    let lower = header.to_ascii_lowercase();
    let at = lower.find("content-length:")? + "content-length:".len();
    let digits: String = lower[at..].trim_start_matches(' ').chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_count_bytes_not_characters() {
        let bytes = frame(&json!({ "text": "é" }));
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(text, "Content-Length: 13\r\n\r\n{\"text\":\"é\"}");
    }

    #[test]
    fn decodes_split_and_joined_messages() {
        let mut decoder = Decoder::new();
        let mut stream = frame(&json!({ "id": 1 }));
        stream.extend(frame(&json!({ "id": 2, "text": "ü" })));
        let (a, b) = stream.split_at(30);
        let mut got = decoder.push(&a[..7]);
        got.extend(decoder.push(&a[7..]));
        got.extend(decoder.push(b));
        assert_eq!(got, vec![json!({ "id": 1 }), json!({ "id": 2, "text": "ü" })]);
        assert!(decoder.input.is_empty());
    }

    #[test]
    fn skips_junk_headers_and_bad_bodies() {
        let mut decoder = Decoder::new();
        let mut stream = b"Junk: yes\r\n\r\n".to_vec();
        stream.extend(b"Content-Length: 3\r\n\r\n{x}");
        stream.extend(b"content-length:   9\r\nContent-Type: x\r\n\r\n{\"ok\":1}\n");
        assert_eq!(decoder.push(&stream), vec![json!({ "ok": 1 })]);
    }
}
