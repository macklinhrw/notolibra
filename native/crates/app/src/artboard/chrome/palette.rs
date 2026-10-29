//! The command palette (⇧⌘P, `Palette`): the registry's actions matched by
//! `fuzzyScore` (word starts and runs score higher) over label and
//! category, at most 60, with matched letters marked; ↑ ↓ choose, ↩ runs,
//! Esc closes. Disabled actions show and can't run.

use super::BoardChrome;
use crate::artboard::canvas::BoardCanvas;
use artboard::actions::{ACTIONS, Action, fuzzy_score, shortcut};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ui::StyledExt as _;

pub struct Palette {
    board: Entity<BoardCanvas>,
    chrome: WeakEntity<BoardChrome>,
    /// Made on the first render (a text field needs the window).
    field: Option<Entity<ui::TextInput>>,
    query: String,
    active: usize,
}

/// The palette's entries for a query: action, matched positions in its label.
pub fn results(query: &str) -> Vec<(&'static Action, Vec<usize>)> {
    let mut found: Vec<(i64, &'static Action, Vec<usize>)> = ACTIONS
        .iter()
        .filter(|a| !["exit-draw", "finish-crop", "slideshow-pause", "slideshow-stop"].contains(&a.id))
        .filter_map(|a| {
            let text = format!("{} {}", a.label, a.category.as_str());
            fuzzy_score(query, &text).map(|(score, positions)| (score, a, positions))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.to_lowercase().cmp(&b.1.label.to_lowercase())));
    found.truncate(60);
    found.into_iter().map(|(_, a, p)| (a, p)).collect()
}

impl Palette {
    pub fn new(board: Entity<BoardCanvas>, chrome: WeakEntity<BoardChrome>, _: &mut Context<Self>) -> Self {
        Palette { board, chrome, field: None, query: String::new(), active: 0 }
    }

    fn choose(&mut self, action: &'static Action, window: &mut Window, cx: &mut Context<Self>) {
        if !self.board.read(cx).editor.enabled(action) {
            return;
        }
        self.close(window, cx);
        let id = action.id;
        self.board.update(cx, |board, cx| {
            board.editor.run_by_id(id);
            board.changed(cx);
        });
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chrome) = self.chrome.upgrade() {
            chrome.update(cx, |chrome, cx| chrome.close_dialog(window, cx));
        }
    }

    fn key(&mut self, key: ui::InputKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let count = results(&self.query).len();
        match key {
            ui::InputKey::Up => self.active = self.active.saturating_sub(1),
            ui::InputKey::Down => self.active = (self.active + 1).min(count.saturating_sub(1)),
            ui::InputKey::Enter { .. } => {
                if let Some((action, _)) = results(&self.query).get(self.active).cloned() {
                    self.choose(action, window, cx);
                }
            }
            ui::InputKey::Escape => self.close(window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.field.is_none() {
            let this = cx.entity().downgrade();
            let keys = this.clone();
            let field = cx.new(|cx| {
                let mut field = crate::library::text_field("Search artboard commands", "", 14., window, cx, move |text, _, cx| {
                    let _ = this.update(cx, |palette, cx| {
                        palette.query = text;
                        palette.active = 0;
                        cx.notify();
                    });
                });
                field.on_key(move |key, window, cx| keys.update(cx, |palette, cx| palette.key(key, window, cx)).unwrap_or(false));
                field
            });
            ui::focus_input(&field, window, cx);
            self.field = Some(field);
        }
        let colors = ::ui::colors(cx);
        let found = results(&self.query);
        let editor_enabled: Vec<bool> = found.iter().map(|(a, _)| self.board.read(cx).editor.enabled(a)).collect();
        let active = self.active.min(found.len().saturating_sub(1));
        let rows = found.into_iter().zip(editor_enabled).enumerate().map(|(index, ((action, positions), enabled))| {
            ::ui::MenuRow::new(("artboard-palette-row", index), action.label)
                .matches(positions)
                .detail(action.category.as_str())
                .when_some(shortcut(action, true), |row, keys| row.hint(::ui::Kbd::new(keys)))
                .active(index == active)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, window, cx| this.choose(action, window, cx)))
        });
        div()
            .id("artboard-palette-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(colors.backdrop())
            .flex()
            .flex_col()
            .items_center()
            .pt(relative(0.12))
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(
                ::ui::floating_surface(colors)
                    .id("artboard-palette")
                    .w(px(560.))
                    .rounded(::ui::radius::XL)
                    .elevation(::ui::Elevation::Lg)
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .children(self.field.as_ref().map(|field| ::ui::CommandInput::new("artboard-palette-search", field).icon("command")))
                    .child(div().id("artboard-palette-list").max_h(px(420.)).overflow_y_scroll().p(px(4.)).children(rows))
                    .child(::ui::key_hints(&[("↑↓", "Choose"), ("↵", "Run"), ("Esc", "Close")], cx)),
            )
    }
}
