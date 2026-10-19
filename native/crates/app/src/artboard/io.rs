//! Files for boards (`electron/drawing-assets.ts`, `obsidian-settings.ts`):
//! pasted, dropped and downloaded images saved as vault attachments where
//! Obsidian's attachment setting puts them, and web addresses fetched (a
//! page's preview image when the address is a page). All of it runs off the
//! UI thread.

use std::path::Path;

/// `limit`: images up to 25 MB.
pub const LIMIT: usize = 25 * 1024 * 1024;

/// The image types a board takes, by their first bytes.
pub fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF") {
        Some("gif")
    } else if bytes.len() > 11 && &bytes[..2] == b"RI" && &bytes[8..10] == b"WE" {
        Some("webp")
    } else {
        None
    }
}

/// `attachmentFolder(root, note)`: Obsidian's `attachmentFolderPath` for a
/// note (`.`/`./` its folder, `./x` below it, empty or `/` the vault root).
pub fn attachment_folder(root: &Path, note: &str) -> String {
    let config = vault_ops::settings::obsidian_config(root, "app.json");
    let setting = config.get("attachmentFolderPath").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
    let folder = note.rsplit_once('/').map(|(folder, _)| folder.to_owned()).unwrap_or_default();
    if setting.is_empty() || setting == "/" {
        return String::new();
    }
    if setting == "." || setting == "./" {
        return folder;
    }
    if let Some(rest) = setting.strip_prefix("./") {
        return [folder.as_str(), rest.trim_end_matches('/')].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("/");
    }
    setting.trim_matches('/').to_owned()
}

/// `saveDrawingAsset`: writes image bytes beside the board per the
/// attachment setting, under a free name; returns the vault path.
pub fn save_image(root: &Path, board: &str, name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > LIMIT {
        return Err("Images up to 25 MB can be placed on a drawing.".into());
    }
    let extension = image_extension(bytes).ok_or("Only PNG, JPEG, GIF and WebP images can be placed on a drawing.")?;
    let stem: String = {
        let base = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let cleaned: String = base.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '#' | '^' | '[' | ']') || (c as u32) < 0x20 { ' ' } else { c }).collect();
        let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        let stem = if collapsed.is_empty() { "Pasted image".to_owned() } else { collapsed };
        stem.chars().take(80).collect()
    };
    let folder = attachment_folder(root, board);
    if !folder.is_empty() {
        let absolute = vault_ops::paths::safe_path(root, &folder, true)?;
        std::fs::create_dir_all(&absolute).map_err(|e| e.to_string())?;
    }
    for attempt in 0..500 {
        let file = if attempt == 0 { format!("{stem}.{extension}") } else { format!("{stem} {}.{extension}", attempt + 1) };
        let relative = if folder.is_empty() { file } else { format!("{folder}/{file}") };
        let absolute = vault_ops::paths::safe_path(root, &relative, true)?;
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&absolute) {
            Ok(mut out) => {
                use std::io::Write as _;
                out.write_all(bytes).map_err(|e| e.to_string())?;
                return Ok(relative);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Could not find a free attachment name.".into())
}

/// `downloadImage`: fetches an image address; a page is read for its preview
/// image (`og:image`, then `twitter:image`), which is fetched instead.
/// Size-capped, with a timeout. Returns a file name and the bytes.
pub fn download_image(address: &str, hops: u32) -> Result<(String, Vec<u8>), String> {
    let url = address.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Only web addresses can be downloaded.".into());
    }
    let agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(20))).build().new_agent();
    let origin = url.split('/').take(3).collect::<Vec<_>>().join("/");
    let mut response = agent
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Macintosh) Notolibra")
        .header("Referer", &format!("{origin}/"))
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("The server answered {code}."),
            _ => "The image could not be downloaded.".to_owned(),
        })?;
    let kind = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let bytes = response.body_mut().with_config().limit(LIMIT as u64 + 1).read_to_vec().map_err(|_| "Images up to 25 MB can be placed on an artboard.".to_owned())?;
    if bytes.len() > LIMIT {
        return Err("Images up to 25 MB can be placed on an artboard.".into());
    }
    if kind.contains("text/html") && hops > 0 {
        let html = String::from_utf8_lossy(&bytes[..bytes.len().min(512 * 1024)]).into_owned();
        let image = preview_image(&html).ok_or("That page has no preview image. Paste the image’s own address.")?;
        let absolute = resolve(url, &image.replace("&amp;", "&"));
        return download_image(&absolute, hops - 1);
    }
    if image_extension(&bytes).is_none() {
        return Err("Only PNG, JPEG, GIF and WebP images can be placed on an artboard.".into());
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.split('/').filter(|s| !s.is_empty()).next_back().unwrap_or("");
    let name = percent_decode(last);
    let name = if name.is_empty() || last.contains(':') { url.split('/').nth(2).unwrap_or("image").to_owned() } else { name };
    Ok((name, bytes))
}

