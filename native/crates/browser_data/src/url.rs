//! The little URL handling history needs: which addresses are recorded, and
//! a page's host.

/// Whether visits to `url` belong in history: web pages and local files,
/// not the browser's own pages, scripts or inline data.
pub fn is_recordable(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "file" | "ftp"))
}

/// The host of `url`, lowercased, without user info or port ("" if none):
/// `https://User@Example.com:8080/a` → `example.com`.
pub fn host(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else { return String::new() };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = if authority.starts_with('[') {
        authority.split_inclusive(']').next().unwrap_or(authority)
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    host.to_ascii_lowercase()
}

/// `url` without its scheme and a leading `www.`, for matching what's typed
/// ("exa" matches `https://www.example.com`).
pub fn strip_prefix(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.strip_prefix("www.").unwrap_or(rest)
}

/// The form addresses are compared in, so a page and a note's `url` match
/// whatever their spelling: the scheme and host lowercased, a default port
/// dropped, an empty path as `/`, an empty fragment (`#`) dropped. The path,
/// query and fragment otherwise stay as they are: they're case-sensitive,
/// and a fragment can be a single-page app's route. Text that isn't a
/// `scheme://` address is only trimmed.
pub fn normalize(url: &str) -> String {
    let url = url.trim();
    let url = url.strip_suffix('#').unwrap_or(url);
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_owned() };
    let scheme = scheme.to_ascii_lowercase();
    let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(split);
    let (user, host) = match authority.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, authority),
    };
    let mut host = host.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => Some(":80"),
        "https" => Some(":443"),
        "ftp" => Some(":21"),
        _ => None,
    };
    if let Some(port) = default_port
        && let Some(stripped) = host.strip_suffix(port)
    {
        host = stripped.to_owned();
    }
    let tail = if tail.is_empty() || tail.starts_with('?') || tail.starts_with('#') { format!("/{tail}") } else { tail.to_owned() };
    match user {
        Some(user) => format!("{scheme}://{user}@{host}{tail}"),
        None => format!("{scheme}://{host}{tail}"),
    }
}

/// Whether text is a web address a bookmark can hold.
pub fn is_web(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordable_schemes() {
        assert!(is_recordable("https://example.com"));
        assert!(is_recordable("HTTP://example.com"));
        assert!(is_recordable("file:///tmp/a.html"));
        for url in
            ["about:blank", "data:text/html,x", "javascript:void(0)", "blob:https://a/1", "chrome://settings", "view-source:https://a", ""]
        {
            assert!(!is_recordable(url), "{url}");
        }
    }

    #[test]
    fn normalizes_for_comparison() {
        assert_eq!(normalize(" HTTPS://Example.COM "), "https://example.com/");
        assert_eq!(normalize("https://example.com:443/A?b=C#Frag"), "https://example.com/A?b=C#Frag");
        assert_eq!(normalize("http://example.com:8080"), "http://example.com:8080/");
        assert_eq!(normalize("https://example.com/page#"), "https://example.com/page");
        assert_eq!(normalize("https://example.com?q=1"), "https://example.com/?q=1");
        assert_eq!(normalize("file:///Users/x/a.html"), "file:///Users/x/a.html");
        assert_eq!(normalize("about:blank"), "about:blank");
        assert!(is_web("HTTPS://a.com") && !is_web("file:///a") && !is_web("[[Note]]"));
    }

    #[test]
    fn hosts() {
        assert_eq!(host("https://User:pw@Example.COM:8080/a?b#c"), "example.com");
        assert_eq!(host("http://[::1]:3000/"), "[::1]");
        assert_eq!(host("file:///tmp/x"), "");
        assert_eq!(host("about:blank"), "");
        assert_eq!(strip_prefix("https://www.rust-lang.org/learn"), "rust-lang.org/learn");
    }
}
