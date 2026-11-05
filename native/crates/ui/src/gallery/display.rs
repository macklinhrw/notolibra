//! Navigation and display: tabs, list items, badges, chips, keyboard
//! shortcuts, tooltips, cards, progress, empty states.

use gpui_kit::*;


use super::story::{caption, code, page, page_header, probe, row, section, specimen};
use super::{Gallery, readout};
use crate::components::*;
use crate::state::Interaction;
use crate::tokens::{IconSize, Size, Type};
use crate::StyledExt as _;

pub fn tabs(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let names = ["Mentions", "Outline", "Properties"];
    let underline = Tabs::new("tabs-live").tab(TabItem::new("Mentions").count(12)).tab("Outline").tab("Properties").selected(gallery.demo.tab).on_change(cx.listener(move |this, index: &usize, _, cx| {
        this.demo.tab = *index;
        this.act(names[*index], cx);
    }));
    let pills = Tabs::new("tabs-pill").variant(TabsVariant::Pill).tab(TabItem::new("All").icon("layout-grid")).tab(TabItem::new("Notes").icon("file-text")).tab(TabItem::new("Books").icon("book-open")).tab(TabItem::new("Web").icon("globe").disabled(true)).selected(gallery.demo.pill_tab).on_change(cx.listener(|this, index: &usize, _, cx| {
        this.demo.pill_tab = *index;
        this.act(["All", "Notes", "Books", "Web"][*index], cx);
    }));
    let states = specimen(cx)
        .child(row("Hover", [Tabs::new("tabs-h").tabs(["One", "Two", "Three"]).force_state(Some((1, Interaction::Hover))).into_any_element()], cx))
        .child(row("Focus", [Tabs::new("tabs-f").tabs(["One", "Two", "Three"]).force_state(Some((0, Interaction::FocusVisible))).into_any_element()], cx))
        .child(row("Pill hover", [Tabs::new("tabs-ph").variant(TabsVariant::Pill).tabs(["One", "Two", "Three"]).force_state(Some((1, Interaction::Hover))).into_any_element()], cx))
        .child(row("Pill focus", [Tabs::new("tabs-pf").variant(TabsVariant::Pill).tabs(["One", "Two", "Three"]).force_state(Some((0, Interaction::FocusVisible))).into_any_element()], cx))
        .child(row("Disabled", [Tabs::new("tabs-d").tab("One").tab(TabItem::new("Two").disabled(true)).tab("Three").into_any_element()], cx))
        .child(row("Small pills", [Tabs::new("tabs-sm").variant(TabsVariant::Pill).with_size(Size::Sm).tabs(["Day", "Week", "Month"]).selected(2).into_any_element()], cx));
    page(cx)
        .child(page_header("Tabs", "Views of one surface (a sidebar's sections, a dialog's pages); not the workspace's pane tabs. Tab stops on the current tab; ← and → move and choose.", "ui::Tabs", cx))
        .child(section("Underline", None, specimen(cx).child(probe("tabs-live", underline)).child(readout(gallery, cx)), cx))
        .child(section("Pills", None, specimen(cx).child(pills), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("Tabs::new(\"sidebar\")\n    .tab(TabItem::new(\"Mentions\").count(12))\n    .tab(\"Outline\")\n    .variant(TabsVariant::Pill)\n    .selected(self.tab)\n    .on_change(cx.listener(|this, index: &usize, _, cx| ..))", cx), cx))
}

