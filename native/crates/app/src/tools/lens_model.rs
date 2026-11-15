//! The ⌘K palette's search results as data (the Lens design,
//! docs/design/launcher; docs/search.md): which kinds there are, how the
//! rows are grouped and capped, and where each line sits, so the list can
//! be drawn without virtualizing and the selection can glide between rows.
//!
//! - **Kinds:** All, Pages, Meaning (notes near the query in meaning,
//!   `crate::embeddings`, when Search by meaning is on), Blocks, Drawings (drawings and artboards: notes
//!   the index knows as drawings), Web (history and bookmarks), Chats (their
//!   titles and messages, `chat_store::search`) and Applets.
//! - **All** shows Pages, By meaning (less the pages already listed),
//!   Drawings & boards, Blocks, Web and Applets, each capped
//!   ([`Kind::cap`]); a capped group ends with a "Show all N" row that
//!   switches to its kind.
//! - **A kind** shows only its rows, uncapped (the index returns at most
//!   100 of each).
//! - **Nothing typed:** recent notes and a few applets.

use note_model::search::{ResultKind, SearchHit};

/// The kinds of result, in the kind bar's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    All,
    Pages,
    Meaning,
    Blocks,
    Visual,
    Web,
    Chats,
    Applets,
}

impl Kind {
    pub const ALL: [Kind; 8] = [Kind::All, Kind::Pages, Kind::Meaning, Kind::Blocks, Kind::Visual, Kind::Web, Kind::Chats, Kind::Applets];

    /// The kind bar's label.
    pub fn label(self) -> &'static str {
        match self {
            Kind::All => "All",
            Kind::Pages => "Pages",
            Kind::Meaning => "Meaning",
            Kind::Blocks => "Blocks",
            Kind::Visual => "Drawings",
            Kind::Web => "Web",
            Kind::Chats => "Chats",
            Kind::Applets => "Applets",
        }
    }

    /// The heading of its group in All.
    pub fn group(self) -> &'static str {
        match self {
            Kind::All => "Results",
            Kind::Pages => "Pages",
            Kind::Meaning => "By meaning",
            Kind::Blocks => "Blocks",
            Kind::Visual => "Drawings & boards",
            Kind::Web => "Web",
            Kind::Chats => "Chats",
            Kind::Applets => "Applets",
        }
    }

    /// The noun for a Show all row: "Show all 14 pages".
    pub fn noun(self) -> &'static str {
        match self {
            Kind::All => "results",
            Kind::Pages => "pages",
            Kind::Meaning => "notes by meaning",
            Kind::Blocks => "blocks",
            Kind::Visual => "drawings",
            Kind::Web => "web pages",
            Kind::Chats => "chats",
            Kind::Applets => "applets",
        }
    }

    /// How many rows its group shows in All.
    pub fn cap(self) -> usize {
        match self {
            Kind::All => usize::MAX,
            Kind::Pages => 6,
            Kind::Meaning => 6,
            Kind::Visual => 4,
            Kind::Blocks => 20,
            Kind::Web => 4,
            Kind::Chats => 4,
            Kind::Applets => 4,
        }
    }

    /// Its key in the palette's session memory.
    pub fn id(self) -> &'static str {
        match self {
            Kind::All => "all",
            Kind::Pages => "pages",
            Kind::Meaning => "meaning",
            Kind::Blocks => "blocks",
            Kind::Visual => "drawings",
            Kind::Web => "web",
            Kind::Chats => "chats",
            Kind::Applets => "applets",
        }
    }

    pub fn from_id(id: &str) -> Kind {
        Kind::ALL.into_iter().find(|k| k.id() == id).unwrap_or(Kind::All)
    }

    /// What the index is asked for: Pages and Drawings skip blocks, Blocks
    /// skips pages, the rest want both.
    pub fn result_kind(self) -> ResultKind {
        match self {
            Kind::Pages | Kind::Visual | Kind::Meaning => ResultKind::Pages,
            Kind::Blocks => ResultKind::Blocks,
            Kind::All | Kind::Web | Kind::Chats | Kind::Applets => ResultKind::All,
        }
    }

    /// The next kind (Tab) or the previous (⇧Tab), wrapping.
    pub fn cycled(self, step: isize) -> Kind {
        let at = Kind::ALL.iter().position(|k| *k == self).unwrap_or(0) as isize;
        Kind::ALL[(at + step).rem_euclid(Kind::ALL.len() as isize) as usize]
    }
}

