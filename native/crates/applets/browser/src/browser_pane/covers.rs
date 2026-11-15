//! What the pane shows over its page instead of the page's frames:
//!
//! - **A PDF the page opened** (`PageState::pdf`; native/README.md, Browser
//!   engine → PDFs). The engine has no PDF viewer: a main-frame navigation
//!   to a PDF commits an empty document of the engine's own at the PDF's
//!   address (so back, forward and reload work as for any page) and saves
//!   the PDF into the app's cache. The pane shows it in the app's own PDF
//!   view (`PdfPane::new_web`), as Chrome shows its viewer in the tab;
//!   while it downloads, its progress. Leaving it (back, a link, a typed
//!   address) keeps the view until the next document paints.
//! - **The crashed page** (`PageState::crashed`): the page's renderer went
//!   away, so its last frame would stay forever. The theme's surface with
//!   "This page crashed" and Reload, in the engine's error page's layout
//!   (Chrome's sad tab). It stays until the reloaded (or any next)
//!   document paints. A tab that unloading discarded never shows it: its
//!   view is gone, and showing it again loads its page.

use super::{BrowserPane, BrowserPaneEvent};
use crate::browser_engine::{self, DownloadState, RendererGone, WebPdf};
use crate::pdf::{PdfPane, PdfPaneEvent};
use gpui_kit::component::{Disableable as _, Sizable as _, button::{Button, ButtonVariants as _}};
use gpui_kit::{prelude::FluentBuilder as _, *};

/// How long the PDF view may wait for the next document's paint before it
/// gives way anyway (the engine reports one within 5 s).
const LEAVE_AT_MOST: std::time::Duration = std::time::Duration::from_secs(6);

/// A web PDF's Save to vault: copies `file` into the vault's attachment
/// folder (Obsidian's `attachmentFolderPath`, as drawings' images go) as
/// `name`, numbered rather than replacing a file. Returns its vault path.
pub fn save_to_vault(vault: &std::path::Path, file: &std::path::Path, name: &str) -> Result<String, String> {
    let folder = crate::attachments::attachment_folder(vault, "");
    let directory = if folder.is_empty() { vault.to_path_buf() } else { vault.join(&folder) };
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    // A name safe in a vault: no path separators or link syntax.
    let cleaned: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '#' | '^' | '[' | ']' | '|') || c.is_control() { ' ' } else { c }).collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = cleaned.trim_start_matches('.').trim().to_owned();
    let name = if cleaned.is_empty() { "document.pdf".to_owned() } else { cleaned };
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_owned(), format!(".{extension}")),
        _ => (name.clone(), String::new()),
    };
    let target = std::iter::once(directory.join(&name))
        .chain((1..).map(|n| directory.join(format!("{stem} {n}{extension}"))))
        .find(|candidate| !candidate.exists())
        .expect("a free name");
    std::fs::copy(file, &target).map_err(|error| error.to_string())?;
    let relative = target.strip_prefix(vault).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    log::info!("pdf: saved {} to the vault as {relative}", file.display());
    Ok(relative)
}

/// A PDF shown by the pane.
pub(super) struct WebPdfView {
    pub id: u64,
    pub view: Entity<PdfPane>,
    _events: Subscription,
    _marking: Subscription,
}