pub fn list_item(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let entries: [(&str, &str, &str, Option<&str>); 5] = [
        ("folder", "Projects", "", Some("12")),
        ("file-text", "Weekly review", "Projects", None),
        ("file-text", "Reading list", "Inbox", None),
        ("book-open", "The Design of Everyday Things", "Books", None),
        ("globe", "Tailwind CSS — Utility-first", "Saved pages", None),
    ];
    let c = *crate::colors(cx);
    let list = div().w(px(380.)).p(px(6.)).rounded(crate::radius::LG).bg(c.surface_sunken).flex().flex_col().gap(px(1.)).children(entries.into_iter().enumerate().map(|(index, (icon, label, detail, count))| {
        let mut item = ListItem::new(SharedString::from(format!("li-{index}")), label)
            .icon(icon)
            .indent(usize::from(index > 0 && index < 3))
            .selected(gallery.demo.list == index)
            .hover_action(Button::new(SharedString::from(format!("li-more-{index}"))).icon("ellipsis").quiet().with_size(Size::Xs).tooltip("More"))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.demo.list = index;
                this.act(label, cx);
            }));
        if !detail.is_empty() {
            item = item.detail(detail);
        }
        if let Some(count) = count {
            item = item.trailing(count);
        }
        item.into_any_element()
    }));
    let states = specimen(cx)
        .child(div().w(px(380.)).p(px(6.)).rounded(crate::radius::LG).bg(c.surface_sunken).flex().flex_col().gap(px(1.)).child(ListItem::new("li-rest", "Rest").icon("file-text")).child(ListItem::new("li-hover", "Hover").icon("file-text").force_state(Some(Interaction::Hover)).hover_action(Button::new("li-hover-more").icon("ellipsis").quiet().with_size(Size::Xs))).child(ListItem::new("li-sel", "Selected").icon("file-text").selected(true)).child(ListItem::new("li-focus", "Focus").icon("file-text").force_state(Some(Interaction::FocusVisible))).child(ListItem::new("li-dis", "Disabled").icon("file-text").disabled(true)).child(ListItem::new("li-kbd", "With shortcut").icon("search").trailing(Kbd::new("⌘K"))).child(ListItem::new("li-two", "Two lines").icon("calendar-days").description("Thursday 10:00 · Weekly planning with the team, then reviews").with_size(Size::Lg)).child(ListItem::new("li-tree", "Tree branch").tree(Some(true)).icon("folder").trailing("4")));
    page(cx)
        .child(page_header("List item", "A row in a list, tree or sidebar: icon, label, muted detail, trailing count or shortcut, and actions that appear on hover.", "ui::ListItem", cx))
        .child(section("Example", None, specimen(cx).child(list).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("ListItem::new(id, \"Weekly review\")\n    .icon(\"file-text\")\n    .detail(\"Projects\")\n    .indent(depth)\n    .selected(is_current)\n    .hover_action(Button::new(\"more\").icon(\"ellipsis\").quiet().with_size(Size::Xs))\n    .on_click(cx.listener(|this, _, _, cx| ..))", cx), cx))
}

pub fn badge(cx: &App) -> Div {
    let soft = Tone::ALL.into_iter().map(|tone| Badge::new(tone.name()).tone(tone).into_any_element());
    let solid = Tone::ALL.into_iter().map(|tone| Badge::new(tone.name()).tone(tone).solid().into_any_element());
    let outline = Tone::ALL.into_iter().map(|tone| Badge::new(tone.name()).tone(tone).outline().into_any_element());
    let dots = [Badge::new("Synced").tone(Tone::Success).dot(), Badge::new("Offline").tone(Tone::Warning).dot(), Badge::new("Failed").tone(Tone::Danger).dot(), Badge::new("Draft").dot()].map(IntoElement::into_any_element);
    let counts = [Badge::new("3").tone(Tone::Accent).solid(), Badge::new("99+").tone(Tone::Danger).solid(), Badge::new("12")].map(IntoElement::into_any_element);
    // Badge::count sits on an icon's corner (unread items): a smaller round pill.
    let c = *crate::colors(cx);
    let corner = |id: &'static str, icon: &'static str, n: &'static str| div().id(id).relative().size(px(28.)).flex().items_center().justify_center().rounded(crate::radius::MD).bg(c.foreground.opacity(0.06)).child(Icon::new(icon).color(c.muted_foreground)).child(Badge::count(n).border_2().border_color(c.surface).absolute().top(px(-7.)).left(px(16.))).into_any_element();
    let corners = [corner("bc-1", "bell", "2"), corner("bc-2", "inbox", "9+")];
    page(cx)
        .child(page_header("Badge", "A status or a count beside something. Not interactive; for values the person can click or remove, use a chip.", "ui::Badge", cx))
        .child(section("Tones", None, specimen(cx).child(row("Soft", soft, cx)).child(row("Solid", solid, cx)).child(row("Outline", outline, cx)).child(row("Status", dots, cx)).child(row("Counts", counts, cx)).child(row("Corner counts", corners, cx)), cx))
        .child(section("Usage", None, code("Badge::new(\"Synced\").tone(Tone::Success).dot()\nBadge::new(\"3\").tone(Tone::Accent).solid()", cx), cx))
}