/// Which of the theme's colours a kind of row takes (`Look::hue`): the
/// palette has no colours of its own (Macklin, October 22, 2026: "should
/// match the theme colors, not have its own theme").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Accent,
    Warning,
    Info,
    Success,
}

/// Each kind's colour (previews and tab tiles): pages and chat the accent,
/// drawings and code the warning colour, the web and books the info
/// colour, applets and Today the success colour.
pub mod hue {
    use super::Tint;
    pub const PAGE: Tint = Tint::Accent;
    pub const DRAWING: Tint = Tint::Warning;
    pub const WEB: Tint = Tint::Info;
    pub const APPLET: Tint = Tint::Success;
    pub const CHAT: Tint = Tint::Accent;
    pub const TODAY: Tint = Tint::Success;
    pub const BOOK: Tint = Tint::Info;
    pub const CODE: Tint = Tint::Warning;
}

/// A web page from history or bookmarks.
#[derive(Clone, Debug, PartialEq)]
pub struct WebHit {
    pub url: String,
    pub title: String,
    pub bookmarked: bool,
}

/// A chat the chat index found: by its title, or a message (with its snippet).
#[derive(Clone, Debug, PartialEq)]
pub struct ChatHit {
    pub thread: String,
    pub title: String,
    pub message: Option<String>,
    pub snippet: String,
    pub at: i64,
    /// The chat link it opens (`brain-chat:` or `brain-chat-message:`).
    pub href: String,
}

/// One row.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// Today's dashboard: not listed since October 22, 2026 (Macklin:
    /// "remove the today"); its preview stays with `lens::PREVIEW`.
    #[allow(dead_code)]
    Today,
    Page(SearchHit),
    Drawing(SearchHit),
    Block(SearchHit),
    /// A note near the query in meaning: its title, the nearest passage as
    /// `text`, and the passage's start as `position`.
    Meaning(SearchHit),
    Web(WebHit),
    Chat(ChatHit),
    Applet(&'static str),
    /// Switches the kind bar to a kind holding more than All shows.
    ShowAll(Kind, usize),
}

impl Item {
    pub fn kind(&self) -> Kind {
        match self {
            Item::Today => Kind::All,
            Item::Page(_) => Kind::Pages,
            Item::Drawing(_) => Kind::Visual,
            Item::Block(_) => Kind::Blocks,
            Item::Meaning(_) => Kind::Meaning,
            Item::Web(_) => Kind::Web,
            Item::Chat(_) => Kind::Chats,
            Item::Applet(_) => Kind::Applets,
            Item::ShowAll(kind, _) => *kind,
        }
    }
}

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Notes by name, best first, without drawings.
    pub pages: Vec<SearchHit>,
    /// Drawings and artboards by name, best first.
    pub drawings: Vec<SearchHit>,
    pub blocks: Vec<SearchHit>,
    /// Notes by meaning, nearest first.
    pub meaning: Vec<SearchHit>,
    pub web: Vec<WebHit>,
    pub chats: Vec<ChatHit>,
    pub applets: Vec<&'static str>,
    /// Every page the index matched (drawings included) and every block,
    /// beyond the rows returned.
    pub page_count: usize,
    pub block_count: usize,
}

impl Found {
    /// How many each kind holds: the index's counts where it gives them
    /// (pages are its count less the drawings among the rows returned).
    pub fn count(&self, kind: Kind) -> usize {
        match kind {
            Kind::All => Kind::ALL[1..].iter().map(|k| self.count(*k)).sum(),
            Kind::Pages => self.page_count.saturating_sub(self.drawings.len()).max(self.pages.len()),
            Kind::Visual => self.drawings.len(),
            Kind::Meaning => self.meaning.len(),
            Kind::Blocks => self.block_count.max(self.blocks.len()),
            Kind::Web => self.web.len(),
            Kind::Chats => self.chats.len(),
            Kind::Applets => self.applets.len(),
        }
    }

