//! The browser toolbar's downloads list: every download of the session,
//! newest first, with its progress, Cancel while it runs and Show in Finder
//! once saved. The button appears with the session's first download, in the
//! accent colour while one runs or one finished that the list hasn't shown
//! yet, so no file is ever saved without the app saying so (as Chrome's
//! download bubble does). Files go to the downloads folder
//! (`NOTOLIBRA_DOWNLOAD_DIR` in checks), numbered rather than replacing
//! one; PDFs a page opens are shown in the pane instead (`web_pdf`).

use crate::browser_engine::{self, DownloadEntry, DownloadState};
use crate::icons;
use gpui_kit::{prelude::FluentBuilder as _, *};

/// The list's width.
pub const WIDTH: Pixels = px(320.);

pub struct DownloadsPanel {
    /// Downloads the list has shown, by id: the button stops asking for
    /// attention once every finished one is among them.
    seen: std::collections::HashSet<u64>,
}

impl DownloadsPanel {
    pub fn new() -> Self {
        DownloadsPanel { seen: Default::default() }
    }

    /// The list was opened: everything in it has been seen.
    pub fn mark_seen(&mut self) {
        self.seen.extend(browser_engine::downloads().into_iter().map(|download| download.id));
    }

    /// Whether the button asks for attention: a download runs, or one
    /// finished that the list hasn't shown.
    pub fn attention(&self, downloads: &[DownloadEntry]) -> bool {
        downloads.iter().any(|download| download.state == DownloadState::InProgress || !self.seen.contains(&download.id))
    }
}

/// "2.1 MB", "512 KB".
pub fn size_label(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes >= 1e9 {
        format!("{:.1} GB", bytes / 1e9)
    } else if bytes >= 1e6 {
        format!("{:.1} MB", bytes / 1e6)
    } else if bytes >= 1e3 {
        format!("{:.0} KB", bytes / 1e3)
    } else {
        format!("{bytes:.0} bytes")
    }
}

/// A download's status line.
pub fn status_label(download: &DownloadEntry) -> String {
    match download.state {
        DownloadState::InProgress => match download.total {
            Some(total) => format!("{} of {}", size_label(download.received), size_label(total)),
            None => format!("{} so far", size_label(download.received)),
        },
        DownloadState::Complete => format!("Saved · {}", size_label(download.received.max(download.total.unwrap_or(0)))),
        DownloadState::Cancelled => "Cancelled".into(),
        DownloadState::Interrupted => "Failed".into(),
    }
}

/// The progress of the downloads running, 0 to 100, when any knows its size.
pub fn running_percent(downloads: &[DownloadEntry]) -> Option<u32> {
    let (received, total) = downloads
        .iter()
        .filter(|download| download.state == DownloadState::InProgress)
        .filter_map(|download| Some((download.received, download.total?)))
        .fold((0u64, 0u64), |(r, t), (received, total)| (r + received, t + total));
    (total > 0).then(|| ((received * 100) / total).min(100) as u32)
}

/// Shows a saved file in Finder. Verification runs only log it: Finder
/// would be a visible window.
pub fn reveal(path: &std::path::Path) {
    if std::env::var_os("NOTOLIBRA_CAPTURE").is_some() || std::env::var_os("NOTOLIBRA_BACKGROUND").is_some() {
        log::info!("downloads: show in Finder {}", path.display());
        return;
    }
    let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
}

impl Render for DownloadsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *::ui::colors(cx);
        let (text, muted, hover, accent) = (colors.foreground, colors.muted_foreground, colors.floating_hover(), colors.accent);
        let downloads = browser_engine::downloads();
        // What's shown now has been seen.
        self.seen.extend(downloads.iter().map(|download| download.id));
        let finished = downloads.iter().any(|download| download.state != DownloadState::InProgress);
        let action = |id: SharedString, icon: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(muted))
                .tooltip(move |window, cx| ::ui::Tip::new(label).build(window, cx))
        };
        let rows = downloads.iter().rev().take(20).map(|download| {
            let running = download.state == DownloadState::InProgress;
            let failed = matches!(download.state, DownloadState::Cancelled | DownloadState::Interrupted);
            let (id, path) = (download.id, download.path.clone());
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .py(px(6.))
                .child(::ui::Icon::new(if running { "download" } else { "file-text" }).size_px(px(icons::PANE)).color(if running {
                    accent
                } else {
                    muted
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(if failed { muted } else { text })
                                .child(download.file_name.clone()),
                        )
                        .child(div().truncate().text_size(px(11.5)).line_height(px(16.)).text_color(muted).child(status_label(download))),
                )
                .when(running && id < browser_engine::APP_DOWNLOAD_IDS, |row| {
                    row.child(action(format!("download-cancel-{id}").into(), "x", "Cancel").on_click(move |_, _, _| {
                        log::info!("downloads: cancel {id}");
                        browser_engine::cancel_download(id);
                    }))
                })
                .when(download.state == DownloadState::Complete, |row| {
                    row.child(
                        action(format!("download-reveal-{id}").into(), "folder-open", "Show in Finder")
                            .on_click(move |_, _, _| reveal(&path)),
                    )
                })
        });
        div()
            .w(WIDTH)
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(14. * 1.4))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(text)
                            .child("Downloads"),
                    )
                    .when(finished, |header| {
                        header.child(
                            div()
                                .id("downloads-clear")
                                .px(px(8.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .text_size(px(12.))
                                .text_color(muted)
                                .hover(move |s| s.bg(hover))
                                .child("Clear")
                                .on_click(cx.listener(|_, _, _, cx| {
                                    browser_engine::clear_finished_downloads();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(downloads.is_empty(), |list| {
                list.child(div().py(px(6.)).text_size(px(12.)).text_color(muted).child("Nothing downloaded yet."))
            })
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's glob brings a `test` attribute of its own.
    use super::{DownloadEntry, DownloadState, DownloadsPanel, running_percent, size_label, status_label};

    fn entry(id: u64, received: u64, total: Option<u64>, state: DownloadState) -> DownloadEntry {
        DownloadEntry { id, file_name: format!("f{id}"), url: String::new(), path: Default::default(), received, total, state }
    }

    #[test]
    fn labels() {
        assert_eq!(size_label(900), "900 bytes");
        assert_eq!(size_label(2_100_000), "2.1 MB");
        assert_eq!(status_label(&entry(1, 1_000_000, Some(4_000_000), DownloadState::InProgress)), "1.0 MB of 4.0 MB");
        assert_eq!(status_label(&entry(1, 4_000, None, DownloadState::Complete)), "Saved · 4 KB");
        assert_eq!(status_label(&entry(1, 0, None, DownloadState::Interrupted)), "Failed");
    }

    #[test]
    fn attention_and_progress() {
        let mut panel = DownloadsPanel::new();
        let list = vec![entry(1, 50, Some(100), DownloadState::InProgress), entry(2, 10, Some(10), DownloadState::Complete)];
        assert_eq!(running_percent(&list), Some(50));
        assert!(panel.attention(&list));
        panel.seen.extend([1, 2]);
        // Still running.
        assert!(panel.attention(&list));
        assert!(!panel.attention(&list[1..]));
        assert_eq!(running_percent(&list[1..]), None);
    }
}