pub fn chip(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let tags: Vec<AnyElement> = gallery
        .demo
        .chips
        .clone()
        .into_iter()
        .map(|tag| {
            let removed = tag.clone();
            Chip::new(SharedString::from(format!("chip-{tag}")), format!("#{tag}"))
                .on_remove(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.demo.chips.retain(|t| *t != removed);
                    this.act(&format!("Removed #{removed}"), cx);
                }))
                .into_any_element()
        })
        .collect();
    let filter_names = ["Open", "Due today", "Starred"];
    let filters: Vec<AnyElement> = filter_names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let name = *name;
            Chip::new(SharedString::from(format!("filter-{index}")), name)
                .selected(gallery.demo.filters[index])
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.demo.filters[index] = !this.demo.filters[index];
                    this.act(&format!("{name}: {}", if this.demo.filters[index] { "on" } else { "off" }), cx);
                }))
                .into_any_element()
        })
        .collect();
    let tones = Tone::ALL.into_iter().map(|tone| Chip::new(SharedString::from(format!("chip-tone-{}", tone.name())), tone.name()).tone(tone).into_any_element());
    let states = [Chip::new("chip-rest", "Rest").into_any_element(), Chip::new("chip-hover", "Hover").force_hover(true).into_any_element(), Chip::new("chip-sel", "Selected").selected(true).into_any_element(), Chip::new("chip-sel-hover", "Selected, hover").selected(true).force_hover(true).into_any_element(), Chip::new("chip-focus", "Focus").force_focus(true).into_any_element(), Chip::new("chip-dis", "Disabled").disabled(true).on_remove(|_, _, _| {}).into_any_element(), Chip::new("chip-icon", "With icon").icon("calendar-days").into_any_element()];
    page(cx)
        .child(page_header("Chip", "A value among values: tags, property entries, filters. Removable chips have an ×; clickable ones toggle like filters.", "ui::Chip", cx))
        .child(section("Example", None, specimen(cx).child(row("Removable", tags, cx)).child(row("Filters", filters, cx)).child(readout(gallery, cx)), cx))
        .child(section("Tones and states", None, specimen(cx).child(row("Tones", tones, cx)).child(row("States", states, cx)), cx))
        .child(section("Usage", None, code("Chip::new(id, \"#reading\").on_remove(cx.listener(|this, _, _, cx| ..))\nChip::new(id, \"Due today\").selected(on).on_click(cx.listener(|this, _, _, cx| ..))", cx), cx))
}

pub fn kbd(cx: &App) -> Div {
    let shortcuts = [("Search everything", "⌘K"), ("New note", "⌘N"), ("Command palette", "⇧⌘P"), ("Close tab", "⌘W"), ("Toggle sidebar", "⌘\\"), ("Cancel", "Esc"), ("Confirm", "⌘↩")];
    let c = *crate::colors(cx);
    let list = div().w(px(360.)).flex().flex_col().children(shortcuts.into_iter().enumerate().map(|(i, (what, keys))| div().flex().items_center().justify_between().h(px(32.)).border_t(px(if i > 0 { 1. } else { 0. })).border_color(c.border).child(div().text_color(c.foreground).child(what)).child(Kbd::new(keys))));
    let inline = div().flex().items_center().flex_wrap().gap(px(6.)).text_color(c.muted_foreground).child("Press").child(Kbd::new("⌘K")).child("to search, or").child(Kbd::new("Esc")).child("to close.");
    let contexts = div()
        .flex()
        .items_start()
        .gap(px(24.))
        .child(Button::new("kbd-btn").label("Search").icon("search").shortcut("⌘K").outline())
        .child(tooltip::bubble(&Tip::new("Bold").shortcut("⌘B"), cx))
        .child(Panel::popover().w(px(220.)).child(MenuRow::new("kbd-row", "Copy link").icon("link").hint(Kbd::new("⇧⌘C"))).child(MenuRow::new("kbd-row-2", "Duplicate").icon("copy").hint(Kbd::new("⌘D")).active(true)));
    // A cap follows its row: on the keyboard's row it keeps its fill over
    // the highlight; on a disabled row it fades with the label.
    let rows = Panel::popover()
        .w(px(240.))
        .child(MenuRow::new("kbd-st-1", "Rest").icon("copy").hint(Kbd::new("⌘D")))
        .child(MenuRow::new("kbd-st-2", "Highlighted").icon("copy").hint(Kbd::new("⌘D")).active(true))
        .child(MenuRow::new("kbd-st-3", "Disabled").icon("copy").hint(Kbd::new("⌘D")).disabled(true));
    let buttons = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(Button::new("kbd-st-b1").label("Search").icon("search").shortcut("⌘K").outline())
        .child(Button::new("kbd-st-b2").label("Search").icon("search").shortcut("⌘K").outline().force_state(Some(crate::Interaction::Hover)))
        .child(Button::new("kbd-st-b3").label("Search").icon("search").shortcut("⌘K").outline().disabled(true));
    page(cx)
        .child(page_header("Keyboard shortcut", "Keys as keycaps: one cap per key combination, modifiers joined to their key as macOS menus write them. In tooltips, menus, buttons and help.", "ui::Kbd", cx))
        .child(section("Shortcut list", None, specimen(cx).child(list), cx))
        .child(section("In context", Some("Inline in text, in a button, a tooltip and menu rows (on the keyboard's row too). Inside a button the shortcut is plain muted text: the button is already the cap."), specimen(cx).child(inline).child(contexts), cx))
        .child(section("States", Some("A cap has no states of its own; it follows the row or button it sits in: rest, highlighted or hovered, disabled."), specimen(cx).child(row("Menu rows", [rows.into_any_element()], cx)).child(row("Button", [buttons.into_any_element()], cx)), cx))
        .child(section("Usage", None, code("Kbd::new(\"⇧⌘P\")   // one cap: ⇧⌘P\nKbd::new(\"⌘ Enter\") // two caps: ⌘  Enter", cx), cx))
}

