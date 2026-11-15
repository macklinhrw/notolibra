//! The Minimized tabs button's panel (it was a menu until November 1,
//! 2026): every minimized tab or pane, oldest first, with its icon or
//! favicon, title and site. An agent's page (a chat's tab, opened out of
//! sight by `browse`) is marked with the sparkles and names its chat.
//! Clicking a row restores it; its × closes it where it is (unsaved edits
//! still ask). Restore all brings everything back. The list follows the
//! workspace while open, so a chat's new page appears in it.

use super::{PaneWorkspace, Ribbon};
use crate::workspace::floats::MinimizedEntry;
use gpui_kit::{prelude::FluentBuilder as _, *};
use ui::prelude::*;

pub struct MinimizedPanel {
    workspace: WeakEntity<PaneWorkspace>,
    ribbon: WeakEntity<Ribbon>,
    focus: FocusHandle,
    _observe: Option<Subscription>,
}

impl MinimizedPanel {
    pub fn new(workspace: WeakEntity<PaneWorkspace>, ribbon: WeakEntity<Ribbon>, cx: &mut Context<Self>) -> Self {
        let observe = workspace.upgrade().map(|ws| cx.observe(&ws, |_, _, cx| cx.notify()));
        MinimizedPanel { workspace, ribbon, focus: cx.focus_handle(), _observe: observe }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let _ = self.ribbon.update(cx, |ribbon, cx| ribbon.minimized_closed(cx));
    }

    fn restore(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        let _ = self.workspace.update(cx, |ws, cx| ws.restore_minimized(id, window, cx));
    }

    fn restore_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        let _ = self.workspace.update(cx, |ws, cx| ws.restore_all_minimized(window, cx));
    }

    fn close_entry(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.workspace.update(cx, |ws, cx| ws.close_minimized(id, window, cx));
        cx.notify();
    }

    fn row(&self, entry: MinimizedEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let id = entry.id.clone();
        let leading = match &entry.favicon {
            Some(icon) => div()
                .flex_none()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .child(img(icon.clone()).size(px(16.)))
                .into_any_element(),
            None => IconTile::new(crate::workspace::render::icon_name(&entry.kind))
                .tone(Tone::Accent)
                .round()
                .box_size(px(24.))
                .icon_size(IconSize::Sm)
                .into_any_element(),
        };
        let more = (entry.tabs > 1).then(|| format!("{} tabs", entry.tabs));
        let description = match (&entry.agent, &entry.site) {
            (Some(chat), Some(site)) => format!("{chat}'s page · {site}"),
            (Some(chat), None) => format!("{chat}'s tab"),
            (None, Some(site)) => site.clone(),
            (None, None) => more.clone().unwrap_or_else(|| "Minimized".into()),
        };
        let agent = entry.agent.is_some().then(|| {
            div()
                .id(SharedString::from(format!("minimized-agent-{id}")))
                .flex_none()
                .child(Icon::new("sparkles").size(IconSize::Sm).color(c.accent))
                .tooltip(|window, cx| ::ui::Tip::new("Opened by an agent").build(window, cx))
        });
        let close = {
            let id = id.clone();
            Button::new(SharedString::from(format!("minimized-close-{id}")))
                .icon("x")
                .quiet()
                .small()
                .tooltip(if entry.tabs > 1 { "Close its tabs" } else { "Close" })
                .on_click(cx.listener(move |this, _, window, cx| this.close_entry(&id, window, cx)))
        };
        ListItem::new(SharedString::from(format!("minimized-{id}")), entry.title.clone())
            .prefix(leading)
            .description(description)
            .when(entry.agent.is_some(), |row| row.when_some(more, |row, more| row.detail(more)))
            .children_trailing(agent)
            .trailing(close)
            .on_click(cx.listener(move |this, _, window, cx| this.restore(&id, window, cx)))
    }
}

/// `trailing` for an optional element.
trait TrailingExt {
    fn children_trailing(self, element: Option<impl IntoElement>) -> Self;
}

impl TrailingExt for ListItem {
    fn children_trailing(self, element: Option<impl IntoElement>) -> Self {
        match element {
            Some(element) => self.trailing(element),
            None => self,
        }
    }
}

impl Focusable for MinimizedPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MinimizedPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let entries = self.workspace.upgrade().map(|ws| ws.read(cx).minimized_entries(cx)).unwrap_or_default();
        let height = (window.viewport_size().height - px(24.)).min(px(520.));
        let header = div()
            .flex()
            .items_center()
            .h(px(48.))
            .pl(px(16.))
            .pr(px(10.))
            .border_b_1()
            .border_color(c.border)
            .gap(px(4.))
            .child(div().flex_1().text_style(Type::Title).child("Minimized tabs"))
            .when(entries.len() > 1, |h| {
                h.child(
                    Button::new("minimized-restore-all")
                        .label("Restore all")
                        .icon("eye")
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.restore_all(window, cx))),
                )
            });
        let mut list = div().id("minimized-scroll").flex().flex_col().gap(px(2.)).p(px(6.)).min_h_0().overflow_y_scroll();
        if entries.is_empty() {
            list = list.child(
                EmptyState::new("Nothing is minimized")
                    .icon("eye")
                    .description("Minimized tabs and panes, and pages agents open as they browse, show here.")
                    .py(px(28.)),
            );
        }
        for entry in entries {
            list = list.child(self.row(entry, cx));
        }
        div()
            .id("minimized-panel")
            .relative()
            .track_focus(&self.focus)
            // press-outside: the ribbon button is excluded by its bounds and toggles it itself (`activate`).
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                let on_button = this
                    .ribbon
                    .upgrade()
                    .is_some_and(|r| r.read(cx).button_bounds("minimized", cx).is_some_and(|b| b.contains(&event.position)));
                if !on_button {
                    this.close(cx);
                }
            }))
            .child(Panel::popover().p_0().w(px(340.)).max_h(height).overflow_hidden().child(header).child(list))
    }
}
