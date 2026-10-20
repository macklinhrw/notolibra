//! The note page's header: the title field and Properties, ported from
//! `src/components/NoteProperties.tsx`, `NoteTitle.tsx`, `TagInput.tsx`
//! and `ReferenceInput.tsx`, with the `.note-properties` styles of
//! `src/styles.css` (dark theme). The note pane hosts it above the editor
//! (`NoteEditor::set_header`). Edits go through `note_model::frontmatter`,
//! which rewrites only the value's YAML; the pane receives the note's new
//! text, and renames, through [`PropertiesEvent`].

use std::{cell::Cell, collections::HashMap, rc::Rc};

use gpui_kit::component::calendar::{Calendar, CalendarEvent, CalendarState, Date};
use gpui_kit::component::input::{
    Backspace, Delete, Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MovePageDown, MovePageUp,
    MoveUp, OutdentInline, Textarea, TextareaState,
};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::{prelude::FluentBuilder as _, *};
use crate::icons::icon;
use note_model::completion::{CompletionRanking, WikiFile, match_wiki_files, wiki_query};
use note_model::frontmatter::{
    Frontmatter, Property, PropertyKind, PropertyValue, add_property, inspect_frontmatter, update_property,
};
use note_model::palette::Var;
use note_model::rename::page_link;
use note_model::tags::{TagOption, clean_tag, match_tags, tag_query, tag_text};

/// The palette roles the header uses (`crate::appearance`), read as each
/// render starts.
#[derive(Clone, Copy)]
struct Pal {
    /// `--note-text`.
    text: Hsla,
    /// `--note-muted` inside `.note-properties`: `--note-secondary`.
    muted: Hsla,
    /// `--note-link`.
    link: Hsla,
    /// `--link-hover`.
    link_hover: Hsla,
    /// `--link-soft`: chips.
    link_soft: Hsla,
    /// `--warning`.
    warning: Hsla,
    /// `--border`.
    border: Hsla,
    /// `--hover` and `--hover-text`: the generic button hover.
    hover: Hsla,
    hover_text: Hsla,
    /// `--text`: inputs and the suggestion lists' text.
    ui_text: Hsla,
    /// `--note-code`, the type select's background.
    code: Hsla,
    /// `--window`, a plain input's background.
    window: Hsla,
    /// `--accent`: focus rings.
    accent: Hsla,
    /// `--pane`, the suggestion list's background.
    pane: Hsla,
    /// `--control-border`.
    control_border: Hsla,
    /// `--tool-active-surface` and `--tool-active-text`: selected suggestions.
    active_surface: Hsla,
    active_text: Hsla,
    /// `--list-hover` and `--list-hover-text`: hovered suggestions.
    list_hover: Hsla,
    list_hover_text: Hsla,
    /// `--quiet-hover`: fields under the pointer or focused.
    quiet_hover: Hsla,
}

impl Pal {
    fn new(cx: &App) -> Pal {
        let c = crate::appearance::colors(cx);
        Pal {
            text: c[Var::NoteText],
            muted: c[Var::NoteSecondary],
            link: c[Var::NoteLink],
            link_hover: c[Var::LinkHover],
            link_soft: c[Var::LinkSoft],
            warning: c[Var::Warning],
            border: c[Var::Border],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            ui_text: c[Var::Text],
            code: c[Var::NoteCode],
            window: c[Var::Window],
            accent: c[Var::Accent],
            pane: c[Var::Pane],
            control_border: c[Var::ControlBorder],
            active_surface: c[Var::ToolActiveSurface],
            active_text: c[Var::ToolActiveText],
            list_hover: c[Var::ListHover],
            list_hover_text: c[Var::ListHoverText],
            quiet_hover: c[Var::QuietHover],
        }
    }
}

const UI_FONT: &str = ".SystemUIFont";

/// The CSS `button` base: a transparent 1px border, 6px corners, and the
/// `--hover` background with `--hover-text` on hover.
fn button(id: impl Into<ElementId>, pal: Pal) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(transparent_black())
        .rounded(px(6.))
        .cursor_pointer()
        .hover(move |style| style.bg(pal.hover).text_color(pal.hover_text))
}

/// What the header asks the note pane to do.
pub enum PropertiesEvent {
    /// The note's new frontmatter text (everything before the body),
    /// after a property edit; the body is unchanged.
    Change(String),
    /// Rename the note's file to this title (`NoteTitle`'s `rename`). The
    /// pane answers with [`NoteProperties::rename_failed`] or a new title.
    Rename(String),
    /// Show the note's Markdown source (`showSource`).
    ShowSource,
    /// Open a link (a tag chip's page).
    Follow(String),
    /// Open a web address (a property's link) in the browser.
    OpenUrl(String),
}

impl EventEmitter<PropertiesEvent> for NoteProperties {}

/// Which input a field is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// A text value (`ReferenceInput`).
    Text,
    /// `<input type=number>`.
    Number,
    /// A list's add input (`ReferenceInput` in `PropertyInput`).
    ListAdd,
    /// The tags' add input (`TagInput`).
    TagAdd,
}

/// A single-line input, or a textarea for multi-line text values.
#[derive(Clone)]
enum Editor {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl Editor {
    fn value(&self, cx: &App) -> String {
        match self {
            Editor::Line(state) => state.read(cx).value().to_string(),
            Editor::Area(state) => state.read(cx).value().to_string(),
        }
    }

    fn set_value(&self, value: &str, window: &mut Window, cx: &mut App) {
        let value = value.to_owned();
        match self {
            Editor::Line(state) => state.update(cx, |state, cx| state.set_value(value, window, cx)),
            Editor::Area(state) => state.update(cx, |state, cx| state.set_value(value, window, cx)),
        }
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Editor::Line(state) => state.read(cx).focus_handle(cx),
            Editor::Area(state) => state.read(cx).focus_handle(cx),
        }
    }

    fn selection(&self, cx: &App) -> std::ops::Range<usize> {
        match self {
            Editor::Line(state) => state.read(cx).selected_range(),
            Editor::Area(state) => state.read(cx).selected_range(),
        }
    }

    fn set_caret(&self, at: usize, cx: &mut App) {
        match self {
            Editor::Line(state) => state.update(cx, |state, cx| state.set_selected_range(at..at, cx)),
            Editor::Area(state) => state.update(cx, |state, cx| state.set_selected_range(at..at, cx)),
        }
    }
}

struct Field {
    role: Role,
    name: String,
    editor: Editor,
    /// The list item being typed (`pending`).
    pending: String,
    /// The query Escape closed (`dismissed` in `ReferenceInput`).
    dismissed: String,
    /// `TagInput`'s error.
    error: String,
    /// The selection last seen, to notice caret moves (`onSelect`).
    selection: std::ops::Range<usize>,
    was_focused: bool,
    /// Window bounds at the last paint, for the suggestion list.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    placeholder: &'static str,
    _subscriptions: Vec<Subscription>,
}

impl Field {
    fn focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.focus_handle(cx).is_focused(window)
    }
}

/// `TagSuggestions`' modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Wiki,
    Tag,
}

#[derive(Clone, Debug)]
struct Choice {
    name: String,
    path: Option<String>,
    count: usize,
    target: Option<String>,
    create: bool,
}

/// The open suggestion list (`TagSuggestions`) and the query it serves.
struct Popup {
    field: String,
    mode: Mode,
    choices: Vec<Choice>,
    selected: usize,
    explicitly_selected: bool,
    query: String,
    status: String,
    /// `ReferenceInput`'s replaced range and kept suffix.
    from: usize,
    to: usize,
    suffix: String,
}

impl Popup {
    /// `TagSuggestions` shows at most seven 36px rows.
    const ROWS: usize = 7;

    fn first_visible(&self) -> usize {
        let count = self.choices.len();
        if count <= Self::ROWS { 0 } else { self.selected.saturating_sub(Self::ROWS - 1).min(count - Self::ROWS) }
    }
}

