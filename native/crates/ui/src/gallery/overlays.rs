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
        .width(px(480.))
        .description("The note moves to the Trash. Links to it stay, shown as unresolved.")
        // A destructive dialog opens with Cancel focused.
        .action(Button::new("dp-cancel").label("Cancel").outline().force_state(Some(crate::Interaction::FocusVisible)))
        .action(Button::new("dp-delete").label("Delete").danger());
    let form = Dialog::new("dialog-form")
        .inline()
        .title("Rename")
        .width(px(400.))
        // Opens with the name selected for typing; Rename waits for a change.
        .child(Field::new("Name").control(TextField::new(&gallery.demo.filled).force_state(Some(crate::Interaction::FocusVisible))))
        .action(Button::new("df-cancel").label("Cancel").outline())
        .action(Button::new("df-save").label("Rename").primary().disabled(true));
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
    let trigger = Button::new("dialog-open").label("Open dialog").outline().icon("app-window").on_click(cx.listener(
        |this, _: &ClickEvent, _, cx| {
            this.demo.dialog_open = true;
            cx.notify();
        },
    ));
    page(cx)
        .child(page_header("Dialog", "A decision or a short task that needs the whole window: focus moves in and stays, Escape or a press outside cancels, Enter confirms. Title the question; name the buttons by what they do.", "ui::Dialog", cx))
        .child(section("Live", Some("Opens over the window. Try Tab, Escape, Enter and a click on the backdrop."), specimen(cx).child(row("Modal", [probe("dialog-open", trigger).into_any_element()], cx)).child(readout(gallery, cx)).child(modal), cx))
        .child(section("Confirmation", Some("Opens with Cancel focused, so Enter can't destroy by accident."), specimen(cx).p(px(32.)).pb(px(48.)).bg(crate::colors(cx).background).child(preview), cx))
        .child(section("Form", Some("Opens with focus in the field; the confirming button stays disabled until there is a change to confirm."), specimen(cx).p(px(32.)).pb(px(48.)).bg(crate::colors(cx).background).child(form), cx))
        .child(section("Usage", None, code("Dialog::new(\"delete\")\n    .open(self.confirming)\n    .title(\"Delete note?\")\n    .description(\"It moves to the Trash.\")\n    .action(Button::new(\"cancel\").label(\"Cancel\").outline().on_click(..))\n    .action(Button::new(\"delete\").label(\"Delete\").danger().on_click(..))\n    .on_close(cx.listener(|this, _: &DismissEvent, _, cx| this.confirming = false))", cx), cx))
}

actions!(ui_gallery_menu, [SpecimenNewNote, SpecimenCopyLink, SpecimenRename, SpecimenFind]);

/// The key context the open-menu specimens draw in, so their shortcuts
/// resolve without binding anything in the rest of the app.
const SPECIMEN_CONTEXT: &str = "UiGalleryMenuSpecimen";

/// gpui-component's icon from a Lucide name, as the app's menus pass it.
fn menu_icon(name: &str) -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::empty().path(SharedString::from(format!("icons/{name}.svg")))
}

