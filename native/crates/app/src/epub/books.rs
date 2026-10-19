//! The Books library pane (`BooksPane.tsx`, `BookCard.tsx`, `library.ts`):
//! every EPUB in the vault as a cover-led shelf, Continue reading above
//! All books, Recent or Title order (`booksOrder` pane state), a filename
//! and folder filter and 50 books a page.
//!
//! Covers and metadata load two books at a time for the page shown, and are
//! cached (at most 100) by vault, path and modification time; archives are
//! released after reading, and only a 320 px thumbnail is kept. A missing,
//! corrupt or unsupported cover gets the book-shaped fallback.

use super::colors::{hsla, oklch};
use super::notes::vault_books;
use super::store;
use crate::icons;
use epub::position::SavedPosition;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const PAGE_SIZE: usize = 50;
const CONTINUE_COUNT: usize = 3;

pub enum BooksPaneEvent {
    /// Open a book (`openNote(path, { ...linkOptions(event), keep: true })`).
    Open { path: String, options: crate::workspace::LinkOptions },
    Patch(Map<String, Value>),
}

impl EventEmitter<BooksPaneEvent> for BooksPane {}

#[derive(Clone, Default)]
pub struct BookDetails {
    pub title: String,
    pub author: String,
    pub cover: Option<Arc<RenderImage>>,
}

static DETAILS: Mutex<Option<HashMap<(PathBuf, String, SystemTime), BookDetails>>> = Mutex::new(None);

