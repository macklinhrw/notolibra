//! Turning a page's navigation events into history visits, independently of
//! the engine and the interface (one tracker per page).
//!
//! The engine reports, for the main frame: a cross-document navigation
//! starting, a new document committing (with its address, after
//! redirects), and the page's state as it changes (address, title,
//! loading). From those:
//! - **A commit is a visit** to the committed address.
//! - **An address change with no navigation in flight** is a same-document
//!   navigation (`history.pushState`, a fragment link): a visit too, as
//!   Firefox records them. The engine has no event for these, so they're
//!   read from the state.
//! - **Transitions:** the app knows what it started itself, and says so
//!   with [`VisitTracker::expect`] before loading (typed, a bookmark, a
//!   reload); anything else the page started is a link. The engine reports
//!   no transition of its own (`docs/browser-data.md`, engine gaps).
//! - **Titles** arrive after the commit; each new title for the current
//!   address is reported once.

use crate::history::Transition;

/// What the engine said about a page's main frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationEvent {
    /// A cross-document navigation started (not yet committed).
    Started,
    /// A new document committed at `url`.
    Committed { url: String },
    /// The page's state: its current address and title, and whether it's loading.
    State { url: String, title: String, loading: bool },
}

/// What history should record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryAction {
    Visit { url: String, transition: Transition },
    Title { url: String, title: String },
}

#[derive(Default)]
pub struct VisitTracker {
    /// The transition the app announced for its next navigation.
    expected: Option<Transition>,
    /// The current document's address, as last recorded.
    current: Option<String>,
    /// A cross-document navigation is in flight (started, not committed).
    navigating: bool,
    /// The title last reported for `current`.
    title: Option<String>,
}

impl VisitTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// The app is about to navigate itself (`Typed`, `Bookmark`, `Reload`):
    /// the next visit takes this transition.
    pub fn expect(&mut self, transition: Transition) {
        self.expected = Some(transition);
    }

    pub fn event(&mut self, event: &NavigationEvent) -> Vec<HistoryAction> {
        let mut actions = Vec::new();
        match event {
            NavigationEvent::Started => self.navigating = true,
            NavigationEvent::Committed { url } => {
                self.navigating = false;
                let transition = match self.expected.take() {
                    Some(transition) => transition,
                    // The page reloading itself (location.reload()).
                    None if self.current.as_deref() == Some(url.as_str()) => Transition::Reload,
                    None => Transition::Link,
                };
                if self.current.as_deref() != Some(url.as_str()) {
                    self.title = None;
                }
                self.current = Some(url.clone());
                actions.push(HistoryAction::Visit { url: url.clone(), transition });
            }
            NavigationEvent::State { url, title, loading } => {
                if url.is_empty() {
                    return actions;
                }
                // A same-document navigation: the address moved with no
                // navigation in flight, after the page's first commit.
                if !self.navigating && !*loading && self.current.is_some() && self.current.as_deref() != Some(url.as_str()) {
                    self.current = Some(url.clone());
                    self.title = None;
                    let transition = self.expected.take().unwrap_or(Transition::Link);
                    actions.push(HistoryAction::Visit { url: url.clone(), transition });
                }
                if self.current.as_deref() == Some(url.as_str())
                    && !title.is_empty()
                    && self.title.as_deref() != Some(title.as_str())
                    && title != url
                {
                    self.title = Some(title.clone());
                    actions.push(HistoryAction::Title { url: url.clone(), title: title.clone() });
                }
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(url: &str, title: &str, loading: bool) -> NavigationEvent {
        NavigationEvent::State { url: url.into(), title: title.into(), loading }
    }

    fn committed(url: &str) -> NavigationEvent {
        NavigationEvent::Committed { url: url.into() }
    }

    fn visit(url: &str, transition: Transition) -> HistoryAction {
        HistoryAction::Visit { url: url.into(), transition }
    }

    fn title(url: &str, title: &str) -> HistoryAction {
        HistoryAction::Title { url: url.into(), title: title.into() }
    }

    fn run(tracker: &mut VisitTracker, events: &[NavigationEvent]) -> Vec<HistoryAction> {
        events.iter().flat_map(|e| tracker.event(e)).collect()
    }

    #[test]
    fn a_typed_load_then_a_link() {
        let mut tracker = VisitTracker::new();
        tracker.expect(Transition::Typed);
        let actions = run(
            &mut tracker,
            &[
                NavigationEvent::Started,
                state("https://a.com/", "", true),
                committed("https://a.com/"),
                state("https://a.com/", "A", true),
                state("https://a.com/", "A", false),
                NavigationEvent::Started,
                // The engine may show the destination while it loads.
                state("https://a.com/next", "A", true),
                committed("https://a.com/next"),
                state("https://a.com/next", "Next", false),
            ],
        );
        assert_eq!(
            actions,
            [
                visit("https://a.com/", Transition::Typed),
                title("https://a.com/", "A"),
                visit("https://a.com/next", Transition::Link),
                title("https://a.com/next", "Next")
            ]
        );
    }

    #[test]
    fn same_document_navigations_are_visits() {
        let mut tracker = VisitTracker::new();
        run(&mut tracker, &[NavigationEvent::Started, committed("https://yt.com/"), state("https://yt.com/", "Home", false)]);
        let actions =
            run(&mut tracker, &[state("https://yt.com/watch?v=1", "Home", false), state("https://yt.com/watch?v=1", "Video 1", false)]);
        assert_eq!(
            actions,
            [
                visit("https://yt.com/watch?v=1", Transition::Link),
                title("https://yt.com/watch?v=1", "Home"),
                title("https://yt.com/watch?v=1", "Video 1")
            ]
        );
    }

    #[test]
    fn reloads_and_announced_bookmarks() {
        let mut tracker = VisitTracker::new();
        run(&mut tracker, &[committed("https://a.com/")]);
        assert_eq!(
            run(&mut tracker, &[NavigationEvent::Started, committed("https://a.com/")]),
            [visit("https://a.com/", Transition::Reload)]
        );
        tracker.expect(Transition::Bookmark);
        assert_eq!(
            run(&mut tracker, &[NavigationEvent::Started, committed("https://b.com/")]),
            [visit("https://b.com/", Transition::Bookmark)]
        );
        // The announcement is used once.
        assert_eq!(
            run(&mut tracker, &[NavigationEvent::Started, committed("https://c.com/")]),
            [visit("https://c.com/", Transition::Link)]
        );
    }

    #[test]
    fn a_title_equal_to_the_address_is_no_title() {
        let mut tracker = VisitTracker::new();
        let actions = run(&mut tracker, &[committed("https://a.com/x.txt"), state("https://a.com/x.txt", "https://a.com/x.txt", false)]);
        assert_eq!(actions, [visit("https://a.com/x.txt", Transition::Link)]);
    }

    #[test]
    fn state_before_the_first_commit_records_nothing() {
        let mut tracker = VisitTracker::new();
        assert!(run(&mut tracker, &[state("https://a.com/", "A", false)]).is_empty());
    }
}
