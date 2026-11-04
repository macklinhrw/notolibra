//! Inputs: checkboxes, switches, radios, text fields, selects, form fields.

use gpui_kit::*;


use super::story::{code, page, page_header, probe, row, section, specimen};
use super::{Gallery, readout};
use crate::components::*;
use crate::state::Interaction;
use crate::tokens::Size;

pub fn checkbox(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let labels = ["Wrap long lines", "Show line numbers", "Spell check"];
    let all = gallery.demo.checks.iter().all(|c| *c);
    let some = gallery.demo.checks.iter().any(|c| *c);
    let parent = Checkbox::new("check-all").label("Editor options").checked(all).indeterminate(some && !all).on_change(cx.listener(|this, checked: &bool, _, cx| {
        this.demo.checks = [*checked; 3];
        this.act(if *checked { "Checked all" } else { "Cleared all" }, cx);
    }));
    let children = labels.iter().enumerate().map(|(index, label)| {
        let label = *label;
        let probe_name = ["check-0", "check-1", "check-2"][index];
        probe(probe_name, Checkbox::new(SharedString::from(format!("check-{index}")))
            .label(label)
            .checked(gallery.demo.checks[index])
            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                this.demo.checks[index] = *checked;
                this.act(&format!("{label}: {}", if *checked { "on" } else { "off" }), cx);
            })))
            .into_any_element()
    });
    let example = specimen(cx).child(probe("check-all", parent)).child(div().pl(px(24.)).flex().flex_col().gap(px(8.)).children(children)).child(readout(gallery, cx));
    let states = specimen(cx)
        .child(row("Unchecked", [Checkbox::new("cb-off").label("Rest").into_any_element(), Checkbox::new("cb-off-h").label("Hover").force_state(Some(Interaction::Hover)).into_any_element(), Checkbox::new("cb-off-f").label("Focus").force_state(Some(Interaction::FocusVisible)).into_any_element(), Checkbox::new("cb-off-d").label("Disabled").disabled(true).into_any_element()], cx))
        .child(row("Checked", [Checkbox::new("cb-on").label("Rest").checked(true).into_any_element(), Checkbox::new("cb-on-f").label("Focus").checked(true).force_state(Some(Interaction::FocusVisible)).into_any_element(), Checkbox::new("cb-on-d").label("Disabled").checked(true).disabled(true).into_any_element()], cx))
        .child(row("Mixed", [Checkbox::new("cb-mixed").label("Some selected").indeterminate(true).into_any_element()], cx))
        .child(row("Description", [Checkbox::new("cb-desc").label("Sync attachments").description("Images and PDFs larger than 25 MB stay on this Mac.").checked(true).w(px(360.)).into_any_element()], cx));
    page(cx)
        .child(page_header("Checkbox", "An option that's on or off, saved with the rest of a form, or one of many selected in a list. Space toggles; a mixed parent checks all.", "ui::Checkbox", cx))
        .child(section("Example", None, example, cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("Checkbox::new(\"wrap\")\n    .label(\"Wrap long lines\")\n    .description(\"…\")\n    .checked(self.wrap)            // .indeterminate(true) for a mixed parent\n    .on_change(cx.listener(|this, checked: &bool, _, cx| this.set_wrap(*checked, cx)))", cx), cx))
}

pub fn switch(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let rows = [("Automatic snippet expansion", "Expand shortcuts as you type."), ("Pair math delimiters", "Close dollar signs and brackets."), ("Show the ribbon", "Icons for applets at the window's left edge.")];
    let live = rows.iter().enumerate().map(|(index, (title, description))| {
        let title = *title;
        Field::new(title)
            .help(*description)
            .inline()
            .control(probe(["switch-0", "switch-1", "switch-2"][index], Switch::new(SharedString::from(format!("switch-{index}"))).checked(gallery.demo.switches[index]).accessibility_label(title).on_change(cx.listener(move |this, on: &bool, _, cx| {
                this.demo.switches[index] = *on;
                this.act(&format!("{title}: {}", if *on { "on" } else { "off" }), cx);
            }))))
            .w_full().max_w(px(520.))
            .into_any_element()
    });
    let states = specimen(cx)
        .child(row("Off", [Switch::new("sw-off").into_any_element(), Switch::new("sw-off-h").force_state(Some(Interaction::Hover)).into_any_element(), Switch::new("sw-off-f").force_state(Some(Interaction::FocusVisible)).into_any_element(), Switch::new("sw-off-d").disabled(true).into_any_element()], cx))
        .child(row("On", [Switch::new("sw-on").checked(true).into_any_element(), Switch::new("sw-on-f").checked(true).force_state(Some(Interaction::FocusVisible)).into_any_element(), Switch::new("sw-on-d").checked(true).disabled(true).into_any_element()], cx))
        .child(row("Compact", [Switch::new("sw-sm").with_size(Size::Sm).into_any_element(), Switch::new("sw-sm-on").with_size(Size::Sm).checked(true).into_any_element()], cx))
        .child(row("With label", [Switch::new("sw-label").label("Dark mode for pages").checked(true).into_any_element()], cx));
    page(cx)
        .child(page_header("Switch", "A setting that applies the moment it changes. In settings rows, the label and help go on the left, the switch on the right.", "ui::Switch", cx))
        .child(section("Example", None, specimen(cx).gap(px(14.)).children(live).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("Field::new(\"Pair math delimiters\")\n    .help(\"Close dollar signs and brackets.\")\n    .inline()\n    .control(Switch::new(\"pairs\").checked(on).on_change(cx.listener(|this, on: &bool, _, cx| ..)))", cx), cx))
}

