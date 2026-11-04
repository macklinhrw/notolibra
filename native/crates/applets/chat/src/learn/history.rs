//! Back and forward in Learn (⌘[ ⌘] in regular mode, ⌃O ⌃I in Vim mode;
//! docs/keymaps.md → What shipped): the pages Learn showed (Today, a
//! lesson's map or course page, an explainer, a skill), as a browser's
//! history. A study step, a review or a test isn't a place to come back to
//! (each runs from its start), so it isn't recorded; the page under it is.

use super::pane::{LearnPane, Page};
use gpui_kit::*;

actions!(learn_pane, [LearnBack, LearnForward]);

#[derive(Debug, Default)]
pub struct LearnHistory {
    back: Vec<Page>,
    forward: Vec<Page>,
    last: Option<Page>,
    traversing: bool,
}

/// Whether a page can be shown again from its name alone.
fn revisitable(page: &Page) -> bool {
    !matches!(page, Page::Study(_) | Page::NewLesson)
}

impl LearnHistory {
    /// The page shown now (each frame): a new one pushes the one before.
    pub fn shown(&mut self, page: &Page) {
        if self.last.as_ref() == Some(page) {
            return;
        }
        if let Some(last) = self.last.take()
            && !self.traversing
            && revisitable(&last)
        {
            self.back.retain(|p| *p != last);
            self.back.push(last);
            if self.back.len() > 50 {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        if revisitable(page) || self.last.is_none() {
            self.last = Some(page.clone());
        }
        self.traversing = false;
    }

    fn step(&mut self, back: bool) -> Option<Page> {
        let here = self.last.clone();
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        let target = from.pop()?;
        if let Some(here) = here {
            to.push(here);
        }
        self.last = Some(target.clone());
        self.traversing = true;
        Some(target)
    }

    pub fn back_for_test(&self) -> Vec<Page> {
        self.back.clone()
    }
}

impl LearnPane {
    /// Back (`back`) or forward through the pages Learn showed.
    pub(super) fn learn_history(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.nav.step(back) else {
            crate::vim_layer::say(if back { "Nothing to go back to" } else { "Nothing to go forward to" }, window, cx);
            return;
        };
        // A run in progress is left as Escape leaves it.
        self.test_run = None;
        self.assignment_run = None;
        self.session = None;
        match page {
            Page::Today => self.show_today(cx),
            Page::Course(path) => self.show_course(&path, cx),
            Page::Lesson(path) => self.show_lesson(&path, cx),
            Page::Explainer(path) => {
                self.open_native_explainer(&path, cx);
                self.page = Page::Explainer(path);
            }
            Page::Skill(path) => self.open_skill(&path, window, cx),
            Page::Study(_) | Page::NewLesson => {}
        }
        cx.notify();
    }

    pub(super) fn history_listeners(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &LearnBack, window, cx| this.learn_history(true, window, cx)))
            .on_action(cx.listener(|this, _: &LearnForward, window, cx| this.learn_history(false, window, cx)))
    }

    /// The pages Back would show, newest last, for checks.
    pub fn history_for_test(&self) -> Vec<Page> {
        self.nav.back_for_test()
    }
}

#[cfg(test)]
mod tests {
    use super::{LearnHistory, Page};

    #[test]
    fn pages_are_remembered_but_runs_are_not() {
        let mut nav = LearnHistory::default();
        nav.shown(&Page::Today);
        nav.shown(&Page::Course("a.md".into()));
        nav.shown(&Page::Study("s.md".into()));
        nav.shown(&Page::Skill("k.md".into()));
        assert_eq!(nav.back, vec![Page::Today, Page::Course("a.md".into())]);
        assert_eq!(nav.step(true), Some(Page::Course("a.md".into())));
        nav.shown(&Page::Course("a.md".into()));
        assert_eq!(nav.forward, vec![Page::Skill("k.md".into())]);
        assert_eq!(nav.step(false), Some(Page::Skill("k.md".into())));
        nav.shown(&Page::Skill("k.md".into()));
        assert_eq!(nav.back, vec![Page::Today, Page::Course("a.md".into())]);
    }
}
