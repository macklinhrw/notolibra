//! Library items dragged out of the Library applet's grid, which notes and
//! artboards take as embeds (`![[path]]`).

use gpui_kit::*;
use note_model::palette::Var;

/// Cards dragged out of the grid (`dragStart` in `LibraryView.tsx`): the
/// card's selection, or the card alone, as vault paths. An in-app drag only
/// (gpui's; never an OS drag session): an artboard links the images where
/// they are, and a note inserts one `![[path]]` per line where it lands
/// (the `text/plain` Electron sets), selected. Folders in the sidebar take
/// the grid's own drag (`LibraryGrid`); Files, drawings and the tab strips
/// ignore it, as in Electron.
#[derive(Clone, Default)]
pub struct LibraryDrag {
    /// Vault paths, in selection order; filled in when the drag starts.
    paths: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl LibraryDrag {
    /// Fills the drag in when it starts (the grid's selection).
    pub fn set_paths(&self, paths: Vec<String>) {
        *self.paths.borrow_mut() = paths;
    }

    pub fn paths(&self) -> Vec<String> {
        self.paths.borrow().clone()
    }

    /// `paths.map(path => `![[${path}]]`).join('\n')`.
    pub fn embeds(&self) -> String {
        self.paths.borrow().iter().map(|path| format!("![[{path}]]")).collect::<Vec<_>>().join("\n")
    }
}

impl Render for LibraryDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = crate::appearance::colors(cx);
        let paths = self.paths();
        let label = match paths.as_slice() {
            [one] => one.rsplit('/').next().unwrap_or(one).to_owned(),
            many => format!("{} items", many.len()),
        };
        div()
            .px(px(12.))
            .py(px(8.))
            .text_size(px(12.))
            .text_color(c[Var::Text])
            .bg(c[Var::Sidebar])
            .border_1()
            .border_color(c[Var::Border])
            .rounded(px(6.))
            .child(label)
    }
}