impl BrowserPane {
    /// Builds or drops the PDF view and hides or shows the page surface to
    /// match what the page state says covers it. From the pane's poll.
    pub(super) fn sync_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (pdf, crashed) = {
            let mut state = self.page.lock().unwrap();
            if state.pdf_leaving.is_some_and(|since| since.elapsed() >= LEAVE_AT_MOST) {
                state.pdf_leaving = None;
                state.pdf = None;
            }
            (state.pdf.clone(), state.crashed)
        };
        if crashed.is_none() {
            self.crash_reloading = false;
        }
        // Keys follow what shows: the pane's focus moves into a new PDF view
        // (zathura's `+` `-` went to the hidden page beneath, Macklin,
        // November 4, 2026), and back to the page when the view goes.
        // Not from the address bar or find: typing there stays there.
        let had_focus = self.focus_handle.is_focused(window) || self.page_focus.is_focused(window) || self.web_pdf.as_ref().is_some_and(|shown| shown.view.read(cx).focus_handle().contains_focused(window, cx));
        let old_view = self.web_pdf.as_ref().map(|shown| shown.view.entity_id());
        match &pdf {
            Some(file) if self.web_pdf.as_ref().is_some_and(|shown| shown.id == file.id) => {}
            Some(file) if file.state == DownloadState::Complete => {
                log::info!("pdf: showing {} ({}) in the pane's PDF view", file.url, file.path.display());
                let view = cx.new(|cx| PdfPane::new_web(&file.path, &file.url, window, cx));
                let path = file.path.clone();
                let name = file.file_name.clone();
                let events = cx.subscribe_in(&view, window, move |this, _, event: &PdfPaneEvent, _, cx| match event {
                    // A link in the PDF opens in this tab, as in Chrome.
                    PdfPaneEvent::OpenUrl(url) => this.navigate(url),
                    PdfPaneEvent::Download => this.download_pdf(&path, &name, cx),
                    PdfPaneEvent::SaveToVault => cx.emit(BrowserPaneEvent::SaveToVault { file: path.clone(), name: name.clone() }),
                    PdfPaneEvent::MarkedArea { chat } => this.finish_pdf_mark(if *chat { super::MarkTarget::Chat } else { super::MarkTarget::Copy }, cx),
                    _ => {}
                });
                // The Mark button lights while the PDF view waits for a box.
                let marking = cx.observe(&view, |this, view, cx| {
                    let marking = view.read(cx).marking_area();
                    if marking != this.pdf_marking {
                        this.pdf_marking = marking;
                        cx.notify();
                    }
                });
                self.pdf_marking = false;
                self.web_pdf = Some(WebPdfView { id: file.id, view, _events: events, _marking: marking });
            }
            // Still downloading, or it failed: its status shows.
            Some(_) => self.web_pdf = None,
            None => self.web_pdf = None,
        }
        if had_focus && self.web_pdf.as_ref().map(|shown| shown.view.entity_id()) != old_view {
            let target = self.content_focus(cx);
            window.focus(&target, cx);
        }
        let cover = pdf.is_some() || crashed.is_some();
        if cover != self.covered {
            self.covered = cover;
            if cover {
                // The page keeps running beneath; its surface stays hidden.
                self.hide_page();
                self.sync_focus(false);
                crate::osr::flash::push(crate::osr::flash::Event::Visible(std::time::Instant::now(), false));
                log::info!("page covered by {}", if pdf.is_some() { "its PDF view" } else { "the crashed page" });
            } else {
                // The next layout shows the page again.
                self.last_geometry = None;
                log::info!("page uncovered");
            }
            cx.notify();
        }
    }

    /// Where the pane's keys go: the PDF view while it covers the page,
    /// otherwise the page.
    pub fn content_focus(&self, cx: &App) -> FocusHandle {
        match &self.web_pdf {
            Some(shown) => shown.view.read(cx).focus_handle().clone(),
            None => self.page_focus.clone(),
        }
    }

    /// What covers the page, if anything: the PDF view, its download's
    /// status, or the crashed page.
    pub(super) fn render_cover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // No engine: there is no page to cover, only the reason.
        if let Some(reason) = browser_engine::unavailable() {
            return Some(render_engine_missing(reason).into_any_element());
        }
        if !self.covered {
            return None;
        }
        if let Some(shown) = &self.web_pdf {
            return Some(div().size_full().child(shown.view.clone()).into_any_element());
        }
        let (pdf, crashed, url) = {
            let state = self.page.lock().unwrap();
            (state.pdf.clone(), state.crashed, state.url.clone())
        };
        if let Some(file) = pdf {
            return Some(self.render_pdf_status(&file, cx).into_any_element());
        }
        crashed.map(|reason| self.render_crashed(reason, &url, cx).into_any_element())
    }

    /// A PDF still downloading, or one that couldn't be.
    fn render_pdf_status(&self, file: &WebPdf, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = *::ui::colors(cx);
        let progress = match file.state {
            DownloadState::InProgress => match file.total {
                Some(total) => format!("Downloading… {} of {}", super::downloads::size_label(file.received), super::downloads::size_label(total)),
                None => format!("Downloading… {}", super::downloads::size_label(file.received)),
            },
            DownloadState::Complete => "Opening…".into(),
            DownloadState::Cancelled | DownloadState::Interrupted => "This PDF couldn’t be downloaded.".into(),
        };
        let failed = matches!(file.state, DownloadState::Cancelled | DownloadState::Interrupted);
        div()
            .id("web-pdf-status")
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .bg(colors.document)
            .text_color(colors.foreground)
            .child(::ui::Icon::new("file-text").size_px(px(28.)).color(colors.muted_foreground))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).max_w(px(420.)).text_center().child(file.file_name.clone()))
            .child(div().text_size(px(13.)).text_color(colors.muted_foreground).child(progress))
            .when(failed, |status| {
                status.child(
                    div().mt(px(8.)).child(
                        Button::new("web-pdf-retry")
                            .label("Try again")
                            .small()
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Some(page) = this.page() {
                                    page.reload();
                                }
                            })),
                    ),
                )
            })
    }

    /// The crashed page: the engine's error page's layout and type, in the
    /// theme's colours.
    fn render_crashed(&self, reason: RendererGone, url: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = *::ui::colors(cx);
        let (title, detail) = match reason {
            RendererGone::OutOfMemory => ("This page ran out of memory", "It used more memory than it was allowed, so it was stopped."),
            RendererGone::Killed => ("This page crashed", "The process showing it was stopped."),
            RendererGone::Crashed | RendererGone::Other => ("This page crashed", "Something went wrong while showing it."),
        };
        let reloading = self.crash_reloading;
        div()
            .id("page-crashed")
            .size_full()
            .bg(colors.document)
            .text_color(colors.foreground)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(48.))
                    .pt(px(72.))
                    .max_w(px(640.))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).mb(px(6.)).child(title))
                    .child(div().text_size(px(15.)).text_color(colors.muted_foreground).child(detail))
                    .when(!url.is_empty(), |page| {
                        page.child(div().text_size(px(13.)).font_family("Menlo").text_color(colors.muted_foreground).overflow_hidden().text_ellipsis().child(url.to_owned()))
                    })
                    .child(
                        // Sized to its label, not the column.
                        div().mt(px(18.)).flex().child(
                            div()
                                .relative()
                                .child({
                                    let bounds = self.crash_reload_bounds.clone();
                                    canvas(move |area, _, _| bounds.set(Some(area)), |_, _, _, _| {}).absolute().size_full()
                                })
                                .child(
                                    Button::new("page-crashed-reload")
                                        .primary()
                                        .small()
                                        .icon(::ui::menu::icon("rotate-cw"))
                                        .label(if reloading { "Reloading…" } else { "Reload" })
                                        .disabled(reloading)
                                        .on_click(cx.listener(|this, _, _, cx| this.reload_crashed(cx))),
                                ),
                        ),
                    ),
            )
    }

    /// Reload from the crashed page: a new renderer loads the page; the
    /// crashed page stays until it paints.
    pub fn reload_crashed(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.page() {
            log::info!("crashed page: reload");
            self.crash_reloading = true;
            page.reload();
            cx.notify();
        }
    }

    /// A web PDF's Download: a copy in the downloads folder, numbered
    /// rather than replacing a file, listed with the other downloads.
    fn download_pdf(&mut self, file: &std::path::Path, name: &str, cx: &mut Context<Self>) {
        let target = super::download_path(name);
        let result = std::fs::copy(file, &target);
        let url = self.page.lock().unwrap().pdf.as_ref().map(|pdf| pdf.url.clone()).unwrap_or_default();
        let message = match &result {
            Ok(bytes) => {
                log::info!("pdf: downloaded {} to {}", url, target.display());
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                browser_engine::record_download(browser_engine::DownloadEntry {
                    id: browser_engine::APP_DOWNLOAD_IDS + NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                    file_name: target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    url,
                    path: target.clone(),
                    received: *bytes,
                    total: Some(*bytes),
                    state: DownloadState::Complete,
                });
                format!("Downloaded to {}", target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            }
            Err(error) => {
                log::warn!("pdf: cannot download to {}: {error}", target.display());
                format!("Couldn’t download it: {error}")
            }
        };
        self.pdf_feedback(&message, cx);
    }

    /// A message in the PDF view's feedback toast (Download, Save to vault).
    pub fn pdf_feedback(&mut self, message: &str, cx: &mut Context<Self>) {
        if let Some(shown) = &self.web_pdf {
            shown.view.update(cx, |pdf, cx| pdf.show_feedback(message, cx));
        }
    }

    /// The PDF view, for checks.
    pub fn web_pdf_for_test(&self) -> Option<Entity<PdfPane>> {
        self.web_pdf.as_ref().map(|shown| shown.view.clone())
    }

    /// Whether the pane covers its page (PDF view, crashed page), for checks.
    pub fn covered_for_test(&self) -> bool {
        self.covered
    }

    /// Opens or closes the downloads list, for checks' pictures.
    pub fn set_downloads_open_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.downloads_open = open;
        if open {
            self.downloads_panel.update(cx, |panel, _| panel.mark_seen());
        }
        cx.notify();
    }

    /// The crashed page's Reload button, once drawn (window coordinates).
    pub fn crash_reload_bounds_for_test(&self) -> Option<Bounds<Pixels>> {
        self.covered.then(|| self.crash_reload_bounds.get()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::save_to_vault;

    #[test]
    fn save_to_vault_names() {
        let root = std::env::temp_dir().join(format!("notolibra-save-to-vault-{}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::write(vault.join(".obsidian/app.json"), r#"{"attachmentFolderPath":"Attachments"}"#).unwrap();
        let file = root.join("doc.pdf");
        std::fs::write(&file, b"%PDF-1.4").unwrap();
        assert_eq!(save_to_vault(&vault, &file, "doc.pdf").unwrap(), "Attachments/doc.pdf");
        // Never replaces a file; link syntax and paths are cleaned.
        assert_eq!(save_to_vault(&vault, &file, "doc.pdf").unwrap(), "Attachments/doc 1.pdf");
        assert_eq!(save_to_vault(&vault, &file, "../a[b]|c.pdf").unwrap(), "Attachments/a b c.pdf");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// What a browser pane shows when the app runs without NotolibraEngine
/// (a build without the engine, `cargo run -p bundle -- --no-engine`, or a
/// framework that failed to load): what's missing and where to get it,
/// rather than an empty pane.
fn render_engine_missing(reason: &str) -> impl IntoElement + use<> {
    div().id("engine-missing").size_full().flex().items_center().justify_center().child(
        ::ui::EmptyState::new("The browser engine isn't installed")
            .icon("globe")
            .description(format!(
                "Web pages need NotolibraEngine.framework, Notolibra's Chromium build. Download a prebuilt engine or build one (docs/engine.md), then restart the app. ({reason})"
            )),
    )
}
