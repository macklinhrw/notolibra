//! Fetching for the feed service (`get` and `readBody` in
//! `electron/feeds.ts`): GET with the reader's Accept header and user
//! agent, redirects followed, a 20 s limit for the whole exchange, bodies
//! over 8 MB refused, and the text decoded in the charset the response or
//! the XML declaration names. [`Net`] is the seam tests replace (they use
//! [`crate::testing::Server`], a local server, never the network).

use std::time::Duration;

/// `maxBytes`.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// `timeout`.
pub const TIMEOUT: Duration = Duration::from_secs(20);

const ACCEPT: &str =
    "application/rss+xml, application/atom+xml, application/feed+json, application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.8, */*;q=0.5";

#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    /// The reason phrase, if any.
    pub status_text: String,
    /// Where the answer came from, after redirects.
    pub url: String,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, v)| v.as_str())
    }

    /// `readBody`: the text, in the charset the header or the XML
    /// declaration names (else UTF-8), without a byte-order mark.
    pub fn text(&self) -> String {
        decode(&self.body, self.header("content-type"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// `TimeoutError`.
    Timeout,
    /// Over [`MAX_BYTES`].
    TooLarge,
    Other(String),
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::Timeout => f.write_str("The feed took too long to answer."),
            NetError::TooLarge => f.write_str("This feed is too large."),
            NetError::Other(message) => f.write_str(message),
        }
    }
}

/// How the service fetches.
pub trait Net: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Response, NetError>;
}

/// The real client: ureq with rustls.
pub struct Ureq {
    agent: ureq::Agent,
}

impl Ureq {
    pub fn new(user_agent: &str, timeout: Duration) -> Ureq {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .max_redirects(10)
            .user_agent(user_agent)
            .build()
            .new_agent();
        Ureq { agent }
    }
}

impl Net for Ureq {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Response, NetError> {
        use ureq::ResponseExt as _;
        let mut request = self.agent.get(url).header("accept", ACCEPT);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut response = request.call().map_err(map_error)?;
        let status = response.status();
        let final_url = response.get_uri().to_string();
        let headers =
            response.headers().iter().map(|(k, v)| (k.as_str().to_ascii_lowercase(), v.to_str().unwrap_or_default().to_owned())).collect();
        let body = if status.as_u16() == 304 {
            Vec::new()
        } else {
            response.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(map_error)?
        };
        Ok(Response {
            status: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or_default().to_owned(),
            url: final_url,
            headers,
            body,
        })
    }
}

fn map_error(error: ureq::Error) -> NetError {
    match error {
        ureq::Error::Timeout(_) => NetError::Timeout,
        ureq::Error::BodyExceedsLimit(_) => NetError::TooLarge,
        ureq::Error::Io(io)
            if io.to_string().contains("exceeds limit") || io.get_ref().is_some_and(|inner| inner.to_string().contains("limit")) =>
        {
            NetError::TooLarge
        }
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => NetError::Timeout,
        other => NetError::Other(format!("The address could not be reached: {other}.")),
    }
}

/// Text in the charset a response declares: `charset=` in its content
/// type, else an XML declaration's `encoding` in the first 300 bytes, else
/// UTF-8 (`TextDecoder` with replacement, the byte-order mark removed).
pub fn decode(bytes: &[u8], content_type: Option<&str>) -> String {
    let declared = content_type.and_then(|value| {
        let lower = value.to_ascii_lowercase();
        let at = lower.find("charset=")?;
        let rest = value[at + 8..].trim_start_matches(['"', '\'']);
        let label: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        (!label.is_empty()).then_some(label)
    });
    let label = declared.or_else(|| {
        let head: String = bytes[..bytes.len().min(300)].iter().map(|b| *b as char).collect();
        let at = head.find("<?xml")?;
        let decl = &head[at..head[at..].find('>').map_or(head.len(), |e| at + e)];
        let at = decl.find("encoding=")?;
        let rest = decl[at + 9..].strip_prefix(['"', '\''])?;
        let label: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        (!label.is_empty()).then_some(label)
    });
    let encoding = label.and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes())).unwrap_or(encoding_rs::UTF_8);
    encoding.decode_with_bom_removal(bytes).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_declared_charset() {
        assert_eq!(decode("\u{feff}héllo".as_bytes(), None), "héllo");
        assert_eq!(decode(b"caf\xe9", Some("text/xml; charset=ISO-8859-1")), "café");
        assert_eq!(
            decode(b"<?xml version=\"1.0\" encoding=\"windows-1252\"?><a>\x93q\x94</a>", Some("application/xml")),
            "<?xml version=\"1.0\" encoding=\"windows-1252\"?><a>“q”</a>"
        );
        assert_eq!(decode(b"plain", Some("text/plain; charset=nonsense")), "plain");
    }
}