    fn items(&self, kind: Kind) -> Vec<Item> {
        match kind {
            Kind::All => Vec::new(),
            Kind::Pages => self.pages.iter().cloned().map(Item::Page).collect(),
            Kind::Visual => self.drawings.iter().cloned().map(Item::Drawing).collect(),
            Kind::Blocks => self.blocks.iter().cloned().map(Item::Block).collect(),
            Kind::Meaning => self.meaning.iter().cloned().map(Item::Meaning).collect(),
            Kind::Web => self.web.iter().cloned().map(Item::Web).collect(),
            Kind::Chats => self.chats.iter().cloned().map(Item::Chat).collect(),
            Kind::Applets => self.applets.iter().map(|id| Item::Applet(id)).collect(),
        }
    }
}

/// A line of the list: a group's heading or a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Header { label: String, count: Option<usize> },
    Row { item: Item, top: bool },
}

/// Heights of the lines (px), fixed so the list can place the selection
/// without measuring: a heading, a row (a 34 px tile, title and subtitle),
/// the Top hit's larger tile with its action chips.
pub const HEADER_HEIGHT: f32 = 26.;
pub const ROW_HEIGHT: f32 = 42.;
pub const TOP_HEIGHT: f32 = 70.;

impl Line {
    pub fn height(&self) -> f32 {
        match self {
            Line::Header { .. } => HEADER_HEIGHT,
            Line::Row { top: true, .. } => TOP_HEIGHT,
            Line::Row { .. } => ROW_HEIGHT,
        }
    }

    pub fn item(&self) -> Option<&Item> {
        match self {
            Line::Row { item, .. } => Some(item),
            Line::Header { .. } => None,
        }
    }
}

/// The lines for a query's results in `kind`.
pub fn arrange(found: &Found, kind: Kind) -> Vec<Line> {
    let mut lines = Vec::new();
    if kind != Kind::All {
        let items = found.items(kind);
        if !items.is_empty() {
            lines.push(Line::Header { label: kind.group().into(), count: Some(found.count(kind)) });
        }
        lines.extend(items.into_iter().map(|item| Line::Row { item, top: false }));
        return lines;
    }
    let pages_shown: Vec<&str> = found.pages.iter().take(Kind::Pages.cap()).map(|h| h.path.as_str()).collect();
    for group in [Kind::Pages, Kind::Meaning, Kind::Visual, Kind::Blocks, Kind::Web, Kind::Chats, Kind::Applets] {
        let mut items = found.items(group);
        let mut count = found.count(group);
        if group == Kind::Meaning {
            // A note already listed by name isn't listed again.
            items.retain(|item| !matches!(item, Item::Meaning(h) if pages_shown.contains(&h.path.as_str())));
            count = items.len();
        }
        if items.is_empty() {
            continue;
        }
        lines.push(Line::Header { label: group.group().into(), count: Some(count) });
        let shown = items.len().min(group.cap());
        lines.extend(items.into_iter().take(shown).map(|item| Line::Row { item, top: false }));
        if count > shown {
            lines.push(Line::Row { item: Item::ShowAll(group, found.count(group)), top: false });
        }
    }
    lines
}

/// The lines with nothing typed: recent notes, then applets; a kind shows
/// only its own. (Today and the Top hit were left out on October 22, 2026,
/// with the preview: Macklin, "remove the today and top hit".)
pub fn arrange_empty(recent: Vec<Item>, applets: Vec<&'static str>, kind: Kind) -> Vec<Line> {
    let mut lines = Vec::new();
    let recent: Vec<Item> = recent.into_iter().filter(|item| kind == Kind::All || item.kind() == kind).collect();
    if !recent.is_empty() && matches!(kind, Kind::All | Kind::Pages | Kind::Visual) {
        lines.push(Line::Header { label: "Recent".into(), count: None });
        lines.extend(recent.into_iter().map(|item| Line::Row { item, top: false }));
    }
    if matches!(kind, Kind::All | Kind::Applets) && !applets.is_empty() {
        let shown = if kind == Kind::All { 3 } else { applets.len() };
        lines.push(Line::Header { label: "Applets".into(), count: None });
        lines.extend(applets.into_iter().take(shown).map(|id| Line::Row { item: Item::Applet(id), top: false }));
    }
    lines
}

