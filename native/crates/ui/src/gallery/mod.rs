//! The gallery: every token and component, organized, in every state
//! (docs/design-system.md, The gallery). The app's Design system applet
//! hosts [`Gallery`]; its stories live here, beside the components, so a
//! new component and its page land together.

pub mod actions;
mod display;
mod foundations;
mod inputs;
mod more;
mod overlays;
pub mod story;

use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::components::*;
use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Size, Type};

/// A page of the gallery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Colour,
    Typography,
    Sizing,
    Elevation,
    Icons,
    Button,
    IconButton,
    Segmented,
    Checkbox,
    Switch,
    Radio,
    TextField,
    Select,
    Field,
    Tabs,
    ListItem,
    Badge,
    Chip,
    Kbd,
    Tooltip,
    Card,
    Progress,
    EmptyState,
    Dialog,
    Menu,
    Slider,
    Stepper,
    TextArea,
    ChoiceTile,
    Swatch,
    Calendar,
    Toolbar,
    Disclosure,
    Pager,
    Callout,
    Banner,
    ChoiceRow,
    Toast,
    IconTile,
    Popover,
    Scope,
    FilterTabs,
    Composer,
    ChatParts,
    Charts,
}

impl Page {
    pub const ALL: [Page; 45] = [
        Page::Colour,
        Page::Typography,
        Page::Sizing,
        Page::Elevation,
        Page::Icons,
        Page::Scope,
        Page::Button,
        Page::IconButton,
        Page::Segmented,
        Page::FilterTabs,
        Page::Toolbar,
        Page::Composer,
        Page::Checkbox,
        Page::Switch,
        Page::Radio,
        Page::TextField,
        Page::TextArea,
        Page::Select,
        Page::Field,
        Page::Slider,
        Page::Stepper,
        Page::ChoiceTile,
        Page::Swatch,
        Page::Calendar,
        Page::Tabs,
        Page::ListItem,
        Page::Disclosure,
        Page::Pager,
        Page::Badge,
        Page::Chip,
        Page::Kbd,
        Page::Tooltip,
        Page::Card,
        Page::Progress,
        Page::Charts,
        Page::EmptyState,
        Page::Callout,
        Page::Banner,
        Page::ChoiceRow,
        Page::Toast,
        Page::IconTile,
        Page::ChatParts,
        Page::Dialog,
        Page::Menu,
        Page::Popover,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Page::Colour => "Colour",
            Page::Typography => "Typography",
            Page::Sizing => "Sizing & spacing",
            Page::Elevation => "Radius & elevation",
            Page::Icons => "Icons",
            Page::Button => "Button",
            Page::IconButton => "Icon button",
            Page::Segmented => "Segmented control",
            Page::FilterTabs => "Filter tabs",
            Page::Checkbox => "Checkbox",
            Page::Switch => "Switch",
            Page::Radio => "Radio group",
            Page::TextField => "Text field",
            Page::Select => "Select",
            Page::Field => "Form field",
            Page::Tabs => "Tabs",
            Page::ListItem => "List item",
            Page::Badge => "Badge",
            Page::Chip => "Chip",
            Page::Kbd => "Keyboard shortcut",
            Page::Tooltip => "Tooltip",
            Page::Card => "Card",
            Page::Progress => "Progress & spinner",
            Page::Charts => "Charts",
            Page::EmptyState => "Empty state",
            Page::Dialog => "Dialog",
            Page::Menu => "Menu",
            Page::Scope => "Theme scope",
            Page::Popover => "Popover & menu rows",
            Page::IconTile => "Icon tile",
            Page::Toast => "Toast",
            Page::Callout => "Callout",
            Page::Banner => "Banner",
            Page::ChoiceRow => "Choice row",
            Page::Pager => "Pager",
            Page::Disclosure => "Disclosure",
            Page::Toolbar => "Toolbar",
            Page::Calendar => "Calendar",
            Page::Swatch => "Swatch",
            Page::ChoiceTile => "Choice tile",
            Page::TextArea => "Text area",
            Page::Stepper => "Stepper",
            Page::Slider => "Slider",
            Page::Composer => "Composer controls",
            Page::ChatParts => "Chat parts",
        }
    }

    /// A stable id, for state and the checks' pictures.
    pub fn id(self) -> &'static str {
        match self {
            Page::Colour => "colour",
            Page::Typography => "typography",
            Page::Sizing => "sizing",
            Page::Elevation => "elevation",
            Page::Icons => "icons",
            Page::Button => "button",
            Page::IconButton => "icon-button",
            Page::Segmented => "segmented",
            Page::FilterTabs => "filter-tabs",
            Page::Checkbox => "checkbox",
            Page::Switch => "switch",
            Page::Radio => "radio",
            Page::TextField => "text-field",
            Page::Select => "select",
            Page::Field => "field",
            Page::Tabs => "tabs",
            Page::ListItem => "list-item",
            Page::Badge => "badge",
            Page::Chip => "chip",
            Page::Kbd => "kbd",
            Page::Tooltip => "tooltip",
            Page::Card => "card",
            Page::Progress => "progress",
            Page::Charts => "charts",
            Page::EmptyState => "empty-state",
            Page::Dialog => "dialog",
            Page::Menu => "menu",
            Page::Scope => "scope",
            Page::Popover => "popover",
            Page::IconTile => "icon-tile",
            Page::Toast => "toast",
            Page::Callout => "callout",
            Page::Banner => "banner",
            Page::ChoiceRow => "choice-row",
            Page::Pager => "pager",
            Page::Disclosure => "disclosure",
            Page::Toolbar => "toolbar",
            Page::Calendar => "calendar",
            Page::Swatch => "swatch",
            Page::ChoiceTile => "choice-tile",
            Page::TextArea => "text-area",
            Page::Stepper => "stepper",
            Page::Slider => "slider",
            Page::Composer => "composer",
            Page::ChatParts => "chat-parts",
        }
    }

    pub fn from_id(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.id() == id)
    }

    pub fn group(self) -> &'static str {
        match self {
            Page::Colour | Page::Typography | Page::Sizing | Page::Elevation | Page::Icons | Page::Scope => "Foundations",
            Page::Button | Page::IconButton | Page::Segmented | Page::FilterTabs | Page::Toolbar | Page::Composer => "Actions",
            Page::Checkbox
            | Page::Switch
            | Page::Radio
            | Page::TextField
            | Page::TextArea
            | Page::Select
            | Page::Field
            | Page::Slider
            | Page::Stepper
            | Page::ChoiceTile
            | Page::ChoiceRow
            | Page::Swatch
            | Page::Calendar => "Inputs",
            Page::Tabs | Page::ListItem | Page::Disclosure | Page::Pager => "Navigation",
            Page::Badge
            | Page::Chip
            | Page::Kbd
            | Page::Tooltip
            | Page::Card
            | Page::Progress
            | Page::Charts
            | Page::EmptyState
            | Page::Callout
            | Page::Banner
            | Page::Toast
            | Page::IconTile
            | Page::ChatParts => "Display",
            Page::Dialog | Page::Menu | Page::Popover => "Overlays",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Page::Colour => "palette",
            Page::Typography => "type",
            Page::Sizing => "ruler",
            Page::Elevation => "layers",
            Page::Icons => "shapes",
            Page::Button => "mouse-pointer-click",
            Page::IconButton => "square-mouse-pointer",
            Page::Segmented => "columns-3",
            Page::FilterTabs => "list-filter",
            Page::Checkbox => "square-check",
            Page::Switch => "toggle-right",
            Page::Radio => "circle-dot",
            Page::TextField => "text-cursor-input",
            Page::Select => "chevrons-up-down",
            Page::Field => "rows-3",
            Page::Tabs => "panel-top",
            Page::ListItem => "list",
            Page::Badge => "badge",
            Page::Chip => "tag",
            Page::Kbd => "keyboard",
            Page::Tooltip => "message-square",
            Page::Card => "square",
            Page::Progress => "loader",
            Page::Charts => "chart-area",
            Page::EmptyState => "inbox",
            Page::Dialog => "app-window",
            Page::Menu => "menu",
            Page::Slider => "sliders-horizontal",
            Page::Stepper => "diff",
            Page::TextArea => "pilcrow",
            Page::ChoiceTile => "layout-grid",
            Page::Swatch => "palette",
            Page::Calendar => "calendar-days",
            Page::Toolbar => "panel-top",
            Page::Disclosure => "chevron-right",
            Page::Pager => "arrow-left-right",
            Page::Callout => "info",
            Page::Banner => "panel-bottom",
            Page::ChoiceRow => "list-checks",
            Page::Toast => "message-square-text",
            Page::IconTile => "square-dashed",
            Page::Popover => "panel-bottom",
            Page::Scope => "swatch-book",
            Page::Composer => "send-horizontal",
            Page::ChatParts => "messages-square",
        }
    }

    /// The probe of the page's sidebar row (`story::probed`).
    pub fn nav_probe(self) -> &'static str {
        match self {
            Page::Colour => "nav-colour",
            Page::Typography => "nav-typography",
            Page::Sizing => "nav-sizing",
            Page::Elevation => "nav-elevation",
            Page::Icons => "nav-icons",
            Page::Button => "nav-button",
            Page::IconButton => "nav-icon-button",
            Page::Segmented => "nav-segmented",
            Page::FilterTabs => "nav-filter-tabs",
            Page::Checkbox => "nav-checkbox",
            Page::Switch => "nav-switch",
            Page::Radio => "nav-radio",
            Page::TextField => "nav-text-field",
            Page::Select => "nav-select",
            Page::Field => "nav-field",
            Page::Tabs => "nav-tabs",
            Page::ListItem => "nav-list-item",
            Page::Badge => "nav-badge",
            Page::Chip => "nav-chip",
            Page::Kbd => "nav-kbd",
            Page::Tooltip => "nav-tooltip",
            Page::Card => "nav-card",
            Page::Progress => "nav-progress",
            Page::Charts => "nav-charts",
            Page::EmptyState => "nav-empty-state",
            Page::Dialog => "nav-dialog",
            Page::Menu => "nav-menu",
            Page::Scope => "nav-scope",
            Page::Popover => "nav-popover",
            Page::IconTile => "nav-icon-tile",
            Page::Toast => "nav-toast",
            Page::Callout => "nav-callout",
            Page::Banner => "nav-banner",
            Page::ChoiceRow => "nav-choice-row",
            Page::Pager => "nav-pager",
            Page::Disclosure => "nav-disclosure",
            Page::Toolbar => "nav-toolbar",
            Page::Calendar => "nav-calendar",
            Page::Swatch => "nav-swatch",
            Page::ChoiceTile => "nav-choice-tile",
            Page::TextArea => "nav-text-area",
            Page::Stepper => "nav-stepper",
            Page::Slider => "nav-slider",
            Page::Composer => "nav-composer",
            Page::ChatParts => "nav-chat-parts",
        }
    }

    const GROUPS: [&str; 6] = ["Foundations", "Actions", "Inputs", "Navigation", "Display", "Overlays"];
}

