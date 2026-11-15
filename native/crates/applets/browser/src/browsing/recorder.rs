//! A browser pane's history recording: its page's navigation events
//! (`PageState::navigations`, from the engine's handlers) go through a
//! `VisitTracker` (`browser_data::tracker`), and the visits and titles it
//! yields are written on the store's writer thread. The page's icon is
//! saved for its address as it arrives.

use browser_data::history::{Transition, Visit};
use browser_data::tracker::{HistoryAction, NavigationEvent, VisitTracker};
use std::sync::Arc;

#[derive(Default)]
pub struct PageRecorder {
    tracker: VisitTracker,
    /// The icon last saved, by pointer, so each arrives once.
    icon: Option<Arc<Vec<u8>>>,
    /// Off for pages whose visits aren't kept (a private window).
    pub disabled: bool,
}

impl PageRecorder {
    /// The app is about to navigate the page itself.
    pub fn expect(&mut self, transition: Transition) {
        self.tracker.expect(transition);
    }

    /// Records what the page's events mean. Returns the visits recorded,
    /// for the pane's star to refresh.
    pub fn record(&mut self, events: Vec<NavigationEvent>) -> usize {
        let mut actions = Vec::new();
        for event in events {
            // A page the app opened in a new pane gets its announced transition.
            if let NavigationEvent::Committed { url } = &event
                && let Some(transition) = super::take_announcement(url)
            {
                self.tracker.expect(transition);
            }
            actions.extend(self.tracker.event(&event));
        }
        if self.disabled || actions.is_empty() {
            return 0;
        }
        let now = browser_data::store::now_ms();
        let visits = actions.iter().filter(|a| matches!(a, HistoryAction::Visit { .. })).count();
        super::submit(move |store| {
            for action in actions {
                let result = match action {
                    HistoryAction::Visit { url, transition } => {
                        store.record_visit(&Visit { url, title: None, time: now, transition }).map(|_| ())
                    }
                    HistoryAction::Title { url, title } => store.set_title(&url, &title).map(|_| ()),
                };
                if let Err(error) = result {
                    log::warn!("history: {error}");
                }
            }
        });
        visits
    }

    /// Saves the page's icon for `url` once per icon.
    pub fn icon(&mut self, url: &str, icon_url: &str, png: Option<&Arc<Vec<u8>>>) {
        let Some(png) = png else { return };
        if self.disabled || self.icon.as_ref().is_some_and(|last| Arc::ptr_eq(last, png)) || !browser_data::url::is_recordable(url) {
            return;
        }
        self.icon = Some(png.clone());
        let (url, png) = (url.to_owned(), png.clone());
        // Without the icon's own address, the page's site names it.
        let icon_url = if icon_url.is_empty() {
            format!("{}/favicon", url.split('/').take(3).collect::<Vec<_>>().join("/"))
        } else {
            icon_url.to_owned()
        };
        super::submit(move |store| {
            if let Err(error) = store.set_icon(&url, &icon_url, &png) {
                log::warn!("history: icon: {error}");
            }
        });
    }
}
