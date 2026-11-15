//! Inputs: checkboxes, switches, radios, text fields, selects, form fields.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::story::{code, page, page_header, probe, row, section, specimen};
use super::{Gallery, readout};
use crate::components::*;
use crate::state::Interaction;
use crate::styled::StyledExt as _;
use crate::tokens::Size;

pub fn checkbox(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let labels = ["Wrap long lines", "Show line numbers", "Spell check"];
    let all = gallery.demo.checks.iter().all(|c| *c);
    let some = gallery.demo.checks.iter().any(|c| *c);
    let parent = Checkbox::new("check-all").label("Editor options").checked(all).indeterminate(some && !all).on_change(cx.listener(
        |this, checked: &bool, _, cx| {
            this.demo.checks = [*checked; 3];
            this.act(if *checked { "Checked all" } else { "Cleared all" }, cx);
        },
    ));
    let children = labels.iter().enumerate().map(|(index, label)| {
        let label = *label;
        let probe_name = ["check-0", "check-1", "check-2"][index];
        probe(
            probe_name,
            Checkbox::new(SharedString::from(format!("check-{index}"))).label(label).checked(gallery.demo.checks[index]).on_change(
                cx.listener(move |this, checked: &bool, _, cx| {
                    this.demo.checks[index] = *checked;
                    this.act(&format!("{label}: {}", if *checked { "on" } else { "off" }), cx);
                }),
            ),
        )
        .into_any_element()
    });
    let example = specimen(cx)
        .child(probe("check-all", parent))
        .child(div().pl(px(24.)).flex().flex_col().gap(px(8.)).children(children))
        .child(readout(gallery, cx));
    let cb = |id: &'static str, label: &'static str| Checkbox::new(id).label(label);
    let states = specimen(cx)
        .child(row(
            "Unchecked",
            [
                cb("cb-off", "Rest").into_any_element(),
                cb("cb-off-h", "Hover").force_state(Some(Interaction::Hover)).into_any_element(),
                cb("cb-off-p", "Pressed").force_state(Some(Interaction::Pressed)).into_any_element(),
                cb("cb-off-f", "Focus").force_state(Some(Interaction::FocusVisible)).into_any_element(),
                cb("cb-off-d", "Disabled").disabled(true).into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Checked",
            [
                cb("cb-on", "Rest").checked(true).into_any_element(),
                cb("cb-on-h", "Hover").checked(true).force_state(Some(Interaction::Hover)).into_any_element(),
                cb("cb-on-p", "Pressed").checked(true).force_state(Some(Interaction::Pressed)).into_any_element(),
                cb("cb-on-f", "Focus").checked(true).force_state(Some(Interaction::FocusVisible)).into_any_element(),
                cb("cb-on-d", "Disabled").checked(true).disabled(true).into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Mixed",
            [
                cb("cb-mixed", "Rest").indeterminate(true).into_any_element(),
                cb("cb-mixed-h", "Hover").indeterminate(true).force_state(Some(Interaction::Hover)).into_any_element(),
                cb("cb-mixed-p", "Pressed").indeterminate(true).force_state(Some(Interaction::Pressed)).into_any_element(),
                cb("cb-mixed-f", "Focus").indeterminate(true).force_state(Some(Interaction::FocusVisible)).into_any_element(),
                cb("cb-mixed-d", "Disabled").indeterminate(true).disabled(true).into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Invalid",
            [
                cb("cb-invalid", "Accept the terms").invalid(true).into_any_element(),
                cb("cb-invalid-f", "Focus").invalid(true).force_state(Some(Interaction::FocusVisible)).into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Description",
            [Checkbox::new("cb-desc")
                .label("Sync attachments")
                .description("Images and PDFs larger than 25 MB stay on this Mac.")
                .checked(true)
                .w(px(360.))
                .into_any_element()],
            cx,
        ));
    page(cx)
        .child(page_header("Checkbox", "An option that's on or off, saved with the rest of a form, or one of many selected in a list. Space toggles; a mixed parent checks all.", "ui::Checkbox", cx))
        .child(section("Example", None, example, cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("Checkbox::new(\"wrap\")\n    .label(\"Wrap long lines\")\n    .description(\"…\")\n    .checked(self.wrap)            // .indeterminate(true) for a mixed parent\n    .on_change(cx.listener(|this, checked: &bool, _, cx| this.set_wrap(*checked, cx)))", cx), cx))
}

pub fn switch(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let rows = [
        ("Automatic snippet expansion", "Expand shortcuts as you type."),
        ("Pair math delimiters", "Close dollar signs and brackets."),
        ("Show the ribbon", "Icons for applets at the window's left edge."),
    ];
    let live = rows.iter().enumerate().map(|(index, (title, description))| {
        let title = *title;
        Field::new(title)
            .help(*description)
            .inline()
            .control(probe(
                ["switch-0", "switch-1", "switch-2"][index],
                Switch::new(SharedString::from(format!("switch-{index}")))
                    .checked(gallery.demo.switches[index])
                    .accessibility_label(title)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        this.demo.switches[index] = *on;
                        this.act(&format!("{title}: {}", if *on { "on" } else { "off" }), cx);
                    })),
            ))
            .w_full()
            .into_any_element()
    });
    let sw = |id: &'static str| Switch::new(id);
    let set = |checked: bool, prefix: &'static str| -> [AnyElement; 5] {
        let id = |suffix: &str| SharedString::from(format!("{prefix}-{suffix}"));
        [
            Switch::new(id("rest")).checked(checked).into_any_element(),
            Switch::new(id("hover")).checked(checked).force_state(Some(Interaction::Hover)).into_any_element(),
            Switch::new(id("pressed")).checked(checked).force_state(Some(Interaction::Pressed)).into_any_element(),
            Switch::new(id("focus")).checked(checked).force_state(Some(Interaction::FocusVisible)).into_any_element(),
            Switch::new(id("disabled")).checked(checked).disabled(true).into_any_element(),
        ]
    };
    let c = *crate::colors(cx);
    let states = specimen(cx)
        .child(row(
            "",
            ["Rest", "Hover", "Pressed", "Focus", "Disabled"].map(|name| {
                div().w(px(54.)).text_style(crate::tokens::Type::Caption).text_color(c.muted_foreground).child(name).into_any_element()
            }),
            cx,
        ))
        .child(row("Off", set(false, "sw-off").map(|el| div().w(px(54.)).child(el).into_any_element()), cx))
        .child(row("On", set(true, "sw-on").map(|el| div().w(px(54.)).child(el).into_any_element()), cx))
        .child(row(
            "Compact",
            [sw("sw-sm").with_size(Size::Sm).into_any_element(), sw("sw-sm-on").with_size(Size::Sm).checked(true).into_any_element()],
            cx,
        ))
        .child(row("With label", [Switch::new("sw-label").label("Dark mode for pages").checked(true).into_any_element()], cx));
    let live: Vec<AnyElement> = live.collect();
    let count = live.len();
    let list = div().w_full().max_w(px(520.)).flex().flex_col().children(live.into_iter().enumerate().map(|(index, row)| {
        div().py(px(12.)).when(index + 1 < count, |d| d.border_b_1().border_color(c.border)).child(row).into_any_element()
    }));
    page(cx)
        .child(page_header("Switch", "A setting that applies the moment it changes. In settings rows, the label and help go on the left, the switch on the right.", "ui::Switch", cx))
        .child(section("Example", None, specimen(cx).max_w(px(600.)).gap(px(4.)).child(list).child(div().pt(px(8.)).child(readout(gallery, cx))), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("Field::new(\"Pair math delimiters\")\n    .help(\"Close dollar signs and brackets.\")\n    .inline()\n    .control(Switch::new(\"pairs\").checked(on).on_change(cx.listener(|this, on: &bool, _, cx| ..)))", cx), cx))
}