pub fn menu(gallery: &mut Gallery, window: &mut Window, cx: &mut Context<Gallery>) -> Div {
    static BOUND: std::sync::Once = std::sync::Once::new();
    BOUND.call_once(|| {
        cx.bind_keys([
            KeyBinding::new("cmd-n", SpecimenNewNote, Some(SPECIMEN_CONTEXT)),
            KeyBinding::new("cmd-shift-c", SpecimenCopyLink, Some(SPECIMEN_CONTEXT)),
            KeyBinding::new("f2", SpecimenRename, Some(SPECIMEN_CONTEXT)),
            KeyBinding::new("cmd-f", SpecimenFind, Some(SPECIMEN_CONTEXT)),
        ])
    });
    let entity = cx.entity().downgrade();
    let act = move |what: &'static str| {
        let entity = entity.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.act(what, cx)).ok();
        }
    };
    let (a, b, c2, d, e) = (act("New note"), act("New folder"), act("Rename"), act("Copy link"), act("Delete"));
    let actions = Button::new("menu-actions").label("Actions").outline().trailing_icon("chevron-down").dropdown_menu(move |menu, _, _| {
        menu.item(PopupMenuItem::new("New note").icon(menu_icon("file-plus")).on_click(a.clone()))
            .item(PopupMenuItem::new("New folder").icon(menu_icon("folder-plus")).on_click(b.clone()))
            .separator()
            .item(PopupMenuItem::new("Rename").icon(menu_icon("pencil")).on_click(c2.clone()))
            .item(PopupMenuItem::new("Copy link").icon(menu_icon("link")).on_click(d.clone()))
            .separator()
            .item(PopupMenuItem::new("Delete").icon(menu_icon("trash")).on_click(e.clone()))
    });
    let more = Button::new("menu-more").icon("ellipsis").quiet().tooltip("More").dropdown_menu(|menu, _, _| {
        menu.item(PopupMenuItem::new("Pin tab"))
            .item(PopupMenuItem::new("Duplicate"))
            .separator()
            .item(PopupMenuItem::new("Close others"))
            .item(PopupMenuItem::new("Close tab").disabled(true))
    });
    let sort = Button::new("menu-sort").label("Sort").icon("arrow-up-down").ghost().with_size(Size::Sm).dropdown_menu(|menu, _, _| {
        menu.label("Sort by")
            .item(PopupMenuItem::new("Name").checked(true))
            .item(PopupMenuItem::new("Modified"))
            .item(PopupMenuItem::new("Created"))
    });

    // Open menus, drawn in place: the same PopupMenu the triggers open,
    // with a highlighted row, shortcuts, a check, a disabled row and an
    // open submenu.
    let dropdown = window
        .use_keyed_state("gallery-menu-specimen", cx, |window, cx| {
            gpui_kit::component::menu::PopupMenu::build(window, cx, |menu, _, _| {
                menu.label("Note")
                    .item(PopupMenuItem::new("New note").icon(menu_icon("file-plus")).action(Box::new(SpecimenNewNote)))
                    .item(PopupMenuItem::new("Rename").icon(menu_icon("pencil")).action(Box::new(SpecimenRename)))
                    .item(PopupMenuItem::new("Copy link").icon(menu_icon("link")).action(Box::new(SpecimenCopyLink)))
                    .item(PopupMenuItem::new("Find in note").icon(menu_icon("search")).action(Box::new(SpecimenFind)))
                    .separator()
                    .item(PopupMenuItem::new("Pinned").checked(true))
                    .item(PopupMenuItem::new("Move to Archive").icon(menu_icon("archive")).disabled(true))
                    .highlighted(2)
                    .min_w(px(220.))
            })
        })
        .read(cx)
        .clone();
    let submenu = window
        .use_keyed_state("gallery-submenu-specimen", cx, |window, cx| {
            gpui_kit::component::menu::PopupMenu::build(window, cx, |menu, window, cx| {
                menu.label("Sort by")
                    .item(PopupMenuItem::new("Name").checked(true))
                    .item(PopupMenuItem::new("Modified"))
                    .item(PopupMenuItem::new("Created"))
                    .separator()
                    .submenu("Group by", window, cx, |menu, _, _| {
                        menu.item(PopupMenuItem::new("None"))
                            .item(PopupMenuItem::new("Folder").checked(true))
                            .item(PopupMenuItem::new("Tag"))
                            .min_w(px(160.))
                    })
                    .highlighted(5)
                    .min_w(px(200.))
            })
        })
        .read(cx)
        .clone();
    let c = *crate::colors(cx);
    let context = Panel::popover()
        .w(px(230.))
        .child(menu_label("Block", cx).pl(MENU_LABEL_INSET))
        .child(MenuRow::new("ctx-copy", "Copy block link").icon("link").hint("⌥⌘C"))
        .child(MenuRow::new("ctx-dup", "Duplicate").icon("copy").hint("⌘D").active(true))
        .child(MenuRow::new("ctx-turn", "Turn into task").icon("square-check"))
        .child(menu_separator(cx))
        .child(MenuRow::new("ctx-delete", "Delete block").icon("trash").danger());
    let labelled =
        |what: &'static str, el: AnyElement| div().flex().flex_col().gap(px(10.)).child(super::story::caption(what, cx)).child(el);
    let open = div()
        .key_context(SPECIMEN_CONTEXT)
        .flex()
        .items_start()
        .gap(px(24.))
        .p(px(24.))
        .pb(px(16.))
        .rounded(crate::tokens::radius::LG)
        .bg(c.background)
        .child(labelled(
            "Dropdown: highlighted row, shortcuts, a check, a disabled row",
            div().flex_none().w(px(240.)).child(dropdown).into_any_element(),
        ))
        .child(labelled("Context menu (Panel + MenuRow): hints, danger", context.into_any_element()))
        .child(labelled(
            "Submenu open beside its row",
            div().flex_none().w(px(370.)).h(px(220.)).child(div().w(px(200.)).child(submenu)).into_any_element(),
        ));
    page(cx)
        .child(page_header("Menu", "Commands for a thing, from a button or a right-click. ↑ ↓ and Enter; Escape closes. Group with separators; check marks show the current choice.", "gpui_kit::component::menu · ui::Panel + ui::MenuRow", cx))
        .child(section("Open", Some("Menus as they open, over the window's colour: rows 28 px, a 16 px icon column, shortcuts at the right, separators inset to the labels."), open, cx))
        .child(section("Triggers", None, specimen(cx).child(row("Triggers", [probe("menu-actions", actions).into_any_element(), more.into_any_element(), sort.into_any_element()], cx)).child(readout(gallery, cx)), cx))
        .child(section("Usage", Some("Dropdowns are gpui-component's PopupMenu with our patch (row metrics, depth, separators); context menus and pickers drawn by the app are a Panel of MenuRows."), code("Button::new(\"more\").icon(\"ellipsis\").quiet()\n    .dropdown_menu(|menu, _, _| menu.item(PopupMenuItem::new(\"Rename\").on_click(..)).separator())\nPanel::popover().child(MenuRow::new(\"copy\", \"Copy link\").icon(\"link\").hint(Kbd::new(\"⇧⌘C\")))", cx), cx))
}