/// Previews theme `Some(i)` of the host's list across the app without
/// saving it, or restores the saved one (`None`).
pub type PreviewTheme = Rc<dyn Fn(Option<usize>, &mut App)>;

/// The gallery's view.
pub struct Gallery {
    page: Page,
    scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    focus_handle: FocusHandle,
    themes: Vec<SharedString>,
    previewing: Option<usize>,
    preview: Option<PreviewTheme>,
    /// The demos' state, so the examples work.
    pub demo: Demo,
}

/// What the interactive examples change; public so the checks can read it.
pub struct Demo {
    pub clicks: usize,
    pub last: Option<SharedString>,
    pub loading: bool,
    pub switches: [bool; 3],
    pub checks: [bool; 3],
    pub radio: Option<usize>,
    pub segment: usize,
    pub icon_segment: usize,
    pub filter_tab: usize,
    pub tab: usize,
    pub pill_tab: usize,
    pub select: Option<usize>,
    pub chips: Vec<SharedString>,
    pub filters: [bool; 3],
    pub list: usize,
    pub dialog_open: bool,
    pub query: Entity<InputState>,
    pub email: Entity<InputState>,
    pub invalid: Entity<InputState>,
    pub filled: Entity<InputState>,
    pub empty: Entity<InputState>,
    pub slider: f32,
    pub stepper: usize,
    pub note: Entity<gpui_kit::component::input::TextareaState>,
    /// The text area page's longer note and empty one.
    pub note_long: Entity<gpui_kit::component::input::TextareaState>,
    pub note_empty: Entity<gpui_kit::component::input::TextareaState>,
    /// The select page's open menu, drawn in place as a specimen.
    pub select_menu: Entity<gpui_kit::component::menu::PopupMenu>,
    /// Disabled specimens' own states (a disabled `Input` disables its
    /// state, which would grey every field drawn from the same one).
    pub disabled_text: Entity<InputState>,
    pub note_disabled: Entity<gpui_kit::component::input::TextareaState>,
    pub tile: usize,
    pub swatch: usize,
    /// The calendar's month, from October 2026, and its chosen day.
    pub month: i32,
    pub day: Option<(i32, u32, u32)>,
    pub disclosure: bool,
    pub pager: usize,
    /// The charts page's hovered day.
    pub chart_hover: Option<usize>,
}