pub fn radio(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let choices = [
        Choice::new("Inbox").description("New notes go to the inbox folder."),
        Choice::new("Beside the current note").description("New notes go into the open note's folder."),
        Choice::new("Vault root").description("New notes go to the top of the vault."),
    ];
    let live =
        RadioGroup::new("radio-live").options(choices).selected(gallery.demo.radio).on_change(cx.listener(|this, index: &usize, _, cx| {
            this.demo.radio = Some(*index);
            this.act(["Inbox", "Beside the current note", "Vault root"][*index], cx);
        }));
    let states = specimen(cx)
        .child(row(
            "Horizontal",
            [RadioGroup::new("radio-h").options(["Small", "Medium", "Large"]).selected(Some(1)).horizontal().into_any_element()],
            cx,
        ))
        .child(row(
            "Hover",
            [
                RadioGroup::new("radio-hover").options(["Not chosen"]).force_state(Some((0, Interaction::Hover))).into_any_element(),
                RadioGroup::new("radio-hover-on")
                    .options(["Chosen"])
                    .selected(Some(0))
                    .force_state(Some((0, Interaction::Hover)))
                    .into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Pressed",
            [
                RadioGroup::new("radio-pressed").options(["Not chosen"]).force_state(Some((0, Interaction::Pressed))).into_any_element(),
                RadioGroup::new("radio-pressed-on")
                    .options(["Chosen"])
                    .selected(Some(0))
                    .force_state(Some((0, Interaction::Pressed)))
                    .into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "Focus",
            [
                RadioGroup::new("radio-focus-off")
                    .options(["Not chosen"])
                    .force_state(Some((0, Interaction::FocusVisible)))
                    .into_any_element(),
                RadioGroup::new("radio-focus")
                    .options(["Chosen"])
                    .selected(Some(0))
                    .force_state(Some((0, Interaction::FocusVisible)))
                    .into_any_element(),
            ],
            cx,
        ))
        .child(row(
            "One disabled",
            [RadioGroup::new("radio-dis")
                .options([Choice::new("Enabled"), Choice::new("Disabled").disabled(true)])
                .selected(Some(0))
                .horizontal()
                .into_any_element()],
            cx,
        ))
        .child(row(
            "All disabled",
            [RadioGroup::new("radio-dis-all")
                .options(["Chosen", "Other"])
                .selected(Some(0))
                .horizontal()
                .disabled(true)
                .into_any_element()],
            cx,
        ));
    page(cx)
        .child(page_header("Radio group", "One of a few choices that need explaining, all visible. Tab enters at the chosen radio; ↑ and ↓ move and choose. For two or three short modes, use a segmented control.", "ui::RadioGroup", cx))
        .child(section("Example", None, specimen(cx).child(probe("radio-live", live)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("RadioGroup::new(\"location\")\n    .options([Choice::new(\"Inbox\").description(\"…\"), Choice::new(\"Vault root\")])\n    .selected(Some(self.location))\n    .on_change(cx.listener(|this, index: &usize, _, cx| ..))", cx), cx))
}

pub fn text_field(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let d = &gallery.demo;
    let example = specimen(cx)
        .child(row(
            "Search",
            [probe("query", TextField::new(&d.query).leading_icon("search").trailing(Kbd::new("⌘K")).cleanable().w(px(320.)))
                .into_any_element()],
            cx,
        ))
        .child(row("Plain", [TextField::new(&d.filled).w(px(320.)).into_any_element()], cx))
        .child(row("Placeholder", [TextField::new(&d.empty).w(px(320.)).into_any_element()], cx))
        .child(row("Filled", [TextField::new(&d.filled).filled().leading_icon("globe").w(px(320.)).into_any_element()], cx));
    let states = specimen(cx)
        .child(row("Hover", [TextField::new(&d.filled).force_state(Some(Interaction::Hover)).w(px(240.)).into_any_element()], cx))
        .child(row("Focus", [TextField::new(&d.email).force_state(Some(Interaction::FocusVisible)).w(px(240.)).into_any_element()], cx))
        .child(row("Invalid", [TextField::new(&d.invalid).invalid(true).w(px(240.)).into_any_element()], cx))
        .child(row(
            "Invalid, focus",
            [TextField::new(&d.invalid).invalid(true).force_state(Some(Interaction::FocusVisible)).w(px(240.)).into_any_element()],
            cx,
        ))
        .child(row("Disabled", [TextField::new(&d.disabled_text).disabled(true).w(px(240.)).into_any_element()], cx))
        .child(row(
            "Filled, hover",
            [TextField::new(&d.filled).filled().force_state(Some(Interaction::Hover)).w(px(240.)).into_any_element()],
            cx,
        ))
        .child(row(
            "Filled, focus",
            [TextField::new(&d.email).filled().force_state(Some(Interaction::FocusVisible)).w(px(240.)).into_any_element()],
            cx,
        ));
    let sizes = specimen(cx).children(Size::ALL.into_iter().map(|size| {
        row(size.name(), [TextField::new(&d.filled).with_size(size).leading_icon("file-text").w(px(280.)).into_any_element()], cx)
    }));
    page(cx)
        .child(page_header("Text field", "One line of text. The caller owns the InputState (value, selection, undo); the field draws the frame, icons, focus and invalid state. .filled() trades the outline for a soft fill until focus (the browser's address bar).", "ui::TextField", cx))
        .child(section("Example", None, example, cx))
        .child(section("States", None, states, cx))
        .child(section("Sizes", Some("Fields line up with buttons and selects of the same size."), sizes, cx))
        .child(section("Usage", None, code("let query = cx.new(|cx| InputState::new(window, cx).placeholder(\"Search notes\"));\nTextField::new(&query).leading_icon(\"search\").trailing(Kbd::new(\"⌘K\")).cleanable().with_size(Size::Sm)", cx), cx))
}

pub fn select(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let options = ["Notolibra", "Tokyo Night", "Gruvbox Dark", "Solarized Dark"];
    let live = Select::new("select-live").options(options).selected(gallery.demo.select).w(px(220.)).on_change(cx.listener(
        move |this, index: &usize, _, cx| {
            this.demo.select = Some(*index);
            this.act(options[*index], cx);
        },
    ));
    let states = specimen(cx)
        .child(row(
            "Placeholder",
            [Select::new("sel-ph").options(options).placeholder("Choose a theme").w(px(200.)).into_any_element()],
            cx,
        ))
        .child(row(
            "Hover",
            [Select::new("sel-h").options(options).selected(Some(1)).force_state(Some(Interaction::Hover)).w(px(200.)).into_any_element()],
            cx,
        ))
        .child(row(
            "Pressed",
            [Select::new("sel-p")
                .options(options)
                .selected(Some(1))
                .force_state(Some(Interaction::Pressed))
                .w(px(200.))
                .into_any_element()],
            cx,
        ))
        .child(row(
            "Focus",
            [Select::new("sel-f")
                .options(options)
                .selected(Some(1))
                .force_state(Some(Interaction::FocusVisible))
                .w(px(200.))
                .into_any_element()],
            cx,
        ))
        .child(row(
            "Invalid",
            [Select::new("sel-i").options(options).invalid(true).placeholder("Choose a theme").w(px(200.)).into_any_element()],
            cx,
        ))
        .child(row(
            "Disabled",
            [Select::new("sel-d").options(options).selected(Some(2)).disabled(true).w(px(200.)).into_any_element()],
            cx,
        ));
    // The open menu, drawn in place under its trigger (the real menu).
    let open = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .w(px(200.))
        .child(Select::new("sel-open").options(options).selected(Some(1)).force_state(Some(Interaction::Hover)).w(px(200.)))
        .child(div().w(px(200.)).child(gallery.demo.select_menu.clone()));
    let states = states.child(row("Open", [open.into_any_element()], cx));
    let sizes = specimen(cx).child(div().flex().items_center().gap(px(10.)).children(Size::ALL.into_iter().map(|size| {
        Select::new(SharedString::from(format!("sel-size-{}", size.name())))
            .options(["Newest", "Oldest"])
            .selected(Some(0))
            .with_size(size)
            .w(px(120.))
            .into_any_element()
    })));
    page(cx)
        .child(page_header("Select", "One choice of many, from a menu. ↑ ↓ and Enter in the menu; Escape closes it. For a few choices that need comparing, use radios.", "ui::Select", cx))
        .child(section("Example", None, specimen(cx).child(row("Theme", [probe("select-live", live).into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Sizes", None, sizes, cx))
        .child(section("Usage", None, code("Select::new(\"theme\")\n    .options(themes)\n    .selected(Some(current))\n    .placeholder(\"Choose a theme\")\n    .on_change(cx.listener(|this, index: &usize, _, cx| ..))", cx), cx))
}

pub fn field(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let d = &gallery.demo;
    let stacked = specimen(cx)
        .w_full()
        .max_w(px(520.))
        .child(Field::new("Title").required().control(TextField::new(&d.filled)))
        .child(Field::new("Email").help("Used only to sign your commits.").control(TextField::new(&d.email)))
        .child(Field::new("Folder").error(Some("A folder can't leave the vault.")).control(TextField::new(&d.invalid).invalid(true)))
        .child(Field::new("Theme").control(Select::new("field-theme").options(["Notolibra", "Gruvbox Dark"]).selected(Some(0)).w_full()))
        .child(
            Field::new("Vault name")
                .help("Shown in the title bar.")
                .control(TextField::new(&d.empty).force_state(Some(Interaction::FocusVisible))),
        )
        .child(Field::new("Sync folder").help("Turn on sync to choose a folder.").control(TextField::new(&d.disabled_text).disabled(true)));
    let inline = specimen(cx)
        .w_full()
        .max_w(px(520.))
        .child(
            Field::new("Automatically save edits").help("Edits save as you write.").inline().control(Switch::new("field-sw").checked(true)),
        )
        .child(separator(cx))
        .child(
            Field::new("New notes go to")
                .help("Where ⌘N creates notes.")
                .inline()
                .control(Select::new("field-loc").options(["Inbox", "Vault root"]).selected(Some(0)).with_size(Size::Sm).w(px(150.))),
        )
        .child(separator(cx))
        .child(
            Field::new("Current vault")
                .help("~/Notes")
                .inline()
                .control(Button::new("field-change").label("Change…").outline().with_size(Size::Sm)),
        );
    page(cx)
        .child(page_header("Form field", "A label, its control, and help or an error under it. Stacked in dialogs and forms; inline in settings, the control on the right.", "ui::Field", cx))
        .child(section("Stacked", None, stacked, cx))
        .child(section("Inline (settings rows)", None, inline, cx))
        .child(section("Usage", None, code("Field::new(\"Folder\")\n    .help(\"Where saved pages go.\")\n    .error(self.folder_error.clone())   // replaces the help\n    .control(TextField::new(&self.folder).invalid(self.folder_error.is_some()))", cx), cx))
}
