//! The tab strip's sizing rule (`tab-strip.ts`), chosen from the space
//! available:
//! - `Full`: natural widths (capped);
//! - `Shrink`: labels truncate, each tab keeps about seven readable characters;
//! - `Active`: the active tab keeps its label; the others become icons, with List tabs;
//! - `Icons`: every tab is an icon, with List tabs;
//! - `Overflow`: icons that scroll, with List tabs.
//!
//! The header's own controls are part of the plan: Maximize shows beside
//! labelled tabs and steps aside for icons (a maximized pane keeps Restore).
//! The plan depends only on the space and the titles, never on the current
//! mode, so resizing cannot oscillate.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMode {
    Full,
    Shrink,
    Active,
    Icons,
    Overflow,
}

/// `tabSizes`: minimums keep about seven readable characters.
pub const ICON: f64 = 32.;
pub const LABEL_MIN: f64 = 92.;
pub const ACTIVE_MIN: f64 = 112.;
pub const MAX: f64 = 200.;
/// Padding 12+8, icon 15, two 7px gaps, close 22, and slack for rounding.
pub const TAB_CHROME: f64 = 75.;
/// The unsaved dot and its gap.
pub const DOT_WIDTH: f64 = 13.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabPlan {
    pub mode: TabMode,
    pub maximize: bool,
    /// List tabs shows, for overflow and icon tabs.
    pub list: bool,
}

/// `planTabStrip`: `space` is the width for tabs beside the always-present
/// controls; `control` one more header control (Maximize or List tabs);
/// `keep_maximize` that the pane is maximized.
pub fn plan_tab_strip(space: f64, control: f64, naturals: &[f64], active: Option<usize>, keep_maximize: bool) -> TabPlan {
    let labelled = space - control;
    let compact = if keep_maximize { labelled } else { space };
    let widths: Vec<f64> = naturals.iter().map(|width| width.min(MAX)).collect();
    let total = |list: &[f64]| list.iter().sum::<f64>();
    let several = widths.len() > 1;
    let labels = |mode| TabPlan { mode, maximize: true, list: mode == TabMode::Active };
    if total(&widths) <= labelled {
        return labels(TabMode::Full);
    }
    let shrunk: Vec<f64> = widths
        .iter()
        .enumerate()
        .map(|(index, width)| width.min(if Some(index) == active { ACTIVE_MIN } else { LABEL_MIN }))
        .collect();
    if total(&shrunk) <= labelled {
        return labels(TabMode::Shrink);
    }
    // Active mode also shows List tabs: room for both controls.
    if several
        && let Some(active) = active
        && (widths.len() - 1) as f64 * ICON + widths[active].min(ACTIVE_MIN) <= labelled - control
    {
        return labels(TabMode::Active);
    }
    // Several icon tabs show List tabs as well, so they leave it a control's room.
    let icons = widths.len() as f64 * ICON <= compact - if several { control } else { 0. };
    TabPlan { mode: if icons { TabMode::Icons } else { TabMode::Overflow }, maximize: keep_maximize, list: !icons || several }
}

/// `iconTab`: whether a tab shows as an icon in a mode.
pub fn icon_tab(mode: TabMode, index: usize, active: Option<usize>) -> bool {
    matches!(mode, TabMode::Icons | TabMode::Overflow) || mode == TabMode::Active && Some(index) != active
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABS: [f64; 4] = [140., 120., 180., 110.];
    const CONTROL: f64 = 30.;
    fn mode(space: f64, naturals: &[f64], active: usize) -> TabMode {
        plan_tab_strip(space, CONTROL, naturals, Some(active), false).mode
    }

    #[test]
    fn steps_from_full_labels_to_scrolling_icons_as_space_shrinks() {
        assert_eq!(mode(600., &TABS, 0), TabMode::Full);
        assert_eq!(mode(450., &TABS, 0), TabMode::Shrink);
        // Active mode shows List tabs too, so it needs room for a second control.
        assert_eq!(mode(280., &TABS, 0), TabMode::Active);
        assert_eq!(mode(260., &TABS, 0), TabMode::Icons);
        // Several icon tabs leave room for List tabs.
        assert_eq!(mode(170., &TABS, 0), TabMode::Icons);
        assert_eq!(mode(150., &TABS, 0), TabMode::Overflow);
        assert_eq!(mode(120., &TABS, 0), TabMode::Overflow);
    }

    #[test]
    fn is_monotonic() {
        let order = [TabMode::Full, TabMode::Shrink, TabMode::Active, TabMode::Icons, TabMode::Overflow];
        let mut previous = 0;
        let mut space = 800.;
        while space >= 0. {
            let rank = order.iter().position(|m| *m == mode(space, &TABS, 2)).unwrap();
            assert!(rank >= previous);
            previous = rank;
            space -= 3.;
        }
    }

    #[test]
    fn shows_maximize_beside_labels_and_keeps_restore_on_a_maximized_pane() {
        assert_eq!(plan_tab_strip(600., CONTROL, &TABS, Some(0), false), TabPlan { mode: TabMode::Full, maximize: true, list: false });
        assert_eq!(plan_tab_strip(280., CONTROL, &TABS, Some(0), false), TabPlan { mode: TabMode::Active, maximize: true, list: true });
        assert_eq!(plan_tab_strip(170., CONTROL, &TABS, Some(0), false), TabPlan { mode: TabMode::Icons, maximize: false, list: true });
        // Restore stays, so icons get one control less room.
        assert_eq!(plan_tab_strip(170., CONTROL, &TABS, Some(0), true), TabPlan { mode: TabMode::Overflow, maximize: true, list: true });
        // One tab needs no list.
        assert_eq!(plan_tab_strip(40., CONTROL, &[150.], Some(0), false), TabPlan { mode: TabMode::Icons, maximize: false, list: false });
    }

    #[test]
    fn treats_every_pane_alike_and_caps_long_titles() {
        assert_eq!(mode(MAX + CONTROL, &[900.], 0), TabMode::Full);
        assert_eq!(mode(ICON, &[900.], 0), TabMode::Icons);
        // A single tab has no "active among icons" step.
        assert_eq!(mode(90., &[150.], 0), TabMode::Icons);
    }

    #[test]
    fn keeps_only_the_active_tab_labelled_in_the_active_mode() {
        assert_eq!([0, 1, 2].map(|i| icon_tab(TabMode::Active, i, Some(1))), [true, false, true]);
        assert_eq!([0, 1].map(|i| icon_tab(TabMode::Shrink, i, Some(1))), [false, false]);
        assert_eq!([0, 1].map(|i| icon_tab(TabMode::Overflow, i, Some(1))), [true, true]);
    }
}