impl Gallery {
    pub fn new(window: &mut Window, cx: &mut Context<Gallery>) -> Gallery {
        let input = |placeholder: &str, value: &str, window: &mut Window, cx: &mut Context<Gallery>| {
            let (placeholder, value) = (placeholder.to_owned(), value.to_owned());
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let demo = Demo {
            clicks: 0,
            last: None,
            loading: false,
            switches: [true, false, true],
            checks: [true, false, false],
            radio: Some(0),
            segment: 1,
            icon_segment: 0,
            filter_tab: 0,
            tab: 0,
            pill_tab: 1,
            select: Some(0),
            chips: vec!["reading".into(), "music/theory".into(), "project".into()],
            filters: [true, false, false],
            list: 1,
            dialog_open: false,
            query: input("Search notes", "", window, cx),
            email: input("you@example.com", "macklin", window, cx),
            invalid: input("Folder", "Inbox/../..", window, cx),
            filled: input("Title", "Weekly review", window, cx),
            empty: input("Untitled", "", window, cx),
            slider: 16.,
            stepper: 2,
            note: cx.new(|cx| {
                gpui_kit::component::input::TextareaState::new(window, cx)
                    .placeholder("Add a note…")
                    .default_value("A thought about this passage.")
            }),
            note_long: cx.new(|cx| {
                gpui_kit::component::input::TextareaState::new(window, cx)
                    .placeholder("Add a note…")
                    .default_value("Compare with the second chapter: the argument there assumes the reader already accepts the premise.")
            }),
            disabled_text: input("Folder", "~/Notes/Sync", window, cx),
            note_disabled: cx.new(|cx| {
                gpui_kit::component::input::TextareaState::new(window, cx)
                    .placeholder("Add a note…")
                    .default_value("A thought about this passage.")
            }),
            note_empty: cx.new(|cx| gpui_kit::component::input::TextareaState::new(window, cx).placeholder("Add a note…")),
            select_menu: gpui_kit::component::menu::PopupMenu::build(window, cx, |menu, _, _| {
                ["Notolibra", "Tokyo Night", "Gruvbox Dark", "Solarized Dark"]
                    .into_iter()
                    .enumerate()
                    .fold(menu, |menu, (index, name)| menu.item(gpui_kit::component::menu::PopupMenuItem::new(name).checked(index == 1)))
            }),
            tile: 2,
            swatch: 0,
            month: 0,
            day: Some((2026, 10, 24)),
            disclosure: false,
            pager: 1,
            chart_hover: None,
        };
        Gallery {
            page: Page::Button,
            scroll: ScrollHandle::new(),
            nav_scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            themes: Vec::new(),
            previewing: None,
            preview: None,
            demo,
        }
    }

    /// The host's themes, previewed by the header's theme menu.
    pub fn with_themes(mut self, names: Vec<SharedString>, preview: PreviewTheme) -> Gallery {
        self.themes = names;
        self.preview = Some(preview);
        self
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// Scrolls the sidebar so `page`'s row shows.
    pub fn reveal(&mut self, page: Page, cx: &mut Context<Gallery>) {
        cx.notify();
        // The sidebar list's children: each group's header and rows (the
        // title is pinned above the list).
        // The page's group header goes to the top, so the group shows whole
        // under the pinned title rather than cut off at its first rows.
        let mut index = 0;
        for group in Page::GROUPS {
            let header = index;
            index += 1;
            for each in Page::ALL.into_iter().filter(|p| p.group() == group) {
                if each == page {
                    self.nav_scroll.scroll_to_top_of_item(header);
                    return;
                }
                index += 1;
            }
        }
    }

    pub fn set_page(&mut self, page: Page, cx: &mut Context<Gallery>) {
        if self.page != page {
            self.page = page;
            self.scroll.set_offset(point(px(0.), px(0.)));
            story::clear_probes();
            cx.notify();
        }
    }

    /// Scrolls the page's content to `y` below its top (checks picture long
    /// pages in parts).
    pub fn scroll_page_to(&mut self, y: Pixels, cx: &mut Context<Gallery>) {
        self.scroll.set_offset(point(px(0.), -y));
        cx.notify();
    }

    /// How far the page's content scrolls, and the height it shows at once.
    pub fn page_extent(&self) -> (Pixels, Pixels) {
        (self.scroll.max_offset().y, self.scroll.bounds().size.height)
    }

    /// The page content's bounds in the window.
    pub fn page_bounds(&self) -> Bounds<Pixels> {
        self.scroll.bounds()
    }

    /// The theme being previewed, if any.
    pub fn previewing(&self) -> Option<usize> {
        self.previewing
    }

    /// Previews theme `index` (`None` restores the saved theme).
    pub fn preview_theme(&mut self, index: Option<usize>, cx: &mut Context<Gallery>) {
        self.previewing = index;
        if let Some(preview) = self.preview.clone() {
            preview(index, cx);
        }
        cx.notify();
    }

    /// Records an example's action for the page's readout and the checks.
    fn act(&mut self, what: &str, cx: &mut Context<Gallery>) {
        self.demo.clicks += 1;
        self.demo.last = Some(SharedString::from(what.to_owned()));
        cx.notify();
    }

    fn sidebar(&self, cx: &mut Context<Gallery>) -> impl IntoElement {
        let c = *crate::colors(cx);
        let mut list: Vec<AnyElement> = Vec::new();
        for group in Page::GROUPS {
            list.push(SectionHeader::new(group).overline().px(px(16.)).pt(px(12.)).pb(px(4.)).into_any_element());
            for page in Page::ALL.into_iter().filter(|page| page.group() == group) {
                list.push(
                    div()
                        .px(px(8.))
                        .pb(px(1.))
                        .child(story::probe_full(
                            page.nav_probe(),
                            ListItem::new(SharedString::from(format!("gallery-nav-{}", page.id())), page.name())
                                .icon(page.icon())
                                .with_size(Size::Sm)
                                .selected(page == self.page)
                                .on_click(cx.listener(move |this, _, _, cx| this.set_page(page, cx))),
                        ))
                        .into_any_element(),
                );
            }
        }
        // The title is pinned at the top, level with the page's top bar, and
        // the groups scroll under it.
        div()
            .flex_none()
            .w(px(220.))
            .h_full()
            .flex()
            .flex_col()
            .bg(c.surface_sunken)
            .border_r_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .h(px(44.))
                    .px(px(16.))
                    .border_b_1()
                    .border_color(c.border)
                    .child(Icon::new("swatch-book").color(c.accent))
                    .child(div().text_style(Type::BodyStrong).text_color(c.foreground).child("Design system")),
            )
            // A short fade of the sidebar's own colour under the title, so a
            // row scrolled half under it dissolves rather than being cut.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("gallery-sidebar")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.nav_scroll)
                            .pt(px(4.))
                            .pb(px(8.))
                            .children(list),
                    )
                    .child(div().absolute().top_0().left_0().right_0().h(px(16.)).bg(linear_gradient(
                        180.,
                        linear_color_stop(c.surface_sunken, 0.),
                        linear_color_stop(c.surface_sunken.opacity(0.), 1.),
                    ))),
            )
    }

    fn toolbar(&self, cx: &mut Context<Gallery>) -> impl IntoElement {
        let c = *crate::colors(cx);
        let names = self.themes.clone();
        let current = self.previewing;
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(44.))
            .px(px(16.))
            .border_b_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_style(Type::Small)
                    .text_color(c.muted_foreground)
                    .child(self.page.group())
                    .child(Icon::new("chevron-right").size(crate::IconSize::Xs))
                    .child(div().text_color(c.foreground).font_weight(FontWeight::MEDIUM).child(self.page.name())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(current.is_some(), |d| d.child(Badge::new("Previewing").tone(Tone::Warning).dot()))
                    .when(!names.is_empty(), |d| {
                        let mut options: Vec<SharedString> = vec!["Saved theme".into()];
                        options.extend(names.iter().cloned());
                        d.child(
                            Select::new("gallery-theme")
                                .with_size(Size::Sm)
                                .options(options)
                                .selected(Some(current.map_or(0, |i| i + 1)))
                                .w(px(170.))
                                .on_change(cx.listener(|this, index: &usize, _, cx| this.preview_theme(index.checked_sub(1), cx))),
                        )
                    }),
            )
    }
}