/// The page's `og:image` (or `twitter:image`) address.
fn preview_image(html: &str) -> Option<String> {
    let lower = html.to_lowercase();
    let mut at = 0;
    while let Some(start) = lower[at..].find("<meta") {
        let start = at + start;
        let end = start + lower[start..].find('>')?;
        let tag = &html[start..=end];
        let tag_lower = &lower[start..=end];
        let names = ["og:image", "og:image:url", "twitter:image", "twitter:image:url"];
        let named = names.iter().any(|name| tag_lower.contains(&format!("property=\"{name}\"")) || tag_lower.contains(&format!("name=\"{name}\"")) || tag_lower.contains(&format!("property='{name}'")) || tag_lower.contains(&format!("name='{name}'")));
        if named
            && let Some(content) = tag_lower.find("content=")
        {
            let rest = &tag[content + 8..];
            let quote = rest.chars().next()?;
            if quote == '"' || quote == '\'' {
                let value = &rest[1..];
                return value.find(quote).map(|end| value[..end].to_owned());
            }
        }
        at = end;
    }
    None
}

fn resolve(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_owned();
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let origin_end = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i);
    if let Some(rest) = href.strip_prefix("//") {
        return format!("{}{rest}", &base[..scheme_end]);
    }
    if href.starts_with('/') {
        return format!("{}{href}", &base[..origin_end]);
    }
    let dir_end = base.rfind('/').filter(|i| *i >= origin_end).map_or(base.len(), |i| i + 1);
    format!("{}{}{href}", &base[..dir_end.min(base.len())], if dir_end == base.len() { "/" } else { "" })
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&value[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_preview_images_and_resolves_them() {
        let html = r#"<html><head><meta charset="utf-8"><meta property="og:image" content="/img/hero.png?x=1&amp;y=2"></head></html>"#;
        assert_eq!(preview_image(html).as_deref(), Some("/img/hero.png?x=1&amp;y=2"));
        assert_eq!(resolve("https://example.com/a/page.html", "/img/hero.png"), "https://example.com/img/hero.png");
        assert_eq!(resolve("https://example.com/a/page.html", "hero.png"), "https://example.com/a/hero.png");
        assert_eq!(resolve("https://example.com/a/page.html", "//cdn.example.com/x.png"), "https://cdn.example.com/x.png");
        assert_eq!(percent_decode("Sky%20blue.png"), "Sky blue.png");
        assert_eq!(image_extension(&[0x89, b'P', b'N', b'G', 0, 0]), Some("png"));
        assert_eq!(image_extension(b"not"), None);
    }

    #[test]
    fn saves_attachments_under_free_names() {
        let dir = std::env::temp_dir().join(format!("notolibra-artboard-io-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
        std::fs::write(dir.join(".obsidian/app.json"), r#"{"attachmentFolderPath":"./attachments"}"#).unwrap();
        assert_eq!(attachment_folder(&dir, "Boards/My board.md"), "Boards/attachments");
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        assert_eq!(save_image(&dir, "Boards/My board.md", "Sky: blue.png", &png).unwrap(), "Boards/attachments/Sky blue.png");
        assert_eq!(save_image(&dir, "Boards/My board.md", "Sky: blue.png", &png).unwrap(), "Boards/attachments/Sky blue 2.png");
        assert!(save_image(&dir, "Boards/My board.md", "x.txt", b"hello").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