pub fn tooltip(cx: &App) -> Div {
    let hover = [
        Button::new("tt-bold").icon("bold").outline().tooltip_with(Tip::new("Bold").shortcut("⌘B")).into_any_element(),
        Button::new("tt-link").icon("link").outline().tooltip_with(Tip::new("Insert link").shortcut("⌘K")).into_any_element(),
        probe("tt-plain", Button::new("tt-plain").label("Hover me").outline().tooltip("A tooltip names an action in a few words")).into_any_element(),
    ];
    let c = *crate::colors(cx);
    // A tooltip as it shows: under its trigger, 4 px away, over the window.
    let anchored = |id: &'static str, icon: &'static str, tip: Tip| div().flex().flex_col().items_start().gap(px(4.)).child(Button::new(id).icon(icon).quiet().force_state(Some(crate::Interaction::Hover))).child(tooltip::bubble(&tip, cx));
    let shown = div()
        .flex()
        .items_start()
        .gap(px(32.))
        .p(px(24.))
        .rounded(crate::tokens::radius::LG)
        .bg(c.background)
        .child(anchored("tt-a1", "bold", Tip::new("Bold").shortcut("⌘B")))
        .child(anchored("tt-a2", "columns-2", Tip::new("Split right")))
        .child(anchored("tt-a3", "link", Tip::new("Copy the link to this block").shortcut("⌥⌘C")))
        .child(anchored("tt-a4", "refresh-cw", Tip::new("Sync now").detail("Last synced 2 minutes ago")));
    // The trigger through its states, the tip where it shows: gpui shows
    // tooltips on hover only, after 500 ms; keyboard focus shows the ring,
    // and the tip's text is the control's accessible name.
    let frame = |id: &'static str, what: &'static str, state: Option<crate::Interaction>, shown: bool| {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.))
            .w(px(150.))
            .child(super::story::caption(what, cx).mb(px(6.)))
            .child(Button::new(id).icon("bold").quiet().force_state(state))
            .child(if shown { tooltip::bubble(&Tip::new("Bold").shortcut("⌘B"), cx) } else { div().h(px(28.)) })
    };
    let behaviour = div()
        .flex()
        .items_start()
        .gap(px(16.))
        .p(px(24.))
        .rounded(crate::tokens::radius::LG)
        .bg(c.background)
        .child(frame("tt-b1", "Rest: no tip", None, false))
        .child(frame("tt-b2", "Hover, after 500 ms", Some(crate::Interaction::Hover), true))
        .child(frame("tt-b3", "Keyboard focus: ring only", Some(crate::Interaction::FocusVisible), false));
    page(cx)
        .child(page_header("Tooltip", "Names an action, with its shortcut. Every icon-only control has one; it is also the control's accessible name.", "ui::Tip, ui::tip(..)", cx))
        .child(section("Shown", Some("Under the hovered control, on the window's colour: a name, a shortcut, a muted detail line."), specimen(cx).child(shown), cx))
        .child(section("Behaviour", Some("Hover shows the tip after 500 ms and leaving hides it. Keyboard focus shows the ring; screen readers read the tip's text as the control's name."), specimen(cx).child(behaviour), cx))
        .child(section("On hover", Some("Hover the buttons: tooltips appear after a short delay and follow gpui's hide rules."), specimen(cx).child(row("Buttons", hover, cx)), cx))
        .child(section("Usage", None, code("Button::new(\"bold\").icon(\"bold\").tooltip_with(Tip::new(\"Bold\").shortcut(\"⌘B\"))\ndiv().id(\"x\").tooltip(ui::tip(\"Copy link\"))", cx), cx))
}

