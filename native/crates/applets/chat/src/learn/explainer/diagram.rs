//! `pre.mermaid` on a page (docs/learn-explainer-format.md → Diagrams):
//! drawn by the `diagrams` crate (Merman), as notes' Mermaid blocks are
//! (`editor::diagram`), in the page's colours, rasterized off the UI
//! thread. Until it's ready the block holds a little space; a definition
//! that can't be drawn shows its source and why.

use std::sync::Arc;

use gpui_kit::*;
use learn::explainer::doc::Block;

use super::palette::Palette;
use super::view::Draw;
use crate::editor::diagram::{Diagram, DiagramCache, render};
use crate::learn::LearnPane;

fn hex(color: Hsla) -> String {
    let rgba = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(rgba.r), byte(rgba.g), byte(rgba.b))
}

/// The page's colours for its diagrams.
pub fn colours(pal: &Palette) -> diagrams::Palette {
    diagrams::Palette {
        dark: pal.bg.l < 0.5,
        background: hex(pal.bg),
        text: hex(pal.ink),
        fill: hex(pal.raised),
        border: hex(pal.edge),
        line: hex(pal.muted),
        accent: hex(pal.class("blue").unwrap_or(pal.ink)),
    }
}

impl LearnPane {
    /// Starts drawing the open page's diagrams not drawn in these colours yet.
    pub fn ensure_explainer_diagrams(&self, cx: &mut Context<Self>) {
        let Some(state) = self.explainer.as_ref() else { return };
        let Some(loaded) = state.loaded.as_ref() else { return };
        let palette = colours(&Palette::of(ui::colors(cx)));
        let mut sources = Vec::new();
        loaded.doc.visit(&mut |b| {
            if let Block::Diagram { source, .. } = b {
                sources.push(source.clone());
            }
        });
        for source in sources {
            let key = DiagramCache::key(&source, &palette);
            if state.diagrams.borrow().get(key).is_some() || !state.diagrams.borrow_mut().start(key) {
                continue;
            }
            let (palette, svg, path) = (palette.clone(), cx.svg_renderer(), state.path.clone());
            let task = cx.background_executor().spawn(async move { render(&source, &palette, &svg) });
            cx.spawn(async move |this, cx| {
                let drawn = task.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(state) = this.explainer.as_ref().filter(|e| e.path == path) {
                        state.diagrams.borrow_mut().finish(key, drawn);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}

impl Draw<'_> {
    /// A diagram across at most `avail`, never scaled up.
    pub fn diagram(&self, source: &str, avail: f32) -> AnyElement {
        let key = DiagramCache::key(source, &colours(&self.pal));
        let drawn: Option<Arc<Diagram>> = self.page.diagrams.borrow().get(key);
        match drawn.as_deref() {
            Some(Diagram::Image { image, natural }) => {
                let width = natural.0.min(avail);
                let height = natural.1 * width / natural.0;
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(img(ImageSource::Render(image.clone())).w(px(width)).h(px(height)))
                    .into_any_element()
            }
            Some(Diagram::Failed(message)) => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_size(self.sz(13.)).text_color(self.pal.class("red").unwrap_or(self.pal.ink)).child(message.clone()))
                .child(
                    div()
                        .font_family(self.mono.clone())
                        .text_size(self.sz(13.))
                        .text_color(self.pal.muted)
                        .whitespace_normal()
                        .child(source.to_owned()),
                )
                .into_any_element(),
            None => div().w_full().h(px(48.)).into_any_element(),
        }
    }
}