pub fn radio(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let choices = [Choice::new("Inbox").description("New notes go to the inbox folder."), Choice::new("Beside the current note").description("New notes go into the open note's folder."), Choice::new("Vault root").description("New notes go to the top of the vault.")];
    let live = RadioGroup::new("radio-live").options(choices).selected(gallery.demo.radio).on_change(cx.listener(|this, index: &usize, _, cx| {
        this.demo.radio = Some(*index);
        this.act(["Inbox", "Beside the current note", "Vault root"][*index], cx);
    }));
    let states = specimen(cx)
        .child(row("Horizontal", [RadioGroup::new("radio-h").options(["Small", "Medium", "Large"]).selected(Some(1)).horizontal().into_any_element()], cx))
        .child(row("Hover", [RadioGroup::new("radio-hover").options(["One", "Two"]).selected(Some(0)).horizontal().force_state(Some((1, Interaction::Hover))).into_any_element()], cx))
        .child(row("Focus", [RadioGroup::new("radio-focus").options(["One", "Two"]).selected(Some(0)).horizontal().force_state(Some((0, Interaction::FocusVisible))).into_any_element()], cx))
        .child(row("Disabled", [RadioGroup::new("radio-dis").options([Choice::new("Offered"), Choice::new("Not offered").disabled(true)]).selected(Some(0)).horizontal().into_any_element()], cx));
    page(cx)
        .child(page_header("Radio group", "One of a few choices that need explaining, all visible. Tab enters at the chosen radio; ↑ and ↓ move and choose. For two or three short modes, use a segmented control.", "ui::RadioGroup", cx))
        .child(section("Example", None, specimen(cx).child(probe("radio-live", live)).child(readout(gallery, cx)), cx))
        .child(section("States", None, states, cx))
        .child(section("Usage", None, code("RadioGroup::new(\"location\")\n    .options([Choice::new(\"Inbox\").description(\"…\"), Choice::new(\"Vault root\")])\n    .selected(Some(self.location))\n    .on_change(cx.listener(|this, index: &usize, _, cx| ..))", cx), cx))
}

pub fn text_field(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let d = &gallery.demo;
    let example = specimen(cx)
        .child(row("Search", [probe("query", TextField::new(&d.query).leading_icon("search").trailing(Kbd::new("⌘K")).cleanable().w(px(320.))).into_any_element()], cx))
        .child(row("Plain", [TextField::new(&d.filled).w(px(320.)).into_any_element()], cx))
        .child(row("Placeholder", [TextField::new(&d.empty).w(px(320.)).into_any_element()], cx))
        .child(row("Filled", [TextField::new(&d.filled).filled().leading_icon("globe").w(px(320.)).into_any_element()], cx));
    let states = specimen(cx)
        .child(row("Hover", [TextField::new(&d.filled).force_state(Some(Interaction::Hover)).w(px(240.)).into_any_element()], cx))
        .child(row("Focus", [TextField::new(&d.email).force_state(Some(Interaction::FocusVisible)).w(px(240.)).into_any_element()], cx))
        .child(row("Invalid", [TextField::new(&d.invalid).invalid(true).w(px(240.)).into_any_element()], cx))
        .child(row("Disabled", [TextField::new(&d.filled).disabled(true).w(px(240.)).into_any_element()], cx))
        .child(row("Filled, hover", [TextField::new(&d.filled).filled().force_state(Some(Interaction::Hover)).w(px(240.)).into_any_element()], cx))
        .child(row("Filled, focus", [TextField::new(&d.email).filled().force_state(Some(Interaction::FocusVisible)).w(px(240.)).into_any_element()], cx));
    let sizes = specimen(cx).children(Size::ALL.into_iter().map(|size| row(size.name(), [TextField::new(&d.filled).with_size(size).leading_icon("file-text").w(px(280.)).into_any_element()], cx)));
    page(cx)
        .child(page_header("Text field", "One line of text. The caller owns the InputState (value, selection, undo); the field draws the frame, icons, focus and invalid state. .filled() trades the outline for a soft fill until focus (the browser's address bar).", "ui::TextField", cx))
        .child(section("Example", None, example, cx))
        .child(section("States", None, states, cx))
        .child(section("Sizes", Some("Fields line up with buttons and selects of the same size."), sizes, cx))
        .child(section("Usage", None, code("let query = cx.new(|cx| InputState::new(window, cx).placeholder(\"Search notes\"));\nTextField::new(&query).leading_icon(\"search\").trailing(Kbd::new(\"⌘K\")).cleanable().with_size(Size::Sm)", cx), cx))
}

