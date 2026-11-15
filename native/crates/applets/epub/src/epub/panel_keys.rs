//! The reader's panels by keyboard (docs/keymaps.md → Readers), in both
//! modes, beyond the page keys of `view` and `vim`:
//!
//! - **The drawer** (⇥ opens the contents and closes the drawer; `Space e
//!   n` the notes): ↑ ↓ (`j` `k`) choose a row, Home End (`gg` `G`), ← →
//!   (`h` `l`) the Contents, Bookmarks and Notes tabs, ↵ goes to the row's
//!   place, ⌫ (`D`) removes a bookmark, ⌘↵ (`o`) shows a bookmark or a
//!   highlight in its note. The cursor opens on the chapter being read.
//! - **Reader settings** (`Space e ,`; Commands): ↑ ↓ (`j` `k`) choose a
//!   setting, ← → (`h` `l`) change it, ↵ switches or presses it.
//! - **The toolbar's other buttons:** ⌘D (`Space e b`) the bookmark,
//!   `Space e r` reading aloud, `Space e h` the highlights note.
//! - **Hints** (Vim mode's `f`): every control in the reader by its label,
//!   and the links and highlights on the page (a link is followed, a
//!   highlight's editor opens).
//!
//! The pane's key context gains `EpubPanel` and `EpubDrawer` or
//! `EpubSettings` while one is open, so the page keys (`j` `k`, `gg` `G`)
//! stand aside for the panel's.

use super::panels::{FONTS, THEMES};
use super::{EpubPane, SidebarTab};
use crate::hints::{HintAction, NativeHints};
use crate::vim_mode::EditorKey;
use epub::preferences::{ColumnWidth, Contrast, LineSpacing, Spread};
use epub_engine::Target;
use gpui_kit::*;

actions!(
    epub_pane,
    [
        DrawerDown,
        DrawerUp,
        DrawerFirst,
        DrawerLast,
        DrawerOpen,
        DrawerNextTab,
        DrawerPreviousTab,
        DrawerRemove,
        DrawerShowInNote,
        ToggleSettings,
        SettingDown,
        SettingUp,
        SettingLess,
        SettingMore,
        SettingPress,
        ReadAloud,
        OpenHighlightsNote,
        Hints
    ]
);

/// The panels' keyboard state (`EpubPane::panel`).
#[derive(Default)]
pub struct PanelKeys {
    /// The drawer's cursor: an index into `drawer_rows`.
    pub drawer: Option<usize>,
    /// The settings' cursor.
    pub setting: Option<Setting>,
    pub drawer_scroll: ScrollHandle,
    pub settings_scroll: ScrollHandle,
    pub reveal: super::keys::Reveal,
    pub hints: Option<NativeHints>,
}

/// A row of the drawer, as its tab lists them.
#[derive(Clone, Debug)]
pub enum DrawerRow {
    /// A contents entry: its target, if it has one.
    Chapter(Option<String>),
    Bookmark(epub::annotations::ReaderBookmark),
    Highlight(epub::annotations::ReaderHighlight),
}

/// A row of the settings, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Reset,
    Size,
    Theme,
    Font,
    Bionic,
    Strength,
    More,
    Spread,
    Width,
    Lines,
    Paragraphs,
    Contrast,
    Justify,
}

const TABS: [SidebarTab; 3] = [SidebarTab::Contents, SidebarTab::Bookmarks, SidebarTab::Notes];

/// `list[i]` moved by `by`, kept in the list.
fn stepped<T: Copy + PartialEq>(list: &[T], value: T, by: i32) -> T {
    let at = list.iter().position(|v| *v == value).unwrap_or(0) as i32;
    list[(at + by).clamp(0, list.len() as i32 - 1) as usize]
}