pub fn card(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let c = *crate::colors(cx);
    let plain = Card::new()
        .w(px(300.))
        .child(SectionHeader::new("Saved pages").description("Pages saved from the browser"))
        .child(div().text_style(Type::Small).text_color(c.muted_foreground).child("128 pages · 14 this week"))
        .child(div().flex().gap(px(8.)).mt(px(4.)).child(Button::new("card-open").label("Open folder").outline().with_size(Size::Sm).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Open folder", cx)))));
    let raised = Card::new().raised().w(px(300.)).child(SectionHeader::new("Recording").description("00:42 · 128 notes").action(Icon::new("piano").size(IconSize::Lg).color(c.accent))).child(div().mt(px(4.)).child(Progress::new(0.4)));
    let sunken = Card::new().sunken().w(px(300.)).child(SectionHeader::new("Well").description("A step below the surface")).child(div().text_style(Type::Small).text_color(c.muted_foreground).child("Groups content inside a pane without lifting it."));
    page(cx)
        .child(page_header("Card", "A surface grouping related content. Bordered by default; raised when it floats; sunken as a well. Section headers title them.", "ui::Card, ui::SectionHeader", cx))
        .child(section("Variants", None, specimen(cx).child(div().flex().flex_wrap().items_start().gap(px(20.)).child(plain).child(raised).child(sunken)).child(readout(gallery, cx)), cx))
        .child(section("Section headers", None, specimen(cx).child(div().flex().flex_col().gap(px(12.)).child(SectionHeader::new("Appearance").description("Theme and note typography").action(Button::new("sh-reset").label("Reset").outline().with_size(Size::Sm))).child(separator(cx)).child(SectionHeader::new("Recent").overline()).child(div().flex().flex_col().child(ListItem::new("sh-r1", "Weekly review").icon("file-text")).child(ListItem::new("sh-r2", "Reading list").icon("file-text")))), cx))
        .child(section("Usage", None, code("Card::new().raised().p_3().child(SectionHeader::new(\"Saved pages\").description(\"…\"))", cx), cx))
}

pub fn progress(cx: &App) -> Div {
    let bars = [0., 0.25, 0.6, 1.].map(|value| div().w(px(360.)).flex().items_center().gap(px(12.)).child(div().flex_1().child(Progress::new(value))).child(caption(format!("{:.0}%", value * 100.), cx).w(px(56.)).flex_none().flex().justify_end().tabular_nums()).into_any_element());
    // Tones share the bars' column and caption column, so every track starts and ends at one x.
    let tones = [Tone::Accent, Tone::Success, Tone::Warning, Tone::Danger].map(|tone| div().w(px(360.)).flex().items_center().gap(px(12.)).child(div().flex_1().child(Progress::new(0.7).tone(tone))).child(caption(tone.name(), cx).w(px(56.)).flex_none().flex().justify_end()).into_any_element());
    let spinners = IconSize::ALL.into_iter().enumerate().map(|(index, size)| Spinner::new(("spinner", index)).size(size).into_any_element());
    page(cx)
        .child(page_header("Progress & spinner", "A bar for a known fraction (imports, downloads); a spinner when the end isn't known. Buttons show their own spinner with .loading(true), or .busy(true) to stay clickable (the browser's reload, which then stops the load).", "ui::Progress, ui::RangeMeter, ui::StepMark, ui::Spinner", cx))
        .child(section("Progress", None, specimen(cx).children(bars).children(tones), cx))
        .child(section(
            "Range meter",
            Some("A measurement and its uncertainty: the band runs from the low end to the high end, the dot is the estimate, and the marks are the bars it is judged against (Learn's skill estimates)."),
            specimen(cx)
                .child(div().w(px(320.)).child(RangeMeter::new(0.5, 0.2, 0.8).mark(0.6, "pass").mark(0.8, "mastery").labels(true)))
                .child(div().w(px(320.)).child(RangeMeter::new(0.82, 0.72, 0.9).mark(0.6, "pass").mark(0.8, "mastery").labels(true)))
                .child(div().w(px(320.)).child(RangeMeter::new(0.93, 0.87, 0.97).tone(Tone::Success).mark(0.6, "pass").mark(0.8, "mastery").labels(true)))
                .child(row("Without labels", [div().w(px(160.)).child(RangeMeter::new(0.4, 0.25, 0.6).mark(0.6, "pass")).into_any_element()], cx)),
            cx,
        ))
        .child(section(
            "Step marks",
            Some("Where one step of a sequence stands: to do, now, partly done or due, done, and credited without being done (a placement). Learn's course page and unit popup."),
            specimen(cx).child(row("Steps", [Step::ToDo, Step::Now, Step::Partly, Step::Done, Step::Credited].map(|step| div().flex().items_center().gap(px(6.)).child(StepMark::new(step)).child(caption(match step { Step::ToDo => "To do", Step::Now => "Now", Step::Partly => "Partly", Step::Done => "Done", Step::Credited => "Credited" }, cx)).into_any_element()), cx)),
            cx,
        ))
        .child(section("Spinner", None, specimen(cx).child(row("Sizes", spinners, cx)).child(row("In a button", [Button::new("spin-btn").label("Importing").outline().loading(true).into_any_element(), Button::new("spin-busy").icon("rotate-cw").quiet().small().busy(true).tooltip("Stop loading").into_any_element(), caption("busy icon button (stays clickable)", cx).into_any_element()], cx)), cx))
        .child(section("Usage", None, code("Progress::new(done as f32 / total as f32).tone(Tone::Success)\nRangeMeter::new(estimate, low, high).mark(0.6, \"pass\").mark(0.8, \"mastery\").labels(true)\nSpinner::new(\"loading\").size(IconSize::Sm)\nStepMark::new(Step::Now)", cx), cx))
}

pub fn empty_state(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let c = *crate::colors(cx);
    let pane = EmptyState::new("No saved pages yet")
        .icon("file-down")
        .description("Save a web page from the browser's toolbar and it lands here as a note.")
        .action(Button::new("empty-open").label("Open the browser").primary().on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Open the browser", cx))))
        .action(Button::new("empty-learn").label("How it works").outline());
    let search = EmptyState::new("No results for “quantum”").icon("search").description("Check the spelling, or search all vaults.").action(Button::new("empty-all").label("Search all vaults").outline().on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.act("Search all vaults", cx))));
    // A stand-in pane: content from a fixed top inset, so pictures and
    // titles line up across panes whatever their text's length.
    let stand_in = |state: EmptyState| div().w(px(380.)).h(px(260.)).flex().flex_col().items_center().pt(px(16.)).rounded(crate::radius::LG).border_1().border_color(c.border).child(state);
    page(cx)
        .child(page_header("Empty state", "What a pane or list shows with nothing in it: what's missing, why, and the next step.", "ui::EmptyState", cx))
        .child(section("Example", None, specimen(cx).child(div().flex().gap(px(20.)).child(stand_in(pane)).child(stand_in(search))).child(readout(gallery, cx)), cx))
        .child(section("States", Some("Still filling (busy), and the actions hovered and focused from the keyboard."), specimen(cx).child(div().flex().gap(px(20.))
            .child(stand_in(EmptyState::new("Indexing your vault").busy(true).description("Search works once the first pass finishes, in about a minute.")))
            .child(stand_in(EmptyState::new("No saved pages yet").icon("file-down").description("Save a web page from the browser's toolbar.")
                .action(Button::new("empty-st-primary").label("Open the browser").primary().force_state(Some(Interaction::Hover)))
                .action(Button::new("empty-st-outline").label("How it works").outline().force_state(Some(Interaction::FocusVisible)))))), cx))
        .child(section("Usage", None, code("EmptyState::new(\"No saved pages yet\")\n    .icon(\"file-down\")\n    .description(\"…\")\n    .action(Button::new(\"open\").label(\"Open the browser\").primary().with_size(Size::Sm))", cx), cx))
}