impl Focusable for Gallery {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *crate::colors(cx);
        let content = match self.page {
            Page::Colour => foundations::colour(cx).into_any_element(),
            Page::Typography => foundations::typography(cx).into_any_element(),
            Page::Sizing => foundations::sizing(cx).into_any_element(),
            Page::Elevation => foundations::elevation(cx).into_any_element(),
            Page::Icons => foundations::icons(cx).into_any_element(),
            Page::Button => actions::button(self, cx).into_any_element(),
            Page::IconButton => actions::icon_button(self, cx).into_any_element(),
            Page::Segmented => actions::segmented(self, cx).into_any_element(),
            Page::FilterTabs => more::filter_tabs(self, cx).into_any_element(),
            Page::Checkbox => inputs::checkbox(self, cx).into_any_element(),
            Page::Switch => inputs::switch(self, cx).into_any_element(),
            Page::Radio => inputs::radio(self, cx).into_any_element(),
            Page::TextField => inputs::text_field(self, cx).into_any_element(),
            Page::Select => inputs::select(self, cx).into_any_element(),
            Page::Field => inputs::field(self, cx).into_any_element(),
            Page::Tabs => display::tabs(self, cx).into_any_element(),
            Page::ListItem => display::list_item(self, cx).into_any_element(),
            Page::Badge => display::badge(cx).into_any_element(),
            Page::Chip => display::chip(self, cx).into_any_element(),
            Page::Kbd => display::kbd(cx).into_any_element(),
            Page::Tooltip => display::tooltip(cx).into_any_element(),
            Page::Card => display::card(self, cx).into_any_element(),
            Page::Progress => display::progress(cx).into_any_element(),
            Page::Charts => display::charts(self, cx).into_any_element(),
            Page::EmptyState => display::empty_state(self, cx).into_any_element(),
            Page::Dialog => overlays::dialog(self, window, cx).into_any_element(),
            Page::Menu => overlays::menu(self, window, cx).into_any_element(),
            Page::Scope => more::scope(self, cx).into_any_element(),
            Page::Popover => more::popover(self, cx).into_any_element(),
            Page::IconTile => more::icon_tile(cx).into_any_element(),
            Page::Toast => more::toast(cx).into_any_element(),
            Page::Callout => more::callout(cx).into_any_element(),
            Page::Banner => more::banner(cx).into_any_element(),
            Page::ChoiceRow => more::choice_row(cx).into_any_element(),
            Page::Pager => more::pager(self, cx).into_any_element(),
            Page::Disclosure => more::disclosure(self, cx).into_any_element(),
            Page::Toolbar => more::toolbar(self, cx).into_any_element(),
            Page::Calendar => more::calendar(self, cx).into_any_element(),
            Page::Swatch => more::swatch(self, cx).into_any_element(),
            Page::ChoiceTile => more::choice_tile(self, cx).into_any_element(),
            Page::TextArea => more::text_area(self, cx).into_any_element(),
            Page::Stepper => more::stepper(self, cx).into_any_element(),
            Page::Slider => more::slider(self, cx).into_any_element(),
            Page::Composer => more::composer(self, cx).into_any_element(),
            Page::ChatParts => more::chat_parts(self, cx).into_any_element(),
        };
        div()
            .id("gallery")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .bg(c.background)
            .font_family(FONT)
            .text_style(Type::Body)
            .text_color(c.foreground)
            .child(self.sidebar(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.toolbar(cx))
                    .child(div().id("gallery-content").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).child(content)),
            )
    }
}

/// A readout of the examples' last action, for pages with live examples.
fn readout(gallery: &Gallery, cx: &App) -> Div {
    let c = crate::colors(cx);
    let text = match &gallery.demo.last {
        Some(last) => format!("Last action: {last} · {} in all", gallery.demo.clicks),
        None => "Try the examples: the last action shows here.".to_owned(),
    };
    div().text_style(Type::Small).text_color(c.muted_foreground).child(text)
}