pub fn select(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let options = ["Second Brain", "Tokyo Night", "Gruvbox Dark", "Solarized Dark"];
    let live = Select::new("select-live").options(options).selected(gallery.demo.select).w(px(220.)).on_change(cx.listener(move |this, index: &usize, _, cx| {
        this.demo.select = Some(*index);
        this.act(options[*index], cx);
    }));
    let states = specimen(cx)
        .child(row("Placeholder", [Select::new("sel-ph").options(options).placeholder("Choose a theme").w(px(200.)).into_any_element()], cx))
        .child(row("Hover", [Select::new("sel-h").options(options).selected(Some(1)).force_state(Some(Interaction::Hover)).w(px(200.)).into_any_element()], cx))
        .child(row("Focus", [Select::new("sel-f").options(options).selected(Some(1)).force_state(Some(Interaction::FocusVisible)).w(px(200.)).into_any_element()], cx))
        .child(row("Invalid", [Select::new("sel-i").options(options).invalid(true).placeholder("Required").w(px(200.)).into_any_element()], cx))
        .child(row("Disabled", [Select::new("sel-d").options(options).selected(Some(2)).disabled(true).w(px(200.)).into_any_element()], cx));
    let sizes = specimen(cx).child(div().flex().items_center().gap(px(10.)).children(Size::ALL.into_iter().map(|size| Select::new(SharedString::from(format!("sel-size-{}", size.name()))).options(["Newest", "Oldest"]).selected(Some(0)).with_size(size).w(px(120.)).into_any_element())));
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
        .w_full().max_w(px(440.))
        .child(Field::new("Title").required().control(TextField::new(&d.filled)))
        .child(Field::new("Email").help("Used only to sign your commits.").control(TextField::new(&d.email)))
        .child(Field::new("Folder").error(Some("A folder can't leave the vault.")).control(TextField::new(&d.invalid).invalid(true)))
        .child(Field::new("Theme").control(Select::new("field-theme").options(["Second Brain", "Gruvbox Dark"]).selected(Some(0)).w_full()));
    let inline = specimen(cx)
        .w_full().max_w(px(560.))
        .child(Field::new("Automatically save edits").help("Edits save as you write.").inline().control(Switch::new("field-sw").checked(true)))
        .child(separator(cx))
        .child(Field::new("New notes go to").help("Where ⌘N creates notes.").inline().control(Select::new("field-loc").options(["Inbox", "Vault root"]).selected(Some(0)).with_size(Size::Sm).w(px(150.))))
        .child(separator(cx))
        .child(Field::new("Current vault").help("~/Notes").inline().control(Button::new("field-change").label("Change…").outline().with_size(Size::Sm)));
    page(cx)
        .child(page_header("Form field", "A label, its control, and help or an error under it. Stacked in dialogs and forms; inline in settings, the control on the right.", "ui::Field", cx))
        .child(section("Stacked", None, stacked, cx))
        .child(section("Inline (settings rows)", None, inline, cx))
        .child(section("Usage", None, code("Field::new(\"Folder\")\n    .help(\"Where saved pages go.\")\n    .error(self.folder_error.clone())   // replaces the help\n    .control(TextField::new(&self.folder).invalid(self.folder_error.is_some()))", cx), cx))
}
