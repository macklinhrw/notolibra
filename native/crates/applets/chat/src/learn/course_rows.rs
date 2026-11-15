//! The course page's long lists (a unit's skills, memories, cards and
//! assignments; the Skills tab's rows) as views of [`CHUNK`] rows each, so
//! a hover or a wheel turn that changes which row is under the pointer
//! builds those rows again, not the page (gpui builds again the view a
//! hover style is in).
//!
//! November 5, 2026: Macklin's Japanese course is one unit of 392 skills
//! until assignments close units, and Home and Units listed every row in
//! the Learn view itself: each pointer move over a row and each wheel turn
//! built about 800 rows, 8 ms in the development build, before laying them
//! out. A chunk reads the pane, so it is built again whenever the pane is
//! notified, as the rows it replaced were.

use super::pane::LearnPane;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::rc::Rc;
use ui::StyledExt as _;

/// Rows a view.
pub const CHUNK: usize = 32;

/// One row of a long list, by what it shows (`n`: its place in the list).
#[derive(Clone, Debug, PartialEq)]
pub enum CourseRow {
    /// A unit's skill (`course_page::skill_row`).
    Skill { atom: usize, n: usize },
    /// A unit's cards of one group (`LearnPane::map_card_groups`'s `group`).
    Cards { group: usize, n: usize },
    /// A unit's memory.
    Memory { atom: usize, n: usize },
    /// A unit's assignment.
    Assignment { assignment: usize, n: usize },
    /// The Skills tab's heading of a unit.
    SkillsHeading(String),
    /// The Skills tab's skill.
    SkillsRow { atom: usize, n: usize },
}

/// Which list a chunk is of: the lesson, the unit (Skills tab: none) and
/// the chunk's place.
pub type ChunkKey = (usize, Option<usize>, usize);

/// A click handler that updates the pane from any view (a chunk's rows
/// aren't drawn in the pane's own context).
#[derive(Clone)]
pub struct On(pub WeakEntity<LearnPane>);

impl On {
    pub fn click(
        &self,
        f: impl Fn(&mut LearnPane, &ClickEvent, &mut Window, &mut Context<LearnPane>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let pane = self.0.clone();
        move |event, window, cx| {
            let _ = pane.update(cx, |this, cx| f(this, event, window, cx));
        }
    }
}

/// A chunk of rows.
pub struct RowChunk {
    pane: WeakEntity<LearnPane>,
    lesson: usize,
    unit: Option<usize>,
    rows: Rc<[CourseRow]>,
}

impl Render for RowChunk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div().w_full().flex().flex_col();
        let Some(pane) = self.pane.upgrade() else { return list };
        let c = *ui::colors(cx);
        let on = On(self.pane.clone());
        let pane = pane.read(cx);
        if self.lesson >= pane.library.lessons.len() {
            return list;
        }
        for row in self.rows.iter() {
            list = list.child(pane.course_row(self.lesson, self.unit, row, &on, c));
        }
        list
    }
}

/// The course page's scrollbar, a view of its own over the page (the
/// frame `ui::scroll` describes). The scrollbar notifies the view it is
/// drawn in on every wheel turn that moves the page, and its fade after:
/// drawn in the Learn view, each turn built the whole page again, its
/// row views and what the pane keeps (`derived`) too.
pub struct PageScrollbar {
    pub handle: ScrollHandle,
}

impl Render for PageScrollbar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use ui::ScrollableElement as _;
        div().absolute().inset_0().vertical_scrollbar(&self.handle)
    }
}

/// The chunks kept across renders, by list and place.
#[derive(Default)]
pub struct Chunks(std::cell::RefCell<HashMap<ChunkKey, Entity<RowChunk>>>);

impl LearnPane {
    /// `rows` as chunk views (made once, their rows replaced when they
    /// change), in order.
    pub(super) fn row_chunks(&self, lesson: usize, unit: Option<usize>, rows: Vec<CourseRow>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pane = cx.entity().downgrade();
        let mut out = Vec::new();
        for (k, part) in rows.chunks(CHUNK).enumerate() {
            let key = (lesson, unit, k);
            let kept = self.row_views.0.borrow().get(&key).cloned();
            let entity = match kept {
                Some(entity) => {
                    // Written only when its rows change: a write builds it again.
                    if *entity.read(cx).rows != *part {
                        let part: Rc<[CourseRow]> = part.into();
                        entity.update(cx, |chunk, cx| {
                            chunk.rows = part;
                            cx.notify();
                        });
                    }
                    entity
                }
                None => {
                    let entity = cx.new(|_| RowChunk { pane: pane.clone(), lesson, unit, rows: part.into() });
                    self.row_views.0.borrow_mut().insert(key, entity.clone());
                    entity
                }
            };
            out.push(entity.into_any_element());
        }
        out
    }

    /// One row of a chunk, with the line above it after the first.
    fn course_row(&self, li: usize, unit: Option<usize>, row: &CourseRow, on: &On, c: ui::Colors) -> AnyElement {
        let u = unit.unwrap_or(0);
        let (n, element) = match row {
            CourseRow::Skill { atom, n } => (*n, self.skill_row(li, *atom, u, *n, self.current_skill_of(li), c, on)),
            CourseRow::Cards { group, n } => {
                let groups = self.map_card_groups(&[li], chrono::Utc::now());
                let Some(group) = groups.iter().find(|(l, _, _)| *l == li).and_then(|(_, g, _)| g.get(*group)) else {
                    return div().into_any_element();
                };
                (*n, self.cards_row(li, group, u, *n, c, on))
            }
            CourseRow::Memory { atom, n } => (*n, self.memory_row(li, *atom, u, *n, c, on)),
            CourseRow::Assignment { assignment, n } => (*n, self.assignment_row(li, *assignment, u, *n, None, c, on)),
            CourseRow::SkillsHeading(name) => {
                return div()
                    .pt_5()
                    .pb_1p5()
                    .text_style(ui::Type::Caption)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.muted_foreground)
                    .truncate()
                    .child(name.clone())
                    .into_any_element();
            }
            CourseRow::SkillsRow { atom, n } => return self.skills_tab_row(li, *atom, *n, c, on),
        };
        div().when(n > 0, |d| d.border_t_1().border_color(c.border)).child(element).into_any_element()
    }
}