/// Each line's top edge, and the list's whole height.
pub fn offsets(lines: &[Line]) -> (Vec<f32>, f32) {
    let mut at = 0.;
    let mut tops = Vec::with_capacity(lines.len());
    for line in lines {
        tops.push(at);
        at += line.height();
    }
    (tops, at)
}

/// The indices of the lines that are rows (what ↑↓ step through).
pub fn rows(lines: &[Line]) -> Vec<usize> {
    lines.iter().enumerate().filter(|(_, line)| line.item().is_some()).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{Found, Item, Kind, Line, WebHit, arrange, arrange_empty, offsets, rows};
    use note_model::search::{HitKind, SearchHit};

    fn hit(kind: HitKind, path: &str) -> SearchHit {
        SearchHit { kind, path: path.into(), title: path.trim_end_matches(".md").into(), text: String::new(), position: 0, score: 0 }
    }

    fn found(pages: usize, drawings: usize, blocks: usize, web: usize, applets: usize) -> Found {
        Found {
            pages: (0..pages).map(|i| hit(HitKind::Page, &format!("p{i}.md"))).collect(),
            drawings: (0..drawings).map(|i| hit(HitKind::Page, &format!("d{i}.md"))).collect(),
            blocks: (0..blocks).map(|i| hit(HitKind::Block, &format!("b{i}.md"))).collect(),
            web: (0..web).map(|i| WebHit { url: format!("https://w{i}.org"), title: format!("W{i}"), bookmarked: false }).collect(),
            chats: Vec::new(),
            meaning: Vec::new(),
            applets: ["tasks", "drawing", "chat", "files", "graph"][..applets].to_vec(),
            page_count: pages + drawings,
            block_count: blocks,
        }
    }

    fn shape(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|line| match line {
                Line::Header { label, count } => format!("# {label}{}", count.map(|c| format!(" {c}")).unwrap_or_default()),
                Line::Row { item, top } => {
                    let name = match item {
                        Item::Today => "today".to_owned(),
                        Item::Page(h) | Item::Drawing(h) | Item::Block(h) | Item::Meaning(h) => h.path.clone(),
                        Item::Web(w) => w.title.clone(),
                        Item::Chat(c) => c.title.clone(),
                        Item::Applet(id) => (*id).to_owned(),
                        Item::ShowAll(kind, n) => format!("all {} {n}", kind.id()),
                    };
                    if *top { format!("top {name}") } else { name }
                }
            })
            .collect()
    }

    #[test]
    fn all_lists_the_groups_in_order_with_no_top_hit() {
        let lines = arrange(&found(2, 1, 1, 1, 1), Kind::All);
        assert_eq!(
            shape(&lines),
            [
                "# Pages 2",
                "p0.md",
                "p1.md",
                "# Drawings & boards 1",
                "d0.md",
                "# Blocks 1",
                "b0.md",
                "# Web 1",
                "W0",
                "# Applets 1",
                "tasks"
            ]
        );
    }

    #[test]
    fn meaning_follows_pages_without_the_pages_listed() {
        let mut f = found(2, 0, 1, 0, 0);
        f.meaning = ["p1.md", "m0.md", "m1.md"].iter().map(|p| hit(HitKind::Block, p)).collect();
        assert_eq!(
            shape(&arrange(&f, Kind::All)),
            ["# Pages 2", "p0.md", "p1.md", "# By meaning 2", "m0.md", "m1.md", "# Blocks 1", "b0.md"]
        );
        assert_eq!(shape(&arrange(&f, Kind::Meaning)), ["# By meaning 3", "p1.md", "m0.md", "m1.md"]);
    }

    #[test]
    fn all_caps_each_group_and_offers_the_rest() {
        let lines = arrange(&found(10, 0, 25, 6, 5), Kind::All);
        let shape = shape(&lines);
        assert_eq!(shape.iter().filter(|s| s.starts_with('p') && s.ends_with(".md")).count(), 6);
        assert!(shape.contains(&"# Pages 10".to_owned()));
        assert!(shape.contains(&"all pages 10".to_owned()));
        assert_eq!(shape.iter().filter(|s| s.starts_with('b')).count(), 20);
        assert!(shape.contains(&"all blocks 25".to_owned()));
        assert!(shape.contains(&"all web 6".to_owned()));
        assert!(shape.contains(&"all applets 5".to_owned()));
        // Nothing more than the caps: no Show all for a group that fits.
        let small = arrange(&found(3, 0, 2, 0, 0), Kind::All);
        assert!(!shape_has_show_all(&small));
    }

    fn shape_has_show_all(lines: &[Line]) -> bool {
        lines.iter().any(|l| matches!(l, Line::Row { item: Item::ShowAll(..), .. }))
    }

    #[test]
    fn drawings_group_without_pages_and_a_kind_is_uncapped() {
        let lines = arrange(&found(0, 2, 0, 0, 0), Kind::All);
        assert_eq!(shape(&lines), ["# Drawings & boards 2", "d0.md", "d1.md"]);
        let blocks = arrange(&found(3, 0, 40, 0, 0), Kind::Blocks);
        assert_eq!(blocks.len(), 41);
        assert_eq!(shape(&blocks)[0], "# Blocks 40");
        assert!(arrange(&found(0, 0, 0, 0, 0), Kind::Pages).is_empty());
    }

    #[test]
    fn counts_split_drawings_from_pages() {
        let mut f = found(3, 2, 5, 1, 2);
        f.page_count = 40;
        f.block_count = 300;
        assert_eq!(f.count(Kind::Pages), 38);
        assert_eq!(f.count(Kind::Visual), 2);
        assert_eq!(f.count(Kind::Blocks), 300);
        assert_eq!(f.count(Kind::All), 38 + 2 + 300 + 1 + 2);
    }

    #[test]
    fn nothing_typed_lists_recent_notes_and_applets() {
        let recent = vec![Item::Page(hit(HitKind::Page, "a.md")), Item::Drawing(hit(HitKind::Page, "sketch.md"))];
        let lines = arrange_empty(recent.clone(), vec!["tasks", "drawing", "chat", "files"], Kind::All);
        assert_eq!(shape(&lines), ["# Recent", "a.md", "sketch.md", "# Applets", "tasks", "drawing", "chat"]);
        assert_eq!(shape(&arrange_empty(recent.clone(), vec!["tasks"], Kind::Visual)), ["# Recent", "sketch.md"]);
        assert!(arrange_empty(recent, vec!["tasks"], Kind::Blocks).is_empty());
    }

    #[test]
    fn offsets_and_rows_follow_line_heights() {
        let lines = arrange(&found(2, 0, 0, 0, 0), Kind::All);
        let (tops, total) = offsets(&lines);
        assert_eq!(tops, [0., super::HEADER_HEIGHT, super::HEADER_HEIGHT + super::ROW_HEIGHT]);
        assert_eq!(total, super::HEADER_HEIGHT + 2. * super::ROW_HEIGHT);
        assert_eq!(rows(&lines), [1, 2]);
    }

    #[test]
    fn kinds_cycle_and_round_trip() {
        assert_eq!(Kind::All.cycled(1), Kind::Pages);
        assert_eq!(Kind::All.cycled(-1), Kind::Applets);
        assert_eq!(Kind::Web.cycled(1), Kind::Chats);
        assert_eq!(Kind::Applets.cycled(1), Kind::All);
        for kind in Kind::ALL {
            assert_eq!(Kind::from_id(kind.id()), kind);
        }
        assert_eq!(Kind::from_id("nonsense"), Kind::All);
    }
}