pub struct NoteProperties {
    focus_handle: FocusHandle,
    /// The theme's roles at the last render.
    pal: Pal,
    title: Entity<TextareaState>,
    /// The note's title (`title`), what the field reverts to.
    title_text: String,
    title_error: String,
    title_cancelled: bool,
    title_pending: bool,
    /// The title field should show `title_text` again.
    title_stale: bool,
    /// The fields should show the note's values again.
    fields_stale: bool,
    /// Focus as the last render saw it: losing it commits the title and
    /// closes a field's suggestions (as `onBlur` does).
    title_was_focused: bool,
    can_rename: bool,
    content: String,
    frontmatter: Frontmatter,
    /// Live preview (editable) or Reading view.
    editable: bool,
    /// Invalid frontmatter: the warning shows instead (`.properties-warning`).
    warning: Option<&'static str>,
    collapsed: bool,
    adding: bool,
    add_name: Entity<InputState>,
    add_kind: PropertyKind,
    kind_menu: bool,
    error: String,
    /// `fieldKinds`: each property's last non-empty kind, so a cleared
    /// date stays a date input.
    field_kinds: HashMap<String, PropertyKind>,
    fields: HashMap<String, Field>,
    popup: Option<Popup>,
    calendar: Entity<CalendarState>,
    calendar_for: Option<String>,
    date_bounds: Rc<Cell<Bounds<Pixels>>>,
    title_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Where each web address link was drawn, by field key (for checks).
    link_bounds: Rc<std::cell::RefCell<HashMap<String, Bounds<Pixels>>>>,
    wiki_files: std::sync::Arc<Vec<WikiFile>>,
    tags: Vec<TagOption>,
    /// `useCompletionRanking()`: the open note first, then the newest.
    ranking: Option<CompletionRanking>,
    _subscriptions: Vec<Subscription>,
}