impl EpubPane {
    /// The pane's key context: the panel open adds its words.
    pub(super) fn key_context(&self) -> &'static str {
        if self.settings_open {
            "EpubPane EpubPanel EpubSettings"
        } else if self.sidebar().is_some() {
            "EpubPane EpubPanel EpubDrawer"
        } else {
            "EpubPane"
        }
    }

    // ---- the drawer ----

    /// The rows of the drawer's tab, in the order it draws them.
    pub(super) fn drawer_rows(&self, tab: SidebarTab) -> Vec<DrawerRow> {
        match tab {
            SidebarTab::Contents => {
                fn walk(items: &[epub::package::TocItem], out: &mut Vec<DrawerRow>) {
                    for item in items {
                        out.push(DrawerRow::Chapter(item.href.clone()));
                        walk(&item.subitems, out);
                    }
                }
                let mut rows = Vec::new();
                walk(self.opened.as_ref().map(|o| o.toc.as_slice()).unwrap_or_default(), &mut rows);
                rows
            }
            SidebarTab::Bookmarks => self.bookmarks().into_iter().map(DrawerRow::Bookmark).collect(),
            SidebarTab::Notes => self.listed_highlights().into_iter().map(DrawerRow::Highlight).collect(),
        }
    }

    /// The drawer row the cursor is on, while the reader has the keys.
    pub(super) fn drawer_cursor(&self, window: &Window) -> Option<usize> {
        self.focus.is_focused(window).then_some(self.panel.drawer).flatten()
    }

    /// Where the cursor starts in a tab: the chapter being read, or the top.
    fn drawer_start(&self, tab: SidebarTab) -> Option<usize> {
        if tab != SidebarTab::Contents {
            return (!self.drawer_rows(tab).is_empty()).then_some(0);
        }
        let current = self.current().map(|s| s.info.chapter.clone()).unwrap_or_default();
        fn walk(items: &[epub::package::TocItem], current: &str, at: &mut usize) -> Option<usize> {
            for item in items {
                if !item.label.is_empty() && item.label == current {
                    return Some(*at);
                }
                *at += 1;
                if let Some(found) = walk(&item.subitems, current, at) {
                    return Some(found);
                }
            }
            None
        }
        let toc = self.opened.as_ref().map(|o| o.toc.as_slice()).unwrap_or_default();
        walk(toc, &current, &mut 0).or((!toc.is_empty()).then_some(0))
    }

    /// Opens the drawer on `tab` from the keyboard, its cursor placed; or
    /// closes it when that tab shows.
    pub(super) fn toggle_drawer(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar() == Some(tab) {
            self.set_sidebar(None, cx);
            return;
        }
        self.settings_open = false;
        self.set_sidebar(Some(tab), cx);
        self.panel.drawer = self.drawer_start(tab);
        self.panel.reveal.request();
        window.focus(&self.focus, cx);
    }

    fn drawer_step(&mut self, step: i64, cx: &mut Context<Self>) {
        let Some(tab) = self.sidebar() else { return };
        let count = self.drawer_rows(tab).len();
        if count == 0 {
            return;
        }
        let last = count as i64 - 1;
        self.panel.drawer = Some(match (step, self.panel.drawer) {
            (i64::MIN, _) => 0,
            (i64::MAX, _) => count - 1,
            (step, Some(at)) => (at as i64 + step).clamp(0, last) as usize,
            (step, None) => {
                if step > 0 {
                    0
                } else {
                    count - 1
                }
            }
        });
        self.panel.reveal.request();
        cx.notify();
    }

    fn drawer_tab(&mut self, by: i32, cx: &mut Context<Self>) {
        let Some(tab) = self.sidebar() else { return };
        let next = stepped(&TABS, tab, by);
        if next != tab {
            self.set_sidebar(Some(next), cx);
            self.panel.drawer = self.drawer_start(next);
            self.panel.reveal.request();
        }
    }

    fn drawer_row(&self) -> Option<DrawerRow> {
        let tab = self.sidebar()?;
        self.drawer_rows(tab).get(self.panel.drawer?).cloned()
    }

    fn drawer_open(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.drawer_row() else {
            self.drawer_step(1, cx);
            return;
        };
        match row {
            DrawerRow::Chapter(Some(href)) => self.go_to(Target::Href(href), cx),
            DrawerRow::Chapter(None) => {}
            DrawerRow::Bookmark(item) => self.go_to(Target::Cfi(item.cfi), cx),
            DrawerRow::Highlight(item) => self.go_to(Target::Cfi(item.cfi), cx),
        }
        self.set_sidebar(None, cx);
    }

    fn drawer_remove(&mut self, cx: &mut Context<Self>) {
        match self.drawer_row() {
            Some(DrawerRow::Bookmark(item)) => {
                self.remove_bookmark(&item, cx);
                // The row below moves up into the cursor's place.
                let count = self.sidebar().map_or(0, |tab| self.drawer_rows(tab).len());
                self.panel.drawer = self.panel.drawer.map(|at| at.min(count.saturating_sub(2)));
            }
            Some(DrawerRow::Highlight(_)) => self.notify_notice("Remove a highlight from its menu on the page, or from its note", cx),
            _ => {}
        }
    }

    fn drawer_show_in_note(&mut self, cx: &mut Context<Self>) {
        match self.drawer_row() {
            Some(DrawerRow::Bookmark(item)) => self.show_in_note(item.note_path, Some(item.position), cx),
            Some(DrawerRow::Highlight(item)) => self.show_in_note(item.note_path, Some(item.position), cx),
            _ => {}
        }
    }

    // ---- settings ----

    /// The settings shown, top to bottom.
    pub(super) fn settings_rows(&self) -> Vec<Setting> {
        if self.fixed() {
            return vec![Setting::Reset, Setting::Theme];
        }
        let mut rows = vec![Setting::Reset, Setting::Size, Setting::Theme, Setting::Font, Setting::Bionic];
        if self.prefs.bionic {
            rows.push(Setting::Strength);
        }
        rows.push(Setting::More);
        if self.more_open {
            rows.extend([Setting::Spread, Setting::Width, Setting::Lines, Setting::Paragraphs, Setting::Contrast, Setting::Justify]);
        }
        rows
    }

    /// The setting the cursor is on, while the reader has the keys.
    pub(super) fn setting_cursor(&self, window: &Window) -> Option<Setting> {
        self.focus.is_focused(window).then_some(self.panel.setting).flatten()
    }

    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
        } else if self.status == super::Status::Ready {
            if self.sidebar().is_some() {
                self.set_sidebar(None, cx);
            }
            self.settings_open = true;
            self.more_open = false;
            self.panel.setting = Some(if self.fixed() { Setting::Theme } else { Setting::Size });
            self.panel.reveal.request();
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn setting_step(&mut self, by: i32, cx: &mut Context<Self>) {
        let rows = self.settings_rows();
        self.panel.setting = Some(match self.panel.setting.filter(|s| rows.contains(s)) {
            Some(at) => stepped(&rows, at, by),
            None => rows[if by > 0 { 1.min(rows.len() - 1) } else { rows.len() - 1 }],
        });
        self.panel.reveal.request();
        cx.notify();
    }

    /// ← → change the setting by `by`; ↵ (`by` 0) switches or presses it.
    fn setting_change(&mut self, by: i32, cx: &mut Context<Self>) {
        let Some(setting) = self.panel.setting.filter(|s| self.settings_rows().contains(s)) else {
            self.setting_step(1, cx);
            return;
        };
        let size = |p: &mut epub::preferences::ReaderPreferences, by: i32| {
            p.size = (p.size as i32 + by).clamp(epub::preferences::MIN_SIZE as i32, epub::preferences::MAX_SIZE as i32) as u32;
        };
        match setting {
            Setting::Reset if by == 0 => self.reset_preferences(cx),
            Setting::Reset => {}
            Setting::Size => self.change_preferences(|p| size(p, by), cx),
            Setting::Theme => {
                let themes: Vec<_> = THEMES.iter().map(|t| t.0).collect();
                let by = if by == 0 { 1 } else { by };
                self.change_preferences(|p| p.theme = stepped(&themes, p.theme, by), cx);
            }
            Setting::Font => {
                let fonts: Vec<_> = FONTS.iter().map(|f| f.0).collect();
                let by = if by == 0 { 1 } else { by };
                self.change_preferences(|p| p.font = stepped(&fonts, p.font, by), cx);
            }
            // A switch: ← off, → on, ↵ either way.
            Setting::Bionic => self.change_preferences(|p| p.bionic = if by == 0 { !p.bionic } else { by > 0 }, cx),
            Setting::Justify => self.change_preferences(|p| p.justify = if by == 0 { !p.justify } else { by > 0 }, cx),
            Setting::Strength => {
                use epub::bionic::Strength;
                let by = if by == 0 { 1 } else { by };
                self.change_preferences(
                    |p| p.bionic_strength = stepped(&[Strength::Light, Strength::Medium, Strength::Strong], p.bionic_strength, by),
                    cx,
                );
            }
            Setting::More => {
                self.more_open = if by == 0 { !self.more_open } else { by > 0 };
                cx.notify();
            }
            Setting::Spread => {
                self.change_preferences(|p| p.spread = stepped(&[Spread::Auto, Spread::Single], p.spread, if by == 0 { 1 } else { by }), cx)
            }
            Setting::Width => self
                .change_preferences(|p| p.width = stepped(&[ColumnWidth::Narrow, ColumnWidth::Medium, ColumnWidth::Wide], p.width, by), cx),
            Setting::Lines => self.change_preferences(
                |p| p.line_spacing = stepped(&[LineSpacing::Tight, LineSpacing::Normal, LineSpacing::Loose], p.line_spacing, by),
                cx,
            ),
            Setting::Paragraphs => {
                self.change_preferences(|p| p.paragraphs = stepped(&epub::preferences::PARAGRAPH_SPACINGS, p.paragraphs, by), cx)
            }
            Setting::Contrast => {
                self.change_preferences(|p| p.contrast = stepped(&[Contrast::Soft, Contrast::Normal, Contrast::Crisp], p.contrast, by), cx)
            }
        }
    }

    /// A setting's row with the cursor's look when it is on it.
    pub(super) fn setting_mark(&self, setting: Setting, cursor: Option<Setting>, row: impl IntoElement, u: &::ui::Colors) -> AnyElement {
        if cursor != Some(setting) {
            return row.into_any_element();
        }
        div()
            .relative()
            .mx(px(-8.))
            .px(px(8.))
            .my(px(-6.))
            .py(px(6.))
            .rounded(::ui::radius::MD)
            .bg(u.list_hover)
            .child(row)
            .child(self.panel.reveal.marker(&self.panel.settings_scroll))
            .into_any_element()
    }

    // ---- hints ----

    /// The page's links and drawn highlights, which gpui's hitboxes don't
    /// show (the page is one picture).
    fn page_targets(&self) -> Vec<(Bounds<Pixels>, HintAction)> {
        let Some(shown) = self.shown.as_ref() else { return Vec::new() };
        let area = self.reading_bounds.get();
        let mut targets = Vec::new();
        for (column, rect, _) in &shown.spread.links {
            if let Some(bounds) = self.anchor_of(&[(*column, *rect)]) {
                targets.push((bounds, HintAction::Click(bounds.center())));
            }
        }
        let drawn = self.drawn_colors();
        for (cfi, rects) in shown.spread.highlights.iter().filter(|(cfi, _)| drawn.contains_key(cfi)) {
            if let Some(bounds) = self.anchor_of(rects) {
                targets.push((bounds, HintAction::Click(bounds.center())));
            }
            let _ = cfi;
        }
        targets.retain(|(b, _)| area.contains(&b.center()));
        targets
    }

    fn show_hints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The chrome shows while they do: its buttons are hinted.
        self.hover = true;
        self.hide_task = None;
        let extra = self.page_targets();
        self.panel.hints = NativeHints::collect(window, self.reading_bounds.get(), extra);
        if self.panel.hints.is_none() {
            crate::vim_layer::say("Nothing to click here", window, cx);
        }
        cx.notify();
    }

    /// Registers the reader with Vim mode's interceptor: while hints show,
    /// every key is theirs.
    pub(super) fn register_vim(&self, cx: &mut Context<Self>) {
        let pane = cx.weak_entity();
        crate::vim_mode::register(&self.focus, move |keystroke, window, cx| {
            pane.update(cx, |pane, cx| {
                if pane.panel.hints.is_none() {
                    return EditorKey::Off;
                }
                if let Some(action) = super::keys::hint_key(&mut pane.panel.hints, keystroke) {
                    super::keys::activate_later(action, window, cx);
                }
                if pane.panel.hints.is_none() {
                    pane.hide_later(std::time::Duration::from_millis(900), cx);
                }
                cx.notify();
                EditorKey::Taken
            })
            .unwrap_or(EditorKey::Off)
        });
    }

    pub(super) fn render_hints(&self, cx: &App) -> Option<AnyElement> {
        self.panel.hints.as_ref().map(|h| h.render(self.reading_bounds.get(), cx))
    }

    /// The hints' labels, for verification runs.
    pub fn hints_for_test(&self) -> Option<Vec<String>> {
        self.panel.hints.as_ref().map(|h| h.items.iter().map(|i| i.label.clone()).collect())
    }

    /// The drawer's and the settings' cursors, for verification runs.
    pub fn panel_cursors_for_test(&self) -> (Option<usize>, Option<Setting>) {
        (self.panel.drawer, self.panel.setting)
    }

    /// The actions above, on the pane.
    pub(super) fn panel_listeners(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &DrawerDown, _, cx| this.drawer_step(1, cx)))
            .on_action(cx.listener(|this, _: &DrawerUp, _, cx| this.drawer_step(-1, cx)))
            .on_action(cx.listener(|this, _: &DrawerFirst, _, cx| this.drawer_step(i64::MIN, cx)))
            .on_action(cx.listener(|this, _: &DrawerLast, _, cx| this.drawer_step(i64::MAX, cx)))
            .on_action(cx.listener(|this, _: &DrawerOpen, _, cx| this.drawer_open(cx)))
            .on_action(cx.listener(|this, _: &DrawerNextTab, _, cx| this.drawer_tab(1, cx)))
            .on_action(cx.listener(|this, _: &DrawerPreviousTab, _, cx| this.drawer_tab(-1, cx)))
            .on_action(cx.listener(|this, _: &DrawerRemove, _, cx| this.drawer_remove(cx)))
            .on_action(cx.listener(|this, _: &DrawerShowInNote, _, cx| this.drawer_show_in_note(cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, window, cx| this.toggle_settings(window, cx)))
            .on_action(cx.listener(|this, _: &SettingDown, _, cx| this.setting_step(1, cx)))
            .on_action(cx.listener(|this, _: &SettingUp, _, cx| this.setting_step(-1, cx)))
            .on_action(cx.listener(|this, _: &SettingLess, _, cx| this.setting_change(-1, cx)))
            .on_action(cx.listener(|this, _: &SettingMore, _, cx| this.setting_change(1, cx)))
            .on_action(cx.listener(|this, _: &SettingPress, _, cx| this.setting_change(0, cx)))
            .on_action(cx.listener(|this, _: &ReadAloud, _, cx| {
                if this.reading().is_some() {
                    this.stop_reading(cx);
                } else if this.status == super::Status::Ready && !this.fixed() {
                    this.read_aloud(None, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenHighlightsNote, _, cx| match this.book_note() {
                Some(path) => this.show_in_note(path, None, cx),
                None => this.notify_notice("Highlight a passage to start this book’s note", cx),
            }))
            .on_action(cx.listener(|this, _: &Hints, window, cx| this.show_hints(window, cx)))
    }
}
