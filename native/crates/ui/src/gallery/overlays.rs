//! Overlays: dialogs and menus.

use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::*;


use super::story::{code, page, page_header, probe, row, section, specimen};
use super::{Gallery, readout};
use crate::components::*;
use crate::tokens::Size;

pub fn dialog(gallery: &mut Gallery, _: &mut Window, cx: &mut Context<Gallery>) -> Div {
    let preview = Dialog::new("dialog-preview")
        .inline()
        .title("Delete “Weekly review”?")
        .description("The note moves to the Trash. Links to it stay, shown as unresolved.")
        .action(Button::new("dp-cancel").label("Cancel").outline())
        .action(Button::new("dp-delete").label("Delete").danger());
    let form = Dialog::new("dialog-form")
        .inline()
        .title("Rename")
        .width(px(400.))
        .child(Field::new("Name").control(TextField::new(&gallery.demo.filled)))
        .action(Button::new("df-cancel").label("Cancel").ghost())
        .action(Button::new("df-save").label("Rename").primary());
    let open = gallery.demo.dialog_open;
    let modal = Dialog::new("dialog-live")
        .open(open)
        .title("Discard unsaved changes?")
        .description("Your edits to this property since you opened it will be lost.")
        .action(Button::new("dl-keep").label("Keep editing").outline().on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.demo.dialog_open = false;
            this.act("Keep editing", cx);
        })))
        .action(Button::new("dl-discard").label("Discard").danger().on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.demo.dialog_open = false;
            this.act("Discard", cx);
        })))
        .on_close(cx.listener(|this, _: &DismissEvent, _, cx| {
            this.demo.dialog_open = false;
            this.act("Dismissed", cx);
        }))
        .on_confirm(cx.listener(|this, _: &dialog::Confirmed, _, cx| {
            this.demo.dialog_open = false;
            this.act("Confirmed", cx);
        }));
    let trigger = Button::new("dialog-open").label("Open dialog").outline().icon("app-window").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
        this.demo.dialog_open = true;
        cx.notify();
    }));
    page(cx)
        .child(page_header("Dialog", "A decision or a short task that needs the whole window: focus moves in and stays, Escape or a press outside cancels, Enter confirms. Title the question; name the buttons by what they do.", "ui::Dialog", cx))
        .child(section("Live", Some("Opens over the window. Try Tab, Escape, Enter and a click on the backdrop."), specimen(cx).child(row("Modal", [probe("dialog-open", trigger).into_any_element()], cx)).child(readout(gallery, cx)).child(modal), cx))
        .child(section("Confirmation", None, specimen(cx).child(preview), cx))
        .child(section("Form", None, specimen(cx).child(form), cx))
        .child(section("Usage", None, code("Dialog::new(\"delete\")\n    .open(self.confirming)\n    .title(\"Delete note?\")\n    .description(\"It moves to the Trash.\")\n    .action(Button::new(\"cancel\").label(\"Cancel\").outline().on_click(..))\n    .action(Button::new(\"delete\").label(\"Delete\").danger().on_click(..))\n    .on_close(cx.listener(|this, _: &DismissEvent, _, cx| this.confirming = false))", cx), cx))
}

pub fn menu(gallery: &mut Gallery, cx: &mut Context<Gallery>) -> Div {
    let entity = cx.entity().downgrade();
    let act = move |what: &'static str| {
        let entity = entity.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.act(what, cx)).ok();
        }
    };
    let (a, b, c2, d, e) = (act("New note"), act("New folder"), act("Rename"), act("Copy link"), act("Delete"));
    let actions = Button::new("menu-actions").label("Actions").outline().trailing_icon("chevron-down").dropdown_menu(move |menu, _, _| {
        menu.item(PopupMenuItem::new("New note").on_click(a.clone()))
            .item(PopupMenuItem::new("New folder").on_click(b.clone()))
            .separator()
            .item(PopupMenuItem::new("Rename").on_click(c2.clone()))
            .item(PopupMenuItem::new("Copy link").on_click(d.clone()))
            .separator()
            .item(PopupMenuItem::new("Delete").on_click(e.clone()))
    });
    let more = Button::new("menu-more").icon("ellipsis").quiet().tooltip("More").dropdown_menu(|menu, _, _| menu.item(PopupMenuItem::new("Pin tab")).item(PopupMenuItem::new("Duplicate")).separator().item(PopupMenuItem::new("Close others")).item(PopupMenuItem::new("Close tab").disabled(true)));
    let sort = Button::new("menu-sort").label("Sort").icon("arrow-up-down").ghost().with_size(Size::Sm).dropdown_menu(|menu, _, _| menu.label("Sort by").item(PopupMenuItem::new("Name").checked(true)).item(PopupMenuItem::new("Modified")).item(PopupMenuItem::new("Created")));
    page(cx)
        .child(page_header("Menu", "Commands for a thing, from a button or a right-click. ↑ ↓ and Enter; Escape closes. Group with separators; check marks show the current choice.", "gpui_kit::component::menu (wrapped next)", cx))
        .child(section("Dropdown menus", None, specimen(cx).child(row("Triggers", [probe("menu-actions", actions).into_any_element(), more.into_any_element(), sort.into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("Usage", Some("Menus are still gpui-component's PopupMenu (with our metrics patch). The next step wraps them as ui::Menu with icons, shortcuts and submenus from tokens."), code("Button::new(\"more\").icon(\"ellipsis\").quiet()\n    .dropdown_menu(|menu, _, _| menu.item(PopupMenuItem::new(\"Rename\").on_click(..)).separator())", cx), cx))
}
