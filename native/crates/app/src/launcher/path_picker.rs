//! `src/creation/PathPicker.tsx`: an editable field with suggestions from
//! the vault's folders or templates. Focus opens the list unfiltered; typing
//! filters it by every word (case-insensitively), names starting with the
//! text first, at most 80; Up and Down move through it, Enter chooses,
//! Escape closes it (without closing Settings), and a click chooses. With no
//! match it says what typing a new path does. The paths come from a
//! background listing; matching is in memory.

use gpui_kit::*;
use note_model::palette::Var;

/// Which list a field offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Template,
}

/// The open list: its field, what was typed since focus, the active row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    pub key: String,
    pub query: String,
    pub active: usize,
}

/// `matches`: paths holding every word of `query`, those whose last segment
/// starts with it first, then by path; at most 80.
pub fn matches(paths: &[String], query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let terms: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<&String> = paths.iter().filter(|path| {
        let path = path.to_lowercase();
        terms.iter().all(|term| path.contains(term))
    }).collect();
    let prefix = |path: &str| if path.rsplit('/').next().unwrap_or(path).to_lowercase().starts_with(&query) { 0 } else { 1 };
    found.sort_by(|a, b| prefix(a).cmp(&prefix(b)).then_with(|| note_model::compare_names(a, b)));
    found.into_iter().take(80).cloned().collect()
}

/// The list, drawn over everything below `field` (window coordinates).
pub fn list(
    kind: Kind,
    found: &[String],
    active: usize,
    field: Bounds<Pixels>,
    scroll: &ScrollHandle,
    choose: impl Fn(String, &mut Window, &mut App) + 'static,
    hover: impl Fn(usize, &mut App) + 'static,
    window_height: Pixels,
    cx: &App,
) -> AnyElement {
    let c = crate::appearance::colors(cx);
    let (sidebar, border, text, muted, selected) = (c[Var::Sidebar], c[Var::Border], c[Var::Text], c[Var::Muted], c[Var::Hover]);
    let choose = std::rc::Rc::new(choose);
    let hover = std::rc::Rc::new(hover);
    let mut rows = div().id("path-picker-options").flex().flex_col().max_h(px(240.)).overflow_y_scroll().track_scroll(scroll);
    for (index, path) in found.iter().enumerate() {
        let name = path.rsplit('/').next().unwrap_or(path);
        let name = if kind == Kind::Template { name.strip_suffix(".md").unwrap_or(name) } else { name };
        let parent = path.rfind('/').map_or("Vault root".to_owned(), |at| path[..at].to_owned());
        let (choose, hover, chosen) = (choose.clone(), hover.clone(), path.clone());
        rows = rows.child(
            div()
                .id(SharedString::from(format!("path-option-{index}")))
                .flex()
                .items_center()
                .gap(px(9.))
                .p(px(8.))
                .rounded(px(4.))
                .cursor_pointer()
                .when_selected(index == active, selected)
                .child(crate::icons::icon(if kind == Kind::Template { "file-text" } else { "folder" }, 15., text))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .min_w_0()
                        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(text).child(name.to_owned()))
                        .child(div().text_size(px(12.)).text_color(muted).overflow_hidden().whitespace_nowrap().text_ellipsis().child(parent)),
                )
                .on_mouse_move(move |_, _, cx| hover(index, cx))
                // Chosen on press, before the field could lose focus.
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    choose(chosen.clone(), window, cx)
                }),
        );
    }
    if found.is_empty() {
        rows = rows.child(div().p(px(8.)).text_size(px(12.)).text_color(muted).child(match kind {
            Kind::Template => "No matching templates. Enter a Markdown path.",
            Kind::Folder => "No matching folders. This folder will be created with your next note.",
        }));
    }
    let panel = div()
        .w(field.size.width)
        .p(px(4.))
        .bg(sidebar)
        .border_1()
        .border_color(border)
        .rounded(px(7.))
        .shadow_lg()
        .font_family(".SystemUIFont")
        .child(rows);
    // `.path-picker-options.above` near the bottom of the window.
    let above = f32::from(field.bottom()) + 260. > f32::from(window_height);
    let placed = if above {
        anchored().anchor(Anchor::BottomLeft).position(point(field.left(), field.top() - px(4.)))
    } else {
        anchored().position(point(field.left(), field.bottom() + px(4.)))
    };
    deferred(placed.snap_to_window_with_margin(px(8.)).child(panel)).with_priority(4).into_any_element()
}

trait Selected {
    fn when_selected(self, selected: bool, color: Hsla) -> Self;
}

impl Selected for Stateful<Div> {
    fn when_selected(self, selected: bool, color: Hsla) -> Self {
        if selected { self.bg(color) } else { self }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::matches;

    #[test]
    fn matches_every_word_with_name_prefixes_first() {
        let paths: Vec<String> = ["Meta/Inbox", "Personal/Journal", "Journal", "Inbox/Zettels", "Archive/Old journal"].iter().map(|s| s.to_string()).collect();
        assert_eq!(matches(&paths, "journal"), ["Journal", "Personal/Journal", "Archive/Old journal"]);
        assert_eq!(matches(&paths, "per jou"), ["Personal/Journal"]);
        assert_eq!(matches(&paths, "").len(), 5);
        assert!(matches(&paths, "nothing").is_empty());
    }
}