/// `bookDetails`: title, author and a thumbnail of the cover.
pub fn book_details(root: &std::path::Path, path: &str) -> BookDetails {
    let mut details = BookDetails::default();
    let Ok(archive) = epub::archive::Archive::open_file(&root.join(path)) else { return details };
    let Ok(package) = epub::package::Package::parse(&mut |name: &str| archive.read(name)) else { return details };
    details.title = package.title.trim().to_owned();
    details.author = package.author.clone();
    if let Some((href, media_type)) = &package.cover
        && matches!(media_type.as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif")
        && let Ok(Some(bytes)) = archive.read(href)
        && bytes.len() <= 8 * 1024 * 1024
        && let Ok(image) = image::load_from_memory(&bytes)
    {
        let width = 320u32;
        let height = ((image.height() as f32 * width as f32 / image.width().max(1) as f32).round() as u32).clamp(1, 640);
        let mut thumbnail = image::imageops::resize(&image.to_rgba8(), width, height, image::imageops::FilterType::Triangle);
        for pixel in thumbnail.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        details.cover = Some(Arc::new(RenderImage::new(vec![image::Frame::new(thumbnail)])));
    }
    details
}

struct Book {
    path: String,
    modified: SystemTime,
    /// The filename's title and author (`bookName`).
    name: epub::names::BookName,
}

pub struct BooksPane {
    vault: PathBuf,
    books: Vec<Book>,
    positions: HashMap<String, SavedPosition>,
    /// The position store's revision when the positions were read.
    positions_seen: u64,
    details: HashMap<String, BookDetails>,
    loading: Vec<String>,
    search: Entity<InputState>,
    query: String,
    order_title: bool,
    page: usize,
    width: std::rc::Rc<std::cell::Cell<Pixels>>,
    _tasks: Vec<Task<()>>,
    /// Metadata reads in flight (at most two), by book.
    reads: HashMap<String, Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl BooksPane {
    pub fn new(vault: PathBuf, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search titles and folders"));
        let subscription = cx.subscribe(&search, |this: &mut Self, search, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.query = search.read(cx).value().to_string();
                this.page = 0;
                this.load_page(cx);
                cx.notify();
            }
        });
        let mut pane = BooksPane {
            vault,
            books: Vec::new(),
            positions: HashMap::new(),
            positions_seen: store::positions_revision(),
            details: HashMap::new(),
            loading: Vec::new(),
            search,
            query: String::new(),
            order_title: state.get("booksOrder").and_then(Value::as_str) == Some("title"),
            page: 0,
            width: std::rc::Rc::new(std::cell::Cell::new(px(800.))),
            _tasks: Vec::new(),
            reads: HashMap::new(),
            _subscriptions: vec![subscription],
        };
        pane.refresh(cx);
        // Books come and go with the vault (the index's events); positions
        // change as books are read (looked at when the library draws).
        // Until October 18, 2026 both were looked at every 3 s.
        let service = crate::index::IndexService::of(&pane.vault, cx);
        let books = cx.subscribe(&service, |this, _, change: &std::sync::Arc<vault_index::Change>, cx| {
            if change.initial || change.entries.iter().any(|p| vault_index::catalog::has_extension(p, "epub")) {
                this.refresh(cx);
            }
        });
        pane._subscriptions.push(books);
        pane
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let root = self.vault.clone();
        let task = cx.background_executor().spawn(async move { vault_books(&root) });
        cx.spawn(async move |this, cx| {
            let books = task.await;
            let _ = this.update(cx, |this, cx| {
                this.positions_seen = store::positions_revision();
                let positions: HashMap<String, SavedPosition> = books.iter().filter_map(|(path, _)| store::position(&this.vault, path).map(|p| (path.clone(), p))).collect();
                let same = books.len() == this.books.len() && books.iter().zip(&this.books).all(|((p, m), b)| *p == b.path && *m == b.modified);
                if same && positions == this.positions {
                    return;
                }
                this.books = books.into_iter().map(|(path, modified)| Book { name: epub::names::book_name(&path), path, modified }).collect();
                this.positions = positions;
                this.load_page(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The books matching the filter, in the chosen order.
    fn filtered(&self) -> Vec<&Book> {
        let needle = self.query.trim().to_lowercase();
        let mut books: Vec<&Book> = self.books.iter().filter(|book| book.path.to_lowercase().contains(&needle)).collect();
        let by_title = |a: &&Book, b: &&Book| natural(&a.name.title, &b.name.title);
        if self.order_title {
            books.sort_by(by_title);
        } else {
            let updated = |book: &Book| self.positions.get(&book.path).map_or(-1., |p| p.updated);
            books.sort_by(|a, b| updated(b).total_cmp(&updated(a)).then_with(|| by_title(a, b)));
        }
        books
    }

    fn reading(&self) -> Vec<&Book> {
        if !self.query.is_empty() {
            return Vec::new();
        }
        let mut list: Vec<&Book> = self.books.iter().filter(|book| self.positions.get(&book.path).is_some_and(|p| p.fraction > 0. && p.fraction < 0.99)).collect();
        list.sort_by(|a, b| self.positions[&b.path].updated.total_cmp(&self.positions[&a.path].updated));
        list.truncate(CONTINUE_COUNT);
        list
    }

    /// Loads covers and metadata for what the page shows, two at a time.
    fn load_page(&mut self, cx: &mut Context<Self>) {
        let mut wanted: Vec<(String, SystemTime)> = self.reading().iter().map(|b| (b.path.clone(), b.modified)).collect();
        let page = self.page;
        wanted.extend(self.filtered().iter().skip(page * PAGE_SIZE).take(PAGE_SIZE).map(|b| (b.path.clone(), b.modified)));
        for (path, modified) in wanted {
            if self.details.contains_key(&path) || self.loading.contains(&path) {
                continue;
            }
            let key = (self.vault.clone(), path.clone(), modified);
            if let Some(cached) = DETAILS.lock().unwrap().as_ref().and_then(|cache| cache.get(&key).cloned()) {
                self.details.insert(path, cached);
                continue;
            }
            self.loading.push(path);
        }
        self.pump(cx);
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.reads.len() >= 2 {
            return;
        }
        let Some(path) = self.loading.first().cloned() else { return };
        self.loading.remove(0);
        let root = self.vault.clone();
        let modified = self.books.iter().find(|b| b.path == path).map_or(SystemTime::UNIX_EPOCH, |b| b.modified);
        let work = cx.background_executor().spawn({
            let (root, path) = (root.clone(), path.clone());
            async move { book_details(&root, &path) }
        });
        let key = path.clone();
        let task = cx.spawn(async move |this, cx| {
            let details = work.await;
            let _ = this.update(cx, |this, cx| {
                {
                    let mut cache = DETAILS.lock().unwrap();
                    let cache = cache.get_or_insert_with(HashMap::new);
                    if cache.len() >= 100
                        && let Some(key) = cache.keys().next().cloned()
                    {
                        cache.remove(&key);
                    }
                    cache.insert((root, path.clone(), modified), details.clone());
                }
                this.reads.remove(&path);
                this.details.insert(path, details);
                this.pump(cx);
                cx.notify();
            });
        });
        self.reads.insert(key, task);
        if self.reads.len() < 2 {
            self.pump(cx);
        }
    }

    fn set_order(&mut self, title: bool, cx: &mut Context<Self>) {
        self.order_title = title;
        self.page = 0;
        let mut patch = Map::new();
        patch.insert("booksOrder".into(), Value::String(if title { "title" } else { "recent" }.into()));
        cx.emit(BooksPaneEvent::Patch(patch));
        self.load_page(cx);
        cx.notify();
    }

    /// Book cards for tests: (path, title shown, status label).
    pub fn cards(&self) -> Vec<(String, String, String)> {
        self.filtered()
            .iter()
            .map(|book| {
                let details = self.details.get(&book.path);
                let title = details.map(|d| d.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| book.name.title.clone());
                (book.path.clone(), title, status_label(self.positions.get(&book.path)))
            })
            .collect()
    }

    pub fn continue_reading(&self) -> Vec<String> {
        self.reading().iter().map(|book| book.path.clone()).collect()
    }
}

/// `localeCompare(…, { sensitivity: 'base', numeric: true })`, near enough:
/// case-insensitive, numbers by value.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| {
        let mut parts: Vec<(u8, String, u64)> = Vec::new();
        let mut digits = String::new();
        let mut text = String::new();
        for c in s.to_lowercase().chars() {
            if c.is_ascii_digit() {
                if !text.is_empty() {
                    parts.push((1, std::mem::take(&mut text), 0));
                }
                digits.push(c);
            } else {
                if !digits.is_empty() {
                    parts.push((0, String::new(), digits.parse().unwrap_or(0)));
                    digits.clear();
                }
                text.push(c);
            }
        }
        if !digits.is_empty() {
            parts.push((0, String::new(), digits.parse().unwrap_or(0)));
        }
        if !text.is_empty() {
            parts.push((1, text, 0));
        }
        parts
    };
    key(a).cmp(&key(b))
}

fn percent(position: Option<&SavedPosition>) -> i64 {
    position.map_or(0, |p| (p.fraction * 100.).round() as i64)
}

fn status_label(position: Option<&SavedPosition>) -> String {
    match position {
        None => "New".into(),
        Some(_) if percent(position) >= 99 => "Finished".into(),
        Some(_) => format!("{}%", percent(position)),
    }
}

/// `colorOf`: a stable fallback colour per path (`.book-color-0`…`4` in
/// epub.css, as OKLCH).
fn cover_color(path: &str) -> note_model::palette::Color {
    let hash = path.encode_utf16().fold(0u32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit as u32));
    match hash % 5 {
        0 => oklch(0.4025, 0.114, 18.95),
        1 => oklch(0.4554, 0.0839, 241.12),
        2 => oklch(0.4598, 0.0628, 161.77),
        3 => oklch(0.4664, 0.076, 67.45),
        _ => oklch(0.4564, 0.0582, 287.67),
    }
}

impl Render for BooksPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.positions_seen != store::positions_revision() {
            self.positions_seen = store::positions_revision();
            self.refresh(cx);
        }
        let k = crate::appearance::colors(cx).clone();
        let (text, muted, surface, border, accent_soft, hover) = (k[Var::Text], k[Var::Muted], k[Var::NoteSurface], k[Var::Border], k[Var::AccentSoft], k[Var::Hover]);
        let width = f32::from(self.width.get());
        let narrow = width <= 560.;
        let pad = if narrow { 20. } else { 32. };
        let total = self.books.len();
        let filtered: Vec<(String, epub::names::BookName)> = self.filtered().iter().map(|b| (b.path.clone(), b.name.clone())).collect();
        let pages = filtered.len().div_ceil(PAGE_SIZE).max(1);
        let page = self.page.min(pages - 1);
        let reading: Vec<(String, epub::names::BookName)> = if page == 0 { self.reading().iter().map(|b| (b.path.clone(), b.name.clone())).collect() } else { Vec::new() };
        let shown = |path: &str, name: &epub::names::BookName, this: &Self| {
            let details = this.details.get(path).cloned().unwrap_or_default();
            let title = if details.title.is_empty() { name.title.clone() } else { details.title.clone() };
            let author = if details.author.is_empty() { name.author.clone() } else { details.author.clone() };
            (title, author, details.cover)
        };
        let cover = |path: &str, title: &str, author: &str, image: Option<Arc<RenderImage>>, small: bool| -> AnyElement {
            match image {
                Some(image) => div().size_full().flex().items_end().justify_center().child(img(ImageSource::Render(image)).max_w_full().max_h_full().rounded(px(3.)).shadow_md()).into_any_element(),
                None => {
                    let color = cover_color(path);
                    let dark = super::colors::mix_oklab(color, 0.45, note_model::palette::Color { r: 0., g: 0., b: 0., a: 1. });
                    div()
                        .size_full()
                        .rounded(px(3.))
                        .shadow_md()
                        .bg(linear_gradient(155., linear_color_stop(hsla(color), 0.), linear_color_stop(hsla(dark), 1.)))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .gap(px(if small { 4. } else { 16. }))
                        .pt(px(if small { 8. } else { 22. }))
                        .pb(px(if small { 8. } else { 20. }))
                        .pl(px(if small { 9. } else { 22. }))
                        .pr(px(if small { 6. } else { 16. }))
                        .text_color(gpui_kit::white())
                        .overflow_hidden()
                        .child(div().font_family("Georgia").font_weight(FontWeight::SEMIBOLD).text_size(px(if small { 10. } else { 18. })).line_height(relative(1.25)).line_clamp(if small { 4 } else { 6 }).child(title.to_owned()))
                        .when(!small && !author.is_empty(), |this| this.child(div().text_size(px(12.5)).line_height(relative(1.4)).opacity(0.88).line_clamp(3).child(author.to_owned())))
                        .into_any_element()
                }
            }
        };
        let meter = |p: i64| div().w(px(44.)).h(px(3.)).rounded(px(2.)).bg(hsla(note_model::palette::Color { a: 0.28, ..muted_color(&k) })).overflow_hidden().child(div().h_full().w(relative(p.max(3) as f32 / 100.)).bg(muted));
        let open = open_listener;
        // The shelf: `repeat(auto-fill, minmax(min(150px, 100%), 1fr))`.
        let gap_x = if narrow { 18. } else { 28. };
        let min = if narrow { 120. } else { 150. };
        let inner = (width - 2. * pad).max(min);
        let columns = (((inner + gap_x) / (min + gap_x)).floor() as usize).max(1);
        let card_width = ((inner - gap_x * (columns - 1) as f32) / columns as f32).min(200.);
        let continue_section = (!reading.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .child(div().mb(px(16.)).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Continue reading"))
                .child(div().flex().flex_wrap().gap(px(14.)).children(reading.iter().map(|(path, name)| {
                    let (title, author, image) = shown(path, name, self);
                    let position = self.positions.get(path).cloned();
                    let p = percent(position.as_ref());
                    div()
                        .id(SharedString::from(format!("continue-{path}")))
                        .w(px(((inner - 28.) / 3.).max(250.).min(inner)))
                        .flex()
                        .items_end()
                        .gap(px(14.))
                        .pt(px(14.))
                        .pr(px(16.))
                        .pb(px(14.))
                        .pl(px(14.))
                        .rounded(px(10.))
                        .bg(hsla(super::colors::mix_oklab(text_color(&k), 0.04, surface_color(&k))))
                        .hover(|s| s.bg(hsla(super::colors::mix_oklab(text_color(&k), 0.07, surface_color(&k)))))
                        .cursor_pointer()
                        .child(div().w(px(64.)).h(px(96.)).flex_none().child(cover(path, &title, &author, image, true)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .pb(px(2.))
                                .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).line_height(relative(1.35)).line_clamp(2).child(title))
                                .when(!author.is_empty(), |this| this.child(div().text_size(px(12.)).text_color(muted).overflow_hidden().text_ellipsis().whitespace_nowrap().child(author)))
                                .when_some(position.as_ref().map(|p| p.chapter.clone()).filter(|c| !c.is_empty()), |this, chapter| this.child(div().text_size(px(12.)).italic().text_color(muted).overflow_hidden().text_ellipsis().whitespace_nowrap().child(chapter)))
                                .child(div().mt(px(8.)).flex().items_center().gap(px(8.)).text_size(px(12.)).text_color(muted).child(meter(p).flex_1().max_w(px(160.))).child(format!("{p}%"))),
                        )
                        .on_click(open(path.clone(), cx))
                })))
        });
        let shelf = div().flex().flex_wrap().gap_x(px(gap_x)).gap_y(px(if narrow { 28. } else { 36. })).children(filtered.iter().skip(page * PAGE_SIZE).take(PAGE_SIZE).map(|(path, name)| {
            let (title, author, image) = shown(path, name, self);
            let position = self.positions.get(path).cloned();
            let p = percent(position.as_ref());
            div()
                .w(px(card_width))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .id(SharedString::from(format!("book-{path}")))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .cursor_pointer()
                        .tooltip({
                            let tip = format!("{title}{}\n{path}", if author.is_empty() { String::new() } else { format!("\n{author}") });
                            move |window, cx| Tooltip::new(tip.clone()).build(window, cx)
                        })
                        .child(div().w_full().h(px(card_width * 1.5)).child(cover(path, &title, &author, image, false)))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).line_height(relative(1.4)).line_clamp(2).child(title.clone()))
                                .when(!author.is_empty(), |this| this.child(div().text_size(px(12.)).text_color(muted).overflow_hidden().text_ellipsis().whitespace_nowrap().child(author.clone()))),
                        )
                        .on_click(open(path.clone(), cx)),
                )
                .child(match position {
                    None => div().w_auto().px(px(7.)).rounded_full().bg(accent_soft).text_color(text).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).child("NEW").into_any_element(),
                    Some(_) if p >= 99 => div().text_size(px(12.)).text_color(muted).child("Finished").into_any_element(),
                    Some(_) => div().flex().items_center().gap(px(8.)).text_size(px(12.)).text_color(muted).child(meter(p)).child(format!("{p}%")).into_any_element(),
                })
        }));
        let empty = filtered.is_empty().then(|| {
            div()
                .min_h(px(250.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .text_center()
                .child(icons::icon("book-open", 32., muted))
                .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(if self.query.is_empty() { "Your library starts here" } else { "No matching books" }))
                .child(div().max_w(px(360.)).text_color(muted).line_height(relative(1.6)).child(if self.query.is_empty() { "Add an EPUB file anywhere in your vault. Open it here or from Files to start reading." } else { "Try another title or folder." }))
        });
        let order = |label: &'static str, title: bool, cx: &mut Context<Self>| {
            let checked = self.order_title == title;
            div()
                .id(label)
                .px(px(11.))
                .py(px(4.))
                .rounded(px(6.))
                .text_size(px(12.))
                .cursor_pointer()
                .text_color(if checked { text } else { muted })
                .when(checked, |this| this.bg(surface).font_weight(FontWeight::SEMIBOLD).shadow_sm())
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_order(title, cx)))
        };
        let width_cell = self.width.clone();
        div()
            .id("books-pane")
            .size_full()
            .flex()
            .flex_col()
            .bg(surface)
            .text_color(text)
            .child(canvas(move |bounds, _, _| width_cell.set(bounds.size.width), |_, _, _, _| {}).absolute().size_full())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x(px(20.))
                    .gap_y(px(12.))
                    .pt(px(if narrow { 20. } else { 26. }))
                    .px(px(pad))
                    .pb(px(if narrow { 12. } else { 14. }))
                    .child(div().flex().items_baseline().gap(px(10.)).child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child("Books")).when(total > 0, |this| this.child(div().text_size(px(13.)).text_color(muted).child(total.to_string()))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .when(narrow, |this| this.w_full())
                            .child(div().w(px(260.)).when(narrow, |this| this.flex_1()).child(Input::new(&self.search).prefix(icons::icon("search", 15., muted)).cleanable(true)))
                            .child(div().flex().p(px(2.)).gap(px(2.)).rounded(px(8.)).bg(hover).child(order("Recent", false, cx)).child(order("Title", true, cx))),
                    ),
            )
            .child(
                div()
                    .id("books-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pt(px(12.))
                    .px(px(pad))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(36.))
                    .children(continue_section)
                    .child(div().flex().flex_col().when(!reading.is_empty(), |this| this.child(div().mb(px(16.)).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("All books"))).child(shelf).children(empty)),
            )
            .when(pages > 1, |this| {
                this.child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .py(px(10.))
                        .px(px(pad))
                        .border_t_1()
                        .border_color(border)
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(format!("{} {}", filtered.len(), if filtered.len() == 1 { "book" } else { "books" }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(icons::button("books-previous", "chevron-left", icons::DEFAULT, icons::boxes::ICON_BUTTON, muted).disabled(page == 0).on_click(cx.listener(|this, _, _, cx| {
                                    this.page = this.page.saturating_sub(1);
                                    this.load_page(cx);
                                    cx.notify();
                                })))
                                .child(format!("{} / {pages}", page + 1))
                                .child(icons::button("books-next", "chevron-right", icons::DEFAULT, icons::boxes::ICON_BUTTON, muted).disabled(page + 1 >= pages).on_click(cx.listener(|this, _, _, cx| {
                                    this.page += 1;
                                    this.load_page(cx);
                                    cx.notify();
                                }))),
                        ),
                )
            })
    }
}

/// Opens a book on click, keeping its tab (`openNote(path, { ...linkOptions(event), keep: true })`).
fn open_listener(path: String, cx: &mut Context<BooksPane>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |_, event: &ClickEvent, _, cx| {
        let options = crate::workspace::LinkOptions { keep: true, ..crate::workspace::LinkOptions::from_modifiers(event.modifiers()) };
        cx.emit(BooksPaneEvent::Open { path: path.clone(), options });
    })
}

fn muted_color(k: &crate::appearance::Colors) -> note_model::palette::Color {
    k.palette().get(Var::Muted).unwrap_or(note_model::palette::Color::TRANSPARENT)
}

fn text_color(k: &crate::appearance::Colors) -> note_model::palette::Color {
    k.palette().get(Var::Text).unwrap_or(note_model::palette::Color::WHITE)
}

fn surface_color(k: &crate::appearance::Colors) -> note_model::palette::Color {
    k.palette().get(Var::NoteSurface).unwrap_or(note_model::palette::Color::TRANSPARENT)
}