impl NoteProperties {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Redraw with a new theme or note font (`crate::appearance`).
        cx.observe_global::<crate::appearance::Appearance>(|_, cx| cx.notify()).detach();
        let title = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12));
        let add_name = cx.new(|cx| InputState::new(window, cx).placeholder("Property name"));
        let calendar = cx.new(|cx| CalendarState::new(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&title, window, Self::on_title),
            cx.subscribe_in(&add_name, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_add(window, cx);
                }
            }),
            cx.subscribe_in(&calendar, window, |this, _, event: &CalendarEvent, _, cx| {
                let CalendarEvent::Selected(Date::Single(Some(date))) = event else { return };
                if let Some(name) = this.calendar_for.take() {
                    this.change(&name, PropertyValue::Text(date.format("%Y-%m-%d").to_string()), cx);
                }
            }),
        ];
        NoteProperties {
            pal: Pal::new(cx),
            focus_handle: cx.focus_handle(),
            title,
            title_text: String::new(),
            title_error: String::new(),
            title_cancelled: false,
            title_pending: false,
            title_stale: false,
            fields_stale: false,
            title_was_focused: false,
            can_rename: true,
            content: String::new(),
            frontmatter: Frontmatter::None,
            editable: true,
            warning: None,
            collapsed: false,
            adding: false,
            add_name,
            add_kind: PropertyKind::Text,
            kind_menu: false,
            error: String::new(),
            field_kinds: HashMap::new(),
            fields: HashMap::new(),
            popup: None,
            calendar,
            calendar_for: None,
            date_bounds: Rc::new(Cell::new(Bounds::default())),
            title_bounds: Rc::new(Cell::new(Bounds::default())),
            link_bounds: Default::default(),
            wiki_files: Default::default(),
            tags: Vec::new(),
            ranking: None,
            _subscriptions: subscriptions,
        }
    }

    /// The vault's notes, for `[[` suggestions.
    pub fn set_catalog(&mut self, wiki_files: Vec<WikiFile>) {
        self.wiki_files = std::sync::Arc::new(wiki_files);
    }

    /// The vault's notes, shared by every pane (`note_pane::catalog`).
    pub fn set_wiki_files(&mut self, wiki_files: std::sync::Arc<Vec<WikiFile>>) {
        self.wiki_files = wiki_files;
    }

    /// The vault's tags with their use counts, for `#` suggestions.
    pub fn set_tags(&mut self, tags: Vec<TagOption>, ranking: CompletionRanking) {
        self.tags = tags;
        self.ranking = Some(ranking);
    }

    /// The note as the pane has it: its title, its frontmatter text (the
    /// part of the note before the body, or empty without one), whether
    /// values are editable (Live preview) and, for invalid frontmatter, the
    /// warning. Inputs catch up at the next render.
    pub fn set_note(&mut self, title: &str, header: &str, editable: bool, warning: Option<&'static str>, cx: &mut Context<Self>) {
        if title != self.title_text {
            // `useEffect(() => { setValue(title); setError(''); }, [title])`.
            self.title_text = title.to_owned();
            self.title_error.clear();
            self.title_pending = false;
            self.title_stale = true;
        }
        if self.editable != editable {
            self.editable = editable;
            self.adding &= editable;
        }
        self.warning = warning;
        if header != self.content {
            self.content = header.to_owned();
            self.frontmatter = inspect_frontmatter(header);
            self.fields_stale = true;
        }
        cx.notify();
    }

    /// After a rename to the same file: the field shows the cleaned title.
    pub fn reset_title(&mut self, cx: &mut Context<Self>) {
        self.title_pending = false;
        self.title_stale = true;
        cx.notify();
    }

    /// The rename was refused: the typed title stays, with the error.
    pub fn rename_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.title_pending = false;
        self.title_error = message;
        cx.notify();
    }

    fn valid(&self) -> Option<(&[Property], bool)> {
        match &self.frontmatter {
            Frontmatter::Valid { properties, can_add, .. } => Some((properties, *can_add)),
            _ => None,
        }
    }

    /// `act(() => updateProperty(content, name, value))`.
    fn change(&mut self, name: &str, value: PropertyValue, cx: &mut Context<Self>) -> bool {
        let result = update_property(&self.content, name, &value);
        self.act(result, cx)
    }

    fn act(&mut self, result: Result<String, &'static str>, cx: &mut Context<Self>) -> bool {
        match result {
            Ok(next) => {
                self.error.clear();
                self.frontmatter = inspect_frontmatter(&next);
                self.content = next.clone();
                cx.emit(PropertiesEvent::Change(next));
                cx.notify();
                true
            }
            Err(message) => {
                self.error = message.to_owned();
                cx.notify();
                false
            }
        }
    }

    /// The kind a property's input uses: an empty value keeps the kind it
    /// last had (`fieldKinds`).
    fn kind_of(&mut self, property: &Property) -> PropertyKind {
        if !property.value.is_empty() {
            self.field_kinds.insert(property.name.clone(), property.kind);
            property.kind
        } else {
            self.field_kinds.get(&property.name).copied().unwrap_or(property.kind)
        }
    }

    /// Controlled inputs: fields show the note's values unless focused.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let properties: Vec<Property> = self.frontmatter.properties().to_vec();
        let keys: Vec<String> = self.fields.keys().cloned().collect();
        for key in keys {
            let field = &self.fields[&key];
            let Some(property) = properties.iter().find(|p| p.name == field.name) else { continue };
            if field.focused(window, cx) {
                continue;
            }
            let expected = match field.role {
                Role::Text | Role::Number => property.value.display(),
                Role::ListAdd | Role::TagAdd => continue,
            };
            if field.editor.value(cx) != expected {
                field.editor.set_value(&expected, window, cx);
            }
        }
    }

    // ----- The title (`NoteTitle`) ----------------------------------------

    fn on_title(&mut self, state: &Entity<TextareaState>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => {
                let value = state.read(cx).value().to_string();
                if value.contains(['\r', '\n']) {
                    let mut clean = String::with_capacity(value.len());
                    let mut in_break = false;
                    for c in value.chars() {
                        if c == '\r' || c == '\n' {
                            if !in_break {
                                clean.push(' ');
                            }
                            in_break = true;
                        } else {
                            clean.push(c);
                            in_break = false;
                        }
                    }
                    state.update(cx, |state, cx| state.set_value(clean, window, cx));
                }
                self.title_error.clear();
                cx.notify();
            }
            _ => {}
        }
    }

    fn commit_title(&mut self, cx: &mut Context<Self>) {
        if self.title_cancelled {
            self.title_cancelled = false;
            return;
        }
        let value = self.title.read(cx).value().to_string();
        if self.title_pending || value == self.title_text || !self.can_rename {
            return;
        }
        self.title_pending = true;
        self.title_error.clear();
        cx.emit(PropertiesEvent::Rename(value));
        cx.notify();
    }

    /// Focus changes since the last render, as `onFocus` and `onBlur`.
    fn track_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title_focused = self.title.read(cx).focus_handle(cx).is_focused(window);
        if self.title_was_focused && !title_focused {
            self.commit_title(cx);
        }
        self.title_was_focused = title_focused;
        let keys: Vec<String> = self.fields.keys().cloned().collect();
        for key in keys {
            let Some(field) = self.fields.get_mut(&key) else { continue };
            let focused = field.editor.focus_handle(cx).is_focused(window);
            if focused == field.was_focused {
                continue;
            }
            field.was_focused = focused;
            let event = if focused { InputEvent::Focus } else { InputEvent::Blur };
            self.on_field(&key, &event, window, cx);
        }
    }

    fn blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    // ----- Fields ---------------------------------------------------------

    fn field(&mut self, key: &str, role: Role, name: &str, value: &str, multiline: bool, window: &mut Window, cx: &mut Context<Self>) -> Editor {
        if let Some(field) = self.fields.get(key)
            && matches!(field.editor, Editor::Area(_)) == multiline
        {
            return field.editor.clone();
        }
        let placeholder = match role {
            Role::TagAdd => "Add tag…",
            Role::ListAdd => "",
            _ => "Empty",
        };
        let key_owned = key.to_owned();
        let (editor, subscription) = if multiline {
            let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).placeholder(placeholder));
            state.update(cx, |state, cx| state.set_value(value.to_owned(), window, cx));
            let key = key_owned.clone();
            let sub = cx.subscribe_in(&state, window, move |this, _, event: &InputEvent, window, cx| this.on_field_event(&key, event, window, cx));
            (Editor::Area(state), sub)
        } else {
            let state = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            state.update(cx, |state, cx| state.set_value(value.to_owned(), window, cx));
            let key = key_owned.clone();
            let sub = cx.subscribe_in(&state, window, move |this, _, event: &InputEvent, window, cx| this.on_field_event(&key, event, window, cx));
            (Editor::Line(state), sub)
        };
        self.fields.insert(
            key_owned,
            Field {
                role,
                name: name.to_owned(),
                editor: editor.clone(),
                pending: String::new(),
                dismissed: String::new(),
                error: String::new(),
                selection: 0..0,
                was_focused: false,
                bounds: Rc::new(Cell::new(Bounds::default())),
                placeholder,
                _subscriptions: vec![subscription],
            },
        );
        editor
    }

    fn property(&self, name: &str) -> Option<Property> {
        self.frontmatter.properties().iter().find(|p| p.name == name).cloned()
    }

    fn on_field_event(&mut self, key: &str, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Focus and blur come from `track_focus`.
        if !matches!(event, InputEvent::Focus | InputEvent::Blur) {
            self.on_field(key, event, window, cx);
        }
    }

    fn on_field(&mut self, key: &str, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get(key) else { return };
        let (role, name) = (field.role, field.name.clone());
        let value = field.editor.value(cx);
        match (role, event) {
            (Role::Text, InputEvent::Change) => {
                self.change(&name, PropertyValue::Text(value), cx);
                self.sync_reference(key, window, cx);
            }
            (Role::Number, InputEvent::Change) => {
                // `<input type=number>` takes only number characters; its
                // value is '' while the text isn't a number.
                if !value.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')) {
                    let previous = self.property(&name).map(|p| p.value.display()).unwrap_or_default();
                    self.fields[key].editor.set_value(&previous, window, cx);
                    return;
                }
                let next = if value.is_empty() || !is_html_number(&value) {
                    PropertyValue::Null
                } else {
                    PropertyValue::Number(value.parse::<f64>().unwrap_or(0.))
                };
                if next != PropertyValue::Null || value.is_empty() || !is_html_number(&value) {
                    self.change(&name, next, cx);
                }
            }
            (Role::ListAdd, InputEvent::Change) => {
                let values = match self.property(&name).map(|p| p.value) {
                    Some(PropertyValue::List(values)) => values,
                    _ => Vec::new(),
                };
                let field = self.fields.get_mut(key).unwrap();
                let chips: Vec<String> =
                    if field.pending.is_empty() { values } else { values[..values.len().saturating_sub(1)].to_vec() };
                field.pending = value.clone();
                let mut next = chips;
                if !value.is_empty() {
                    next.push(value);
                }
                self.change(&name, PropertyValue::List(next), cx);
                self.sync_reference(key, window, cx);
            }
            (Role::ListAdd, InputEvent::PressEnter { .. }) => {
                if self.popup.as_ref().is_some_and(|p| p.field == key) {
                    return;
                }
                self.clear_pending(key, window, cx);
            }
            (Role::ListAdd, InputEvent::Blur) => {
                self.close_popup(key, cx);
                self.clear_pending(key, window, cx);
            }
            (Role::Text, InputEvent::Blur) => self.close_popup(key, cx),
            (Role::Text | Role::ListAdd, InputEvent::Focus) => self.sync_reference(key, window, cx),
            (Role::TagAdd, InputEvent::Change) => {
                let field = self.fields.get_mut(key).unwrap();
                field.pending = value;
                field.error.clear();
                self.open_tags(key, cx);
            }
            (Role::TagAdd, InputEvent::Focus) => self.open_tags(key, cx),
            (Role::TagAdd, InputEvent::Blur) => self.close_popup(key, cx),
            (Role::TagAdd, InputEvent::PressEnter { .. }) => {
                let pending = self.fields[key].pending.clone();
                if !pending.trim().is_empty() {
                    self.add_tag(key, &pending, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn clear_pending(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(key) else { return };
        if field.pending.is_empty() && field.editor.value(cx).is_empty() {
            return;
        }
        field.pending.clear();
        field.editor.set_value("", window, cx);
        cx.notify();
    }

    // ----- Suggestions (`ReferenceInput`, `TagInput`, `TagSuggestions`) ---

    fn close_popup(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.popup.as_ref().is_some_and(|popup| popup.field == key) {
            self.popup = None;
            cx.notify();
        }
    }

    /// `ReferenceInput`'s `sync`: a `[[` or `#` query at the caret opens
    /// the list, unless Escape dismissed that query.
    fn sync_reference(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(key) else { return };
        let selection = field.editor.selection(cx);
        field.selection = selection.clone();
        let value = field.editor.value(cx);
        let focused = field.editor.focus_handle(cx).is_focused(window);
        let query = if !focused || selection.start != selection.end {
            None
        } else if let Some(wiki) = wiki_query(&value, selection.end) {
            Some((Mode::Wiki, wiki.from, wiki.end, wiki.query, wiki.suffix))
        } else {
            tag_query(&value, selection.end).map(|tag| (Mode::Tag, tag.from, tag.to, tag.query, String::new()))
        };
        let Some((mode, from, to, text, suffix)) = query else {
            field.dismissed.clear();
            self.close_popup(key, cx);
            return;
        };
        let signature = format!("{}:{from}:{text}", if mode == Mode::Wiki { "wiki" } else { "tag" });
        if signature == field.dismissed {
            self.close_popup(key, cx);
            return;
        }
        let choices: Vec<Choice> = match mode {
            Mode::Wiki => match_wiki_files(&self.wiki_files, &text, self.ranking.as_ref())
                .into_iter()
                .map(|file| Choice { name: file.name.clone(), path: Some(file.path.clone()), count: 0, target: Some(file.target.clone()), create: false })
                .collect(),
            Mode::Tag => match_tags(&self.tags, &text, &[], self.ranking.as_ref()).into_iter().map(choice_of).collect(),
        };
        let previous = self.popup.take().filter(|p| p.field == key && p.mode == mode);
        let selected = match &previous {
            Some(p) if p.query == text => p.selected.min(choices.len().saturating_sub(1)),
            _ => 0,
        };
        let status = if !choices.is_empty() {
            format!("↑↓ choose · Enter or Tab {} · Esc close", if mode == Mode::Wiki { "insert" } else { "add" })
        } else if mode == Mode::Wiki {
            "No matching files".to_owned()
        } else if text.is_empty() {
            "No pages yet".to_owned()
        } else {
            "No matching pages".to_owned()
        };
        self.popup = Some(Popup {
            field: key.to_owned(),
            mode,
            choices,
            selected,
            explicitly_selected: false,
            query: text,
            status,
            from,
            to,
            suffix,
        });
        cx.notify();
    }

    /// `TagSuggestions.update(tags, pending, values, true)` for the tags
    /// field.
    fn open_tags(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get(key) else { return };
        let pending = field.pending.clone();
        let values = match self.property(&field.name).map(|p| p.value) {
            Some(PropertyValue::List(values)) => values,
            _ => Vec::new(),
        };
        let exclude: Vec<&str> = values.iter().map(String::as_str).collect();
        let mut choices: Vec<Choice> = match_tags(&self.tags, &pending, &exclude, self.ranking.as_ref()).into_iter().map(choice_of).collect();
        let clean = clean_tag(&pending);
        let excluded = |name: &str| values.iter().any(|tag| tag.trim_start_matches('#').to_lowercase() == name.to_lowercase());
        if let Some(clean) = &clean
            && !excluded(clean)
            && !self.tags.iter().any(|tag| tag.name.to_lowercase() == clean.to_lowercase())
        {
            choices.push(Choice { name: clean.clone(), path: None, count: 0, target: None, create: true });
        }
        let previous = self.popup.take().filter(|p| p.field == key);
        let changed = previous.as_ref().is_none_or(|p| p.query != pending);
        let explicitly_selected = previous.as_ref().is_some_and(|p| p.explicitly_selected) && !changed;
        let selected = match previous.as_ref().filter(|_| explicitly_selected) {
            Some(p) => {
                let target = p.choices.get(p.selected).map(|c| c.target.clone().unwrap_or_else(|| c.name.clone()));
                choices.iter().position(|c| Some(c.target.clone().unwrap_or_else(|| c.name.clone())) == target).unwrap_or(0)
            }
            None => 0,
        };
        let status = if !choices.is_empty() {
            "↑↓ choose · Enter or Tab add · Esc close".to_owned()
        } else if clean.as_deref().is_some_and(excluded) {
            "This tag is already added".to_owned()
        } else if pending.is_empty() {
            "No pages yet".to_owned()
        } else {
            "No matching pages".to_owned()
        };
        self.popup = Some(Popup {
            field: key.to_owned(),
            mode: Mode::Tag,
            choices,
            selected,
            explicitly_selected,
            query: pending,
            status,
            from: 0,
            to: 0,
            suffix: String::new(),
        });
        cx.notify();
    }

    /// The list's keys (`TagSuggestions.key`); `true` when handled.
    fn popup_key(&mut self, key: &str, action: PopupKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(popup) = self.popup.as_mut().filter(|p| p.field == key) else { return false };
        match action {
            PopupKey::Escape => {
                self.dismiss(key, window, cx);
                return true;
            }
            _ if popup.choices.is_empty() => return false,
            PopupKey::Choose => {
                let index = popup.selected;
                self.choose(index, window, cx);
            }
            PopupKey::Move(delta) => {
                popup.explicitly_selected = true;
                let last = popup.choices.len() as isize - 1;
                popup.selected = (popup.selected as isize + delta).clamp(0, last) as usize;
            }
        }
        cx.notify();
        true
    }

    fn dismiss(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.take() else { return };
        let Some(field) = self.fields.get_mut(&popup.field) else { return };
        match field.role {
            // `dismiss()`: remember the query so it stays closed.
            Role::Text | Role::ListAdd => {
                field.dismissed = format!("{}:{}:{}", if popup.mode == Mode::Wiki { "wiki" } else { "tag" }, popup.from, popup.query);
            }
            // TagInput's Escape: clear the typed tag.
            Role::TagAdd => {
                field.pending.clear();
                field.error.clear();
                field.editor.set_value("", window, cx);
            }
            Role::Number => {}
        }
        let _ = key;
        cx.notify();
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.as_ref() else { return };
        let Some(choice) = popup.choices.get(index).cloned() else { return };
        let key = popup.field.clone();
        let target = choice.target.clone().unwrap_or_else(|| choice.name.clone());
        let Some(field) = self.fields.get(&key) else { return };
        if field.role == Role::TagAdd {
            self.add_tag(&key, &target, window, cx);
            return;
        }
        // ReferenceInput's `accept`.
        let (mode, from, to, suffix) = (popup.mode, popup.from, popup.to, popup.suffix.clone());
        let value = field.editor.value(cx);
        let insert = if mode == Mode::Wiki { format!("{target}{suffix}") } else { tag_text(&target)[1..].to_owned() };
        let (from, to) = (from.min(value.len()), to.min(value.len()).max(from.min(value.len())));
        let next = format!("{}{insert}{}", &value[..from], &value[to..]);
        let caret = from + insert.len();
        self.popup = None;
        let field = self.fields.get_mut(&key).unwrap();
        // A completed simple #tag shouldn't reopen at once.
        field.dismissed = if mode == Mode::Tag { format!("tag:{from}:{insert}") } else { String::new() };
        let editor = field.editor.clone();
        editor.set_value(&next, window, cx);
        editor.set_caret(caret, cx);
        // The new text goes through the field's change path.
        self.on_field(&key, &InputEvent::Change, window, cx);
    }

    /// TagInput's `add`.
    fn add_tag(&mut self, key: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(field) = self.fields.get_mut(key) else { return false };
        let Some(clean) = clean_tag(value) else {
            field.error = "Use a page name without brackets, #, or control characters.".to_owned();
            cx.notify();
            return false;
        };
        let name = field.name.clone();
        field.pending.clear();
        field.error.clear();
        let editor = field.editor.clone();
        editor.set_value("", window, cx);
        self.popup = None;
        let values = match self.property(&name).map(|p| p.value) {
            Some(PropertyValue::List(values)) => values,
            _ => Vec::new(),
        };
        if !values.iter().any(|tag| tag.trim_start_matches('#').to_lowercase() == clean.to_lowercase()) {
            let mut next = values;
            next.push(clean);
            self.change(&name, PropertyValue::List(next), cx);
        }
        window.focus(&editor.focus_handle(cx), cx);
        cx.notify();
        true
    }

    // ----- Adding properties ----------------------------------------------

    fn start_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = true;
        self.error.clear();
        self.add_name.update(cx, |state, cx| state.set_value("", window, cx));
        let handle = self.add_name.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn submit_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.add_name.read(cx).value().to_string();
        if name.is_empty() {
            // `required`: the form doesn't submit.
            return;
        }
        let trimmed = name.trim();
        let value = if self.add_kind == PropertyKind::List || trimmed == "tags" || trimmed == "aliases" {
            PropertyValue::List(Vec::new())
        } else {
            match self.add_kind {
                PropertyKind::Number => PropertyValue::Number(0.),
                PropertyKind::Checkbox => PropertyValue::Bool(false),
                PropertyKind::Date => PropertyValue::Text(chrono::Local::now().format("%Y-%m-%d").to_string()),
                _ => PropertyValue::Text(String::new()),
            }
        };
        let result = add_property(&self.content, &name, &value);
        if self.act(result, cx) {
            self.adding = false;
            self.kind_menu = false;
            self.blur(window, cx);
        }
    }

    // ----- Verification hooks ---------------------------------------------

    /// Focuses the title (`"title"`), a field by key (`"source:text"`,
    /// `"tags:taginput"`, `"related:list"`), or opens the Add property form
    /// (`"add"`), for verification runs.
    pub fn focus_for_test(&mut self, what: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let handle = match what {
            "title" => self.title.read(cx).focus_handle(cx),
            "add" => {
                self.start_add(window, cx);
                return true;
            }
            key => match self.fields.get(key) {
                Some(field) => field.editor.focus_handle(cx),
                None => return false,
            },
        };
        window.focus(&handle, cx);
        cx.notify();
        true
    }

    /// The title field's window bounds at the last paint.
    pub fn title_bounds_for_test(&self) -> Bounds<Pixels> {
        self.title_bounds.get()
    }

    /// The open suggestion list's rows and status, for verification runs.
    pub fn popup_for_test(&self) -> Option<(Vec<String>, String)> {
        self.popup.as_ref().map(|p| (p.choices.iter().map(|c| c.name.clone()).collect(), p.status.clone()))
    }

    /// Every field's window bounds at the last paint, by key.
    pub fn field_bounds_for_test(&self) -> Vec<(String, Bounds<Pixels>)> {
        let mut out: Vec<_> = self.fields.iter().map(|(key, field)| (key.clone(), field.bounds.get())).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The title field's text and whether it has focus.
    pub fn title_for_test(&self, window: &Window, cx: &App) -> (String, bool) {
        (self.title.read(cx).value().to_string(), self.title.read(cx).focus_handle(cx).is_focused(window))
    }

    /// The date field's window bounds at the last paint.
    pub fn date_bounds_for_test(&self) -> Bounds<Pixels> {
        self.date_bounds.get()
    }

    /// A property's value as the header has it, for verification runs.
    pub fn value_for_test(&self, name: &str) -> Option<String> {
        self.property(name).map(|p| p.value.display())
    }

    /// The title error and the Properties error line.
    pub fn errors_for_test(&self) -> (String, String) {
        (self.title_error.clone(), self.error.clone())
    }

    // ----- Rendering ------------------------------------------------------

    fn render_title(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pal = self.pal;
        let entity = cx.entity();
        let enter = entity.clone();
        let escape = entity.clone();
        let bounds = self.title_bounds.clone();
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .id("note-title")
                    .relative()
                    .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
                    .key_context("NoteTitle")
                    .mx(px(-4.))
                    .capture_action(move |_: &Enter, window, cx| {
                        cx.stop_propagation();
                        enter.update(cx, |this, cx| {
                            this.commit_title(cx);
                            this.title_was_focused = false;
                            this.blur(window, cx);
                        });
                    })
                    .capture_action(move |_: &Escape, window, cx| {
                        cx.stop_propagation();
                        escape.update(cx, |this, cx| {
                            this.title_cancelled = true;
                            let title = this.title_text.clone();
                            this.title.update(cx, |state, cx| state.set_value(title, window, cx));
                            this.title_error.clear();
                            this.title_cancelled = false;
                            this.title_was_focused = false;
                            this.blur(window, cx);
                        });
                    })
                    .child(
                        Textarea::new(&self.title)
                            .appearance(false)
                            .with_size(Size::XSmall)
                            .readonly(!self.can_rename)
                            .w_full()
                            .text_size(px(36.))
                            .line_height(px(36. * 1.3))
                            .font_weight(FontWeight::MEDIUM),
                    ),
            )
            .map(|this| {
                if self.title_error.is_empty() {
                    this.child(div().h(px(22.)))
                } else {
                    // `.note-title-field > .property-error { margin: -12px 0 20px }`,
                    // collapsing with the title's 22px margin.
                    this.child(
                        div()
                            .mt(px(10.))
                            .mb(px(20.))
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .text_color(pal.warning)
                            .child(self.title_error.clone()),
                    )
                }
            })
    }

    fn render_heading(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pal = self.pal;
        let collapsed = self.collapsed;
        div()
            .flex()
            .items_center()
            .justify_between()
            .mb(px(10.))
            .child(
                button("properties-toggle", pal)
                    .group("properties-toggle")
                    .ml(px(-20.))
                    .gap(px(5.))
                    .text_size(px(17.))
                    .line_height(px(25.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(if collapsed { "chevron-right" } else { "chevron-down" }, 16., pal.muted))
                    .child("Properties")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.collapsed = !this.collapsed;
                        cx.notify();
                    })),
            )
            .child(
                button("properties-source", pal)
                    .size(px(30.))
                    .opacity(0.65)
                    .child(icon("code-xml", 16., pal.muted).group_hover("properties-source-g", move |s| s.text_color(pal.hover_text)))
                    .group("properties-source-g")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PropertiesEvent::ShowSource))),
            )
    }

    fn render_row(&mut self, property: &Property, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let kind = self.kind_of(property);
        let name = property.name.clone();
        let glyph = if name == "tags" {
            "tags"
        } else if name == "aliases" {
            "arrow-right"
        } else {
            match kind {
                PropertyKind::Date => "calendar-days",
                PropertyKind::Number => "hash",
                PropertyKind::Checkbox => "toggle-left",
                PropertyKind::List => "list",
                _ => "text-align-start",
            }
        };
        let value: AnyElement = if kind == PropertyKind::Unsupported {
            button(SharedString::from(format!("source-{name}")), pal)
                .group("property-source")
                .justify_start()
                .gap(px(8.))
                .px(px(5.))
                .py(px(4.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .text_color(pal.muted)
                .child("Edit in source")
                .child(
                    icon("code-xml", 13., pal.muted)
                        .h(px(16.))
                        .group_hover("property-source", move |s| s.text_color(pal.hover_text)),
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PropertiesEvent::ShowSource)))
                .into_any_element()
        } else if name == "tags" && matches!(property.value, PropertyValue::List(_)) {
            self.render_tags(property, window, cx)
        } else {
            self.render_value(property, kind, window, cx)
        };
        div()
            .id(SharedString::from(format!("row-{name}")))
            .flex()
            .items_start()
            .gap(px(12.))
            .min_h(px(36.))
            .py(px(3.))
            .child(
                div()
                    .w(px(160.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .pt(px(4.))
                    .text_color(pal.muted)
                    .child(icon(glyph, crate::icons::PROPERTY, pal.muted))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name)),
            )
            .child(div().flex_1().min_w_0().child(value))
            .into_any_element()
    }

    /// A text-like input, styled as `.property-value > input`.
    fn render_input(&self, key: &str, editor: &Editor, padding: (f32, f32), window: &Window, cx: &App) -> AnyElement {
        let pal = self.pal;
        let focused = editor.focus_handle(cx).is_focused(window);
        let bounds = self.fields.get(key).map(|f| f.bounds.clone()).unwrap_or_default();
        let (py_, px_) = padding;
        let inner: AnyElement = match editor {
            Editor::Line(state) => Input::new(state)
                .appearance(false)
                // `Input::h` sizes only multi-line inputs; Small is 24px tall.
                .with_size(Size::Small)
                .w_full()
                .px_0()
                .py_0()
                .text_size(px(16.))
                .line_height(px(24.))
                .into_any_element(),
            Editor::Area(state) => div()
                .mx(px(-4.))
                .child(Textarea::new(state).appearance(false).with_size(Size::XSmall).w_full().text_size(px(16.)).line_height(px(24.)))
                .into_any_element(),
        };
        div()
            .relative()
            .w_full()
            .px(px(px_))
            .py(px(py_))
            .border_1()
            .rounded(px(4.))
            .border_color(if focused { pal.border } else { transparent_black() })
            .when(focused, |this| this.bg(pal.quiet_hover))
            .hover(move |style| style.bg(pal.quiet_hover))
            .child(inner)
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .into_any_element()
    }

    fn wrap_reference(&self, key: &str, element: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let (k1, k2, k3, k4, k5, k6, k7) = (key.to_owned(), key.to_owned(), key.to_owned(), key.to_owned(), key.to_owned(), key.to_owned(), key.to_owned());
        let entity = cx.entity();
        let (e1, e2, e3, e4, e5, e6, e7) = (entity.clone(), entity.clone(), entity.clone(), entity.clone(), entity.clone(), entity.clone(), entity.clone());
        let key_for_selection = key.to_owned();
        let selection_entity = entity.clone();
        div()
            .id(SharedString::from(format!("ref-{key}")))
            .w_full()
            .capture_action(move |_: &MoveDown, window, cx| {
                if e1.update(cx, |this, cx| this.popup_key(&k1, PopupKey::Move(1), window, cx)) {
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &MoveUp, window, cx| {
                if e2.update(cx, |this, cx| this.popup_key(&k2, PopupKey::Move(-1), window, cx)) {
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &MovePageDown, window, cx| {
                if e3.update(cx, |this, cx| this.popup_key(&k3, PopupKey::Move(7), window, cx)) {
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &MovePageUp, window, cx| {
                if e4.update(cx, |this, cx| this.popup_key(&k4, PopupKey::Move(-7), window, cx)) {
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &Enter, window, cx| {
                if e5.update(cx, |this, cx| this.popup_key(&k5, PopupKey::Choose, window, cx)) {
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &IndentInline, window, cx| {
                if e6.update(cx, |this, cx| this.popup_key(&k6, PopupKey::Choose, window, cx)) {
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &Escape, window, cx| {
                if e7.update(cx, |this, cx| this.popup_key(&k7, PopupKey::Escape, window, cx)) {
                    cx.stop_propagation();
                }
            })
            // Caret moves (clicks, arrows) re-check the query (`onSelect`).
            .on_key_up(move |_, window, cx| {
                selection_entity.update(cx, |this, cx| this.selection_moved(&key_for_selection, window, cx));
            })
            .child(element)
            .into_any_element()
    }

    fn selection_moved(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get(key) else { return };
        if field.role == Role::TagAdd {
            return;
        }
        if field.editor.selection(cx) != field.selection {
            self.sync_reference(key, window, cx);
        }
    }

    fn render_value(&mut self, property: &Property, kind: PropertyKind, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let name = property.name.clone();
        let key = format!("{name}:{}", kind.name());
        if let (PropertyKind::List, PropertyValue::List(values)) = (kind, &property.value) {
            return self.render_list(&key, &name, values, window, cx);
        }
        if kind == PropertyKind::Checkbox {
            let checked = property.value == PropertyValue::Bool(true);
            let editable = self.editable;
            return div()
                .id(SharedString::from(format!("check-{name}")))
                .mx(px(5.))
                .my(px(8.))
                .size(px(16.))
                .rounded(px(3.))
                .border_1()
                // Chromium's own dark-scheme checkbox; `accent-color: var(--note-link)` when checked.
                .when(!checked, |this| this.bg(rgb(0x3b3b3b)).border_color(rgb(0x858585)))
                .when(checked, |this| this.bg(pal.link).border_color(pal.link))
                .when(!editable, |this| this.opacity(0.5))
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |this| this.child(svg().path(crate::icons::chromium_path("check")).size(px(12.)).text_color(rgb(0x0a0b11))))
                .when(editable, |this| {
                    this.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        this.change(&name, PropertyValue::Bool(!checked), cx);
                    }))
                })
                .into_any_element();
        }
        if !self.editable {
            let empty = property.value.is_empty();
            let display = property.value.display();
            if web_address(&display) {
                return self.render_link(&key, &display, None, cx);
            }
            return div()
                .px(px(5.))
                .py(px(4.))
                .whitespace_normal()
                .text_color(if empty { pal.muted } else { pal.text })
                .child(if empty { "Empty".to_owned() } else { property.value.display() })
                .into_any_element();
        }
        if kind == PropertyKind::Date {
            return self.render_date(property, cx);
        }
        let display = property.value.display();
        let role = if kind == PropertyKind::Number { Role::Number } else { Role::Text };
        let multiline = role == Role::Text && display.contains('\n');
        let editor = self.field(&key, role, &name, &display, multiline, window, cx);
        // A web address shows as a link that opens the page; the row's
        // empty part edits it.
        if role == Role::Text && web_address(&editor.value(cx)) && !editor.focus_handle(cx).is_focused(window) {
            let address = editor.value(cx);
            return self.render_link(&key, &address, Some(editor.focus_handle(cx)), cx);
        }
        let input = self.render_input(&key, &editor, (3., 5.), window, cx);
        if role == Role::Text { self.wrap_reference(&key, input, cx) } else { input }
    }

    /// A web address value: the link opens the page in the browser
    /// (`OpenUrl`); with `edit`, a click beside it focuses the field's
    /// input instead.
    fn render_link(&self, key: &str, address: &str, edit: Option<FocusHandle>, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let follow = cx.entity();
        let link = address.to_owned();
        let editable = edit.is_some();
        div()
            .id(SharedString::from(format!("link-{key}")))
            .w_full()
            .flex()
            .items_center()
            .px(px(5.))
            .py(px(3.))
            .border_1()
            .rounded(px(4.))
            .border_color(transparent_black())
            .when(editable, |this| this.hover(move |style| style.bg(pal.quiet_hover)))
            .child(
                div()
                    .id(SharedString::from(format!("link-text-{key}")))
                    .relative()
                    .min_w_0()
                    .flex_shrink(1.)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .line_height(px(24.))
                    .text_color(pal.link)
                    .cursor_pointer()
                    .hover(move |style| style.text_color(pal.link_hover).underline())
                    .tooltip({
                        let link = link.clone();
                        move |window, cx| gpui_kit::component::tooltip::Tooltip::new(link.clone()).build(window, cx)
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        log::info!("properties: opening {link}");
                        follow.update(cx, |_, cx| cx.emit(PropertiesEvent::OpenUrl(link.clone())));
                    })
                    .child(address.to_owned())
                    .child({
                        let (bounds, key) = (self.link_bounds.clone(), key.to_owned());
                        canvas(move |b, _, _| { bounds.borrow_mut().insert(key.clone(), b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
                    }),
            )
            .when_some(edit, |this, focus| {
                this.child(
                    div()
                        .id(SharedString::from(format!("link-edit-{key}")))
                        .flex_1()
                        .min_w(px(24.))
                        .h(px(24.))
                        .cursor_text()
                        .on_click(move |_, window, cx| focus.focus(window, cx)),
                )
            })
            .into_any_element()
    }

    /// Where property `name`'s web address link was last drawn (for checks).
    pub fn link_bounds_for_test(&self, name: &str) -> Option<Bounds<Pixels>> {
        self.link_bounds.borrow().iter().find(|(key, _)| key.split(':').next() == Some(name)).map(|(_, b)| *b)
    }

    /// `<input type=date>`: the date as Chromium shows it (mm/dd/yyyy) and
    /// its calendar button; clicking opens a calendar.
    fn render_date(&mut self, property: &Property, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let name = property.name.clone();
        let text = match &property.value {
            PropertyValue::Text(value) if value.len() == 10 => format!("{}/{}/{}", &value[5..7], &value[8..10], &value[..4]),
            _ => String::new(),
        };
        let open = self.calendar_for.as_deref() == Some(name.as_str());
        let bounds = self.date_bounds.clone();
        let value = match &property.value {
            PropertyValue::Text(value) => chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok(),
            _ => None,
        };
        div()
            .id(SharedString::from(format!("date-{name}")))
            .relative()
            .h(px(34.))
            .px(px(6.))
            .border_1()
            .rounded(px(4.))
            .border_color(if open { pal.border } else { transparent_black() })
            .when(open, |this| this.bg(pal.quiet_hover))
            .hover(move |style| style.bg(pal.quiet_hover))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .child(
                div()
                    .text_color(if text.is_empty() { pal.muted } else { pal.text })
                    .child(if text.is_empty() { "mm/dd/yyyy".to_owned() } else { text }),
            )
            .child(svg().path(crate::icons::chromium_path("calendar")).size(px(15.)).flex_none().text_color(pal.ui_text).mr(px(1.)))
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.calendar_for.as_deref() == Some(name.as_str()) {
                    this.calendar_for = None;
                } else {
                    this.calendar_for = Some(name.clone());
                    this.calendar.update(cx, |state, cx| state.set_date(Date::Single(value), window, cx));
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn chip(&self, id: String, label: AnyElement, remove: Option<Box<dyn Fn(&mut Window, &mut App)>>) -> AnyElement {
        let pal = self.pal;
        let group = SharedString::from(format!("chip-{id}"));
        div()
            .flex()
            .items_center()
            .gap(px(3.))
            .max_w_full()
            .rounded(px(12.))
            .bg(pal.link_soft)
            .text_color(pal.link)
            .px(px(7.))
            .text_size(px(15.))
            .line_height(px(22.5))
            .child(label)
            .when_some(remove, |this, remove| {
                this.child(
                    div()
                        .id(SharedString::from(format!("remove-{id}")))
                        .group(group.clone())
                        .w(px(16.))
                        .h(px(22.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |style| style.bg(pal.hover))
                        .child(icon("x", 12., pal.link).group_hover(group.clone(), move |s| s.text_color(pal.hover_text)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, window, cx| remove(window, cx)),
                )
            })
            .into_any_element()
    }

    /// A list (`PropertyInput`'s chips and add input).
    fn render_list(&mut self, key: &str, name: &str, values: &[String], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let editable = self.editable;
        let pending = self.fields.get(key).map(|f| f.pending.clone()).unwrap_or_default();
        let chips: Vec<String> = if pending.is_empty() { values.to_vec() } else { values[..values.len().saturating_sub(1)].to_vec() };
        let entity = cx.entity();
        let mut children: Vec<AnyElement> = Vec::new();
        for (index, value) in chips.iter().enumerate() {
            let remove: Option<Box<dyn Fn(&mut Window, &mut App)>> = editable.then(|| {
                let entity = entity.clone();
                let name = name.to_owned();
                let values = values.to_vec();
                Box::new(move |_: &mut Window, cx: &mut App| {
                    let next: Vec<String> = values.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, v)| v.clone()).collect();
                    entity.update(cx, |this, cx| {
                        this.change(&name, PropertyValue::List(next), cx);
                    });
                }) as Box<dyn Fn(&mut Window, &mut App)>
            });
            let label = div().min_w_0().child(value.clone()).into_any_element();
            children.push(self.chip(format!("{key}-{index}"), label, remove));
        }
        if editable {
            let editor = self.field(key, Role::ListAdd, name, "", false, window, cx);
            let placeholder = if values.is_empty() { "Empty" } else { "" };
            if let (Editor::Line(state), Some(field)) = (&editor, self.fields.get_mut(key))
                && field.placeholder != placeholder
            {
                field.placeholder = placeholder;
                state.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
            }
            let input = self.render_input(key, &editor, (1., 5.), window, cx);
            let input = self.wrap_reference(key, input, cx);
            // `flex: 1 1 65px; width: 65px; min-width: 50px`.
            children.push(div().flex_grow(1.).flex_shrink(1.).flex_basis(px(65.)).w(px(65.)).min_w(px(50.)).child(input).into_any_element());
        } else if values.is_empty() {
            children.push(div().px(px(5.)).py(px(4.)).text_color(pal.muted).child("Empty").into_any_element());
        }
        div().flex().flex_wrap().items_center().gap(px(5.)).py(px(3.)).children(children).into_any_element()
    }

    /// The tags (`TagInput`): page chips that open their page, and an add
    /// input with suggestions.
    fn render_tags(&mut self, property: &Property, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let PropertyValue::List(values) = &property.value else { return div().into_any_element() };
        let editable = self.editable;
        let key = "tags:taginput".to_owned();
        let entity = cx.entity();
        let mut children: Vec<AnyElement> = Vec::new();
        for (index, value) in values.iter().enumerate() {
            let shown = value.strip_prefix('#').unwrap_or(value).to_owned();
            let link = page_link(value);
            let follow = entity.clone();
            let group = SharedString::from(format!("tag-link-{index}"));
            let label = div()
                .id(SharedString::from(format!("tag-{index}")))
                .group(group.clone())
                .min_w_0()
                .cursor_pointer()
                .hover(move |style| style.text_color(pal.link_hover))
                .child(shown)
                .on_click(move |_, _, cx| follow.update(cx, |_, cx| cx.emit(PropertiesEvent::Follow(link.clone()))))
                .into_any_element();
            let remove: Option<Box<dyn Fn(&mut Window, &mut App)>> = editable.then(|| {
                let entity = entity.clone();
                let values = values.clone();
                let key = key.clone();
                Box::new(move |window: &mut Window, cx: &mut App| {
                    let next: Vec<String> = values.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, v)| v.clone()).collect();
                    entity.update(cx, |this, cx| {
                        this.change("tags", PropertyValue::List(next), cx);
                        if let Some(field) = this.fields.get(&key) {
                            let handle = field.editor.focus_handle(cx);
                            window.focus(&handle, cx);
                        }
                    });
                }) as Box<dyn Fn(&mut Window, &mut App)>
            });
            children.push(self.chip(format!("tag-{index}"), label, remove));
        }
        let mut below: Vec<AnyElement> = Vec::new();
        if editable {
            let editor = self.field(&key, Role::TagAdd, "tags", "", false, window, cx);
            let field = &self.fields[&key];
            let (pending, error) = (field.pending.clone(), field.error.clone());
            let focused = field.focused(window, cx);
            let bounds = field.bounds.clone();
            let Editor::Line(state) = &editor else { unreachable!() };
            let comma = entity.clone();
            let comma_key = key.clone();
            let plus = entity.clone();
            let plus_key = key.clone();
            let entry = div()
                .id("tag-entry")
                .relative()
                .flex()
                .items_center()
                .min_w(px(100.))
                .max_w_full()
                .flex_1()
                .flex_basis(px(110.))
                .rounded(px(4.))
                .when(focused, |this| this.bg(pal.quiet_hover).border_1().border_color(pal.border).m(px(-1.)))
                .capture_key_down(move |event, window, cx| {
                    if event.keystroke.key == "," && !event.keystroke.modifiers.modified() {
                        cx.stop_propagation();
                        window.prevent_default();
                        comma.update(cx, |this, cx| {
                            let pending = this.fields.get(&comma_key).map(|f| f.pending.clone()).unwrap_or_default();
                            if !pending.trim().is_empty() {
                                this.add_tag(&comma_key, &pending, window, cx);
                            }
                        });
                    }
                })
                .child(div().flex_1().min_w_0().px(px(6.)).py(px(2.)).child(self.wrap_reference(
                    &key,
                    Input::new(state)
                        .appearance(false)
                        .with_size(Size::Small)
                        .w_full()
                        .px_0()
                        .py_0()
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .into_any_element(),
                    cx,
                )))
                .when(!pending.is_empty(), |this| {
                    this.child(
                        button("tag-add", pal)
                            .size(px(26.))
                            .flex_shrink_0()
                            .child(icon("plus", 16., pal.link))
                            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                            .on_click(move |_, window, cx| {
                                plus.update(cx, |this, cx| {
                                    let pending = this.fields.get(&plus_key).map(|f| f.pending.clone()).unwrap_or_default();
                                    this.add_tag(&plus_key, &pending, window, cx);
                                });
                            }),
                    )
                })
                .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
                .into_any_element();
            children.push(entry);
            if !error.is_empty() {
                below.push(div().text_size(px(13.)).line_height(px(19.5)).text_color(pal.warning).child(error).into_any_element());
            } else if !pending.is_empty() {
                below.push(
                    div()
                        .mt(px(4.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(pal.muted)
                        .child("Choose a page, or use + to reference a new one.")
                        .into_any_element(),
                );
            }
        } else if values.is_empty() {
            children.push(div().px(px(5.)).py(px(4.)).text_color(pal.muted).child("Empty").into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .child(div().flex().flex_wrap().items_center().gap(px(5.)).py(px(3.)).children(children))
            .children(below)
            .into_any_element()
    }

    fn render_add(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        if !self.adding {
            return button("add-property", pal)
                .group("add-property")
                .self_start()
                .mt(px(12.))
                .py(px(5.))
                .gap(px(8.))
                .text_size(px(15.))
                .line_height(px(22.5))
                .text_color(pal.muted)
                .child(icon("plus", 16., pal.muted).group_hover("add-property", move |s| s.text_color(pal.hover_text)))
                .child("Add property")
                .on_click(cx.listener(|this, _, window, cx| this.start_add(window, cx)))
                .into_any_element();
        }
        let label = match self.add_kind {
            PropertyKind::List => "List",
            PropertyKind::Date => "Date",
            PropertyKind::Number => "Number",
            PropertyKind::Checkbox => "Checkbox",
            _ => "Text",
        };
        let name_focused = self.add_name.read(cx).focus_handle(cx).is_focused(window);
        let entity = cx.entity();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .mt(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(110.))
                    .px(px(8.))
                    .py(px(5.))
                    .bg(pal.window)
                    .border_1()
                    .border_color(pal.border)
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .text_color(pal.ui_text)
                    .relative()
                    // `input:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px }`.
                    .when(name_focused, |this| {
                        this.child(div().absolute().top(px(-5.)).bottom(px(-5.)).left(px(-5.)).right(px(-5.)).border_2().border_color(pal.accent).rounded(px(9.)))
                    })
                    .child(Input::new(&self.add_name).appearance(false).with_size(Size::XSmall).w_full().px_0().py_0().text_size(px(13.)).line_height(px(19.5))),
            )
            .child(
                div()
                    .id("property-type")
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .bg(pal.code)
                    .text_color(pal.text)
                    .border_1()
                    .border_color(pal.border)
                    .rounded(px(4.))
                    // Chromium sizes a select to its widest option.
                    .w(px(96.))
                    .h(px(32.))
                    .px(px(6.))
                    .justify_between()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .cursor_pointer()
                    .child(label)
                    .child(icon("chevron-down", 12., pal.text))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.kind_menu = !this.kind_menu;
                        cx.notify();
                    }))
                    .when(self.kind_menu, |this| {
                        let options = [
                            ("Text", PropertyKind::Text),
                            ("List", PropertyKind::List),
                            ("Date", PropertyKind::Date),
                            ("Number", PropertyKind::Number),
                            ("Checkbox", PropertyKind::Checkbox),
                        ];
                        let current = self.add_kind;
                        this.child(
                            deferred(
                                anchored().snap_to_window_with_margin(px(8.)).child(
                                    div()
                                        .id("property-type-menu")
                                        .occlude()
                                        .mt(px(30.))
                                        .min_w(px(120.))
                                        .p(px(4.))
                                        .bg(pal.pane)
                                        .border_1()
                                        .border_color(pal.control_border)
                                        .rounded(px(7.))
                                        .shadow_lg()
                                        .font_family(UI_FONT)
                                        .children(options.into_iter().map(|(label, kind)| {
                                            let entity = entity.clone();
                                            div()
                                                .id(label)
                                                .px(px(9.))
                                                .py(px(4.))
                                                .rounded(px(4.))
                                                .cursor_pointer()
                                                .text_color(if kind == current { pal.active_text } else { pal.ui_text })
                                                .when(kind == current, |this| this.bg(pal.active_surface))
                                                .hover(move |style| style.bg(pal.list_hover))
                                                .child(label)
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    entity.update(cx, |this, cx| {
                                                        this.add_kind = kind;
                                                        this.kind_menu = false;
                                                        cx.notify();
                                                    });
                                                })
                                        })),
                                ),
                            )
                            .with_priority(2),
                        )
                    }),
            )
            .child(
                button("create-property", pal)
                    .size(px(30.))
                    .group("create-property")
                    .child(icon("check", 16., pal.muted).group_hover("create-property", move |s| s.text_color(pal.hover_text)))
                    .on_click(cx.listener(|this, _, window, cx| this.submit_add(window, cx))),
            )
            .child(
                button("cancel-property", pal)
                    .size(px(30.))
                    .group("cancel-property")
                    .child(icon("x", 16., pal.muted).group_hover("cancel-property", move |s| s.text_color(pal.hover_text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.adding = false;
                        this.kind_menu = false;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pal = self.pal;
        let popup = self.popup.as_ref()?;
        let field = self.fields.get(&popup.field)?;
        let anchor = field.bounds.get();
        let first = popup.first_visible();
        let end = (first + Popup::ROWS).min(popup.choices.len());
        let entity = cx.entity();
        let rows = popup.choices[first..end].iter().enumerate().map(|(offset, choice)| {
            let index = first + offset;
            let selected = index == popup.selected;
            let entity = entity.clone();
            let name = format!("{}{}{}", if choice.create { "Add " } else { "" }, if popup.mode == Mode::Tag { "#" } else { "" }, choice.name);
            let detail: AnyElement = if choice.create {
                div().child("New page reference").into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .min_w_0()
                    .when_some(choice.path.clone(), |this, path| {
                        this.child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_right().child(path))
                    })
                    .when(popup.mode == Mode::Tag && (choice.count > 0 || choice.path.is_none()), |this| {
                        let group = SharedString::from(format!("suggestion-{index}"));
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .flex_shrink_0()
                                .child(
                                    icon("tag", 12., if selected { pal.active_text } else { pal.muted })
                                        .group_hover(group, move |s| s.text_color(pal.list_hover_text)),
                                )
                                .child(choice.count.to_string()),
                        )
                    })
                    .into_any_element()
            };
            let group = SharedString::from(format!("suggestion-{index}"));
            div()
                .id(("suggestion", index))
                .group(group.clone())
                .h(px(36.))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(9.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_color(if selected { pal.active_text } else { pal.muted })
                .when(selected, |this| this.bg(pal.active_surface))
                .hover(move |style| style.bg(pal.list_hover).text_color(pal.list_hover_text))
                .child(
                    div()
                        .flex_none()
                        .max_w(relative(0.65))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(pal.active_text)
                        .group_hover(group.clone(), move |s| s.text_color(pal.list_hover_text))
                        .child(name),
                )
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(detail))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    entity.update(cx, |this, cx| this.choose(index, window, cx));
                })
        });
        let width = px(360.);
        let position = point(anchor.left(), anchor.bottom() + px(5.));
        Some(
            deferred(
                anchored().position(position).snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id("tag-suggestions")
                        .occlude()
                        .w(width)
                        .bg(pal.pane)
                        .border_1()
                        .border_color(pal.control_border)
                        .rounded(px(7.))
                        .shadow_lg()
                        .p(px(4.))
                        .font_family(UI_FONT)
                        .text_size(px(13.))
                        .line_height(px(13. * 1.4))
                        .text_color(pal.ui_text)
                        .child(div().flex().flex_col().children(rows))
                        .child(div().px(px(8.)).pt(px(7.)).pb(px(3.)).text_size(px(11.)).text_color(pal.muted).child(popup.status.clone())),
                ),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    fn render_calendar(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        let pal = self.pal;
        self.calendar_for.as_ref()?;
        let anchor = self.date_bounds.get();
        Some(
            deferred(
                anchored().position(point(anchor.right() - px(260.), anchor.bottom() + px(4.))).snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id("date-calendar")
                        .occlude()
                        .p(px(12.))
                        .bg(pal.pane)
                        .border_1()
                        .border_color(pal.control_border)
                        .rounded(px(7.))
                        .shadow_lg()
                        .font_family(UI_FONT)
                        .child(Calendar::new(&self.calendar).w(px(236.))),
                ),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    fn render_warning(&self, message: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        // `.properties-warning`: the message and "Open source".
        div()
            .pt(px(18.))
            .pb(px(12.))
            .flex()
            .flex_wrap()
            .items_center()
            .text_size(px(13.))
            .line_height(px(19.5))
            .text_color(pal.warning)
            .child(message)
            .child(
                button("open-source", pal)
                    .px(px(10.))
                    .py(px(7.))
                    .underline()
                    .child("Open source")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PropertiesEvent::ShowSource))),
            )
            .into_any_element()
    }
}

/// The list's keys.
#[derive(Clone, Copy, Debug)]
enum PopupKey {
    Move(isize),
    Choose,
    Escape,
}

fn choice_of(tag: &TagOption) -> Choice {
    Choice { name: tag.name.clone(), path: tag.path.clone(), count: tag.count, target: tag.target.clone(), create: false }
}

/// An HTML valid floating-point number (what `<input type=number>` accepts
/// as a value): `-?(\d+(\.\d+)?|\.\d+)([eE][-+]?\d+)?`.
fn is_html_number(text: &str) -> bool {
    let b = text.strip_prefix('-').unwrap_or(text).as_bytes();
    let (mantissa, exponent) = match b.iter().position(|&c| c == b'e' || c == b'E') {
        Some(e) => (&b[..e], Some(&b[e + 1..])),
        None => (b, None),
    };
    let digits = |s: &[u8]| !s.is_empty() && s.iter().all(u8::is_ascii_digit);
    let mantissa_ok = match mantissa.iter().position(|&c| c == b'.') {
        Some(0) => digits(&mantissa[1..]),
        Some(dot) => digits(&mantissa[..dot]) && digits(&mantissa[dot + 1..]),
        None => digits(mantissa),
    };
    let exponent_ok = exponent.is_none_or(|e| digits(e.strip_prefix(b"-").or_else(|| e.strip_prefix(b"+")).unwrap_or(e)));
    mantissa_ok && exponent_ok
}

impl Focusable for NoteProperties {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for NoteProperties {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The helpers below read these.
        self.pal = Pal::new(cx);
        let pal = self.pal;
        if std::mem::take(&mut self.title_stale) {
            let title = self.title_text.clone();
            self.title.update(cx, |state, cx| state.set_value(title, window, cx));
        }
        if std::mem::take(&mut self.fields_stale) {
            self.sync_fields(window, cx);
        }
        self.track_focus(window, cx);
        let root = div()
            .id("note-properties")
            .track_focus(&self.focus_handle)
            .block_mouse_except_scroll()
            .w_full()
            .flex()
            .flex_col()
            // `.note-properties { font-family: var(--note-font-family); font-size: 16px }`.
            .font_family(crate::editor::theme::body_family(crate::appearance::settings(cx).font_family))
            .text_size(px(16.))
            .line_height(px(24.))
            .text_color(pal.text)
            // Keys a field lets through (Enter, Escape, Up and Down, Tab,
            // Backspace at its start) end here: the header sits inside the
            // editor, which would otherwise act on them too.
            .on_action(|_: &Enter, _, cx| cx.stop_propagation())
            .on_action(|_: &Escape, _, cx| cx.stop_propagation())
            .on_action(|_: &MoveUp, _, cx| cx.stop_propagation())
            .on_action(|_: &MoveDown, _, cx| cx.stop_propagation())
            .on_action(|_: &MovePageUp, _, cx| cx.stop_propagation())
            .on_action(|_: &MovePageDown, _, cx| cx.stop_propagation())
            .on_action(|_: &IndentInline, _, cx| cx.stop_propagation())
            .on_action(|_: &OutdentInline, _, cx| cx.stop_propagation())
            .on_action(|_: &Backspace, _, cx| cx.stop_propagation())
            .on_action(|_: &Delete, _, cx| cx.stop_propagation())
            // Clicking the header's background blurs its fields.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                if !window.default_prevented() {
                    this.blur(window, cx);
                }
            }));
        if let Some(message) = self.warning {
            return root.child(self.render_warning(message, cx));
        }
        let title = self.render_title(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        let valid = self.valid().map(|(properties, can_add)| (properties.to_vec(), can_add));
        let show_heading = valid.is_some() || self.adding;
        if !self.collapsed {
            if let Some((properties, _)) = &valid {
                for property in properties {
                    rows.push(self.render_row(property, window, cx));
                }
            }
        }
        let can_add = valid.as_ref().is_none_or(|(_, can_add)| *can_add);
        let add = (!self.collapsed && self.editable && (self.adding || can_add)).then(|| self.render_add(window, cx));
        let error = (!self.collapsed && !self.error.is_empty()).then(|| {
            div().mt(px(13.)).text_size(px(13.)).line_height(px(19.5)).text_color(pal.warning).child(self.error.clone())
        });
        let popup = self.render_popup(cx);
        let calendar = self.render_calendar(cx);
        let heading = show_heading.then(|| self.render_heading(cx));
        root.child(
            // `.note-properties` is 684px wide where the editor's text
            // column is 680px (its inset counts `.cm-content`'s 2px padding
            // without `.cm-editor`'s -2px margin), so right-aligned controls
            // line up with Electron's.
            div()
                .mr(px(-4.))
                .flex()
                .flex_col()
                .child(title)
                .children(heading)
                .children(rows)
                .children(add)
                .children(error)
                // `.note-properties`' 24px padding and the editor's 12px.
                .child(div().h(px(36.))),
        )
        .children(popup)
        .children(calendar)
    }
}

/// Whether a text property's value is a web address alone (shown as a link).
fn web_address(value: &str) -> bool {
    let value = value.trim();
    (value.starts_with("https://") || value.starts_with("http://")) && value.len() > 8 && !value.contains(char::is_whitespace)
}
