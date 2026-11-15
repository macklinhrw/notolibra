//! Reading progress: `src/epub/vendor/progress.js` (`SectionProgress`, and
//! `TOCProgress`'s grouping as pure data; the caller compares fragment
//! elements with its own DOM).
//!
//! Ported from foliate-js, revision 78914aef4466eb960965702401634c2cb348e9b1
//! (MIT, Copyright (c) 2022 John Factotum; src/epub/vendor/LICENSE).

use crate::package::{Package, TocItem};

/// The bytes per location `View.open` passes (`new SectionProgress(sections, 1500, 1600)`).
pub const SIZE_PER_LOC: f64 = 1500.0;
/// The bytes per minute of reading `View.open` passes.
pub const SIZE_PER_TIME_UNIT: f64 = 1600.0;

/// `getProgress`'s result.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub fraction: f64,
    pub section_current: usize,
    pub section_total: usize,
    pub location_current: f64,
    pub location_next: f64,
    pub location_total: f64,
    /// Minutes left in the section and in the book.
    pub time_section: f64,
    pub time_total: f64,
}

/// `SectionProgress`: progress by section sizes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionProgress {
    sizes: Vec<f64>,
    size_per_loc: f64,
    size_per_time_unit: f64,
    size_total: f64,
    section_fractions: Vec<f64>,
}

impl SectionProgress {
    /// `new SectionProgress(sections, sizePerLoc, sizePerTimeUnit)`, from
    /// each section's archive size and whether it is linear (`linear != 'no'`).
    pub fn new(sizes: &[(u64, bool)], size_per_loc: f64, size_per_time_unit: f64) -> SectionProgress {
        let sizes: Vec<f64> = sizes.iter().map(|&(size, linear)| if linear && size > 0 { size as f64 } else { 0.0 }).collect();
        let size_total: f64 = sizes.iter().sum();
        let mut section_fractions = vec![0.0];
        let mut sum = 0.0;
        for size in &sizes {
            sum += size;
            section_fractions.push(sum / size_total);
        }
        SectionProgress { sizes, size_per_loc, size_per_time_unit, size_total, section_fractions }
    }

    /// `getProgress(index, fractionInSection, pageFraction)`.
    pub fn get_progress(&self, index: usize, fraction_in_section: f64, page_fraction: f64) -> Progress {
        let size_in_section = self.sizes.get(index).copied().unwrap_or(0.0);
        let size_before: f64 = self.sizes[..index.min(self.sizes.len())].iter().sum();
        let size = size_before + fraction_in_section * size_in_section;
        let next_size = size + page_fraction * size_in_section;
        let remaining_total = self.size_total - size;
        let remaining_section = (1.0 - fraction_in_section) * size_in_section;
        Progress {
            fraction: next_size / self.size_total,
            section_current: index,
            section_total: self.sizes.len(),
            location_current: (size / self.size_per_loc).floor(),
            location_next: (next_size / self.size_per_loc).floor(),
            location_total: (self.size_total / self.size_per_loc).ceil(),
            time_section: remaining_section / self.size_per_time_unit,
            time_total: remaining_total / self.size_per_time_unit,
        }
    }

    /// `getSection(fraction)`: the inverse, a section index and the fraction
    /// within it.
    pub fn get_section(&self, fraction: f64) -> (usize, f64) {
        if fraction <= 0.0 {
            return (0, 0.0);
        }
        if fraction >= 1.0 {
            return (self.sizes.len().saturating_sub(1), 1.0);
        }
        let fraction = fraction + f64::EPSILON;
        let Some(found) = self.section_fractions.iter().position(|x| *x > fraction) else { return (0, 0.0) };
        let Some(mut index) = found.checked_sub(1) else { return (0, 0.0) };
        while index < self.sizes.len() && self.sizes[index] == 0.0 {
            index += 1;
        }
        let Some(&size) = self.sizes.get(index) else { return (index, f64::NAN) };
        let fraction_in_section = (fraction - self.section_fractions[index]) / (size / self.size_total);
        (index, fraction_in_section)
    }
}

/// One section's contents entries (`TOCProgress`'s `map` values).
#[derive(Clone, Debug, Default, PartialEq)]
struct Group {
    /// The flattened entry before the group's first.
    prev: Option<usize>,
    /// Flattened entries with their fragments.
    items: Vec<(Option<String>, usize)>,
}

/// `TOCProgress`: which contents (or page-list) entry a position is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TocProgress {
    items: Vec<TocItem>,
    groups: Vec<Group>,
    /// Each section's group, by section index.
    sections: Vec<Option<usize>>,
}

/// `flatten`: depth-first, each entry before its subitems.
fn flatten(items: &[TocItem], out: &mut Vec<TocItem>) {
    for item in items {
        out.push(item.clone());
        flatten(&item.subitems, out);
    }
}

impl TocProgress {
    /// `init({ toc, ids, splitHref })`: `section_hrefs` are the sections'
    /// ids (their manifest hrefs).
    pub fn new(toc: &[TocItem], section_hrefs: &[String]) -> TocProgress {
        let mut items = Vec::new();
        flatten(toc, &mut items);
        let mut keys: Vec<Option<String>> = Vec::new();
        let mut groups: Vec<Group> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let (id, fragment) = Package::split_toc_href(item.href.as_deref());
            match keys.iter().position(|key| *key == id) {
                Some(group) => groups[group].items.push((fragment, i)),
                None => {
                    keys.push(id);
                    groups.push(Group { prev: i.checked_sub(1), items: vec![(fragment, i)] });
                }
            }
        }
        // A section without entries takes the previous section's.
        let mut sections: Vec<Option<usize>> = Vec::new();
        for (i, href) in section_hrefs.iter().enumerate() {
            let own = keys.iter().position(|key| key.as_deref() == Some(href.as_str()));
            let value = own.or_else(|| i.checked_sub(1).and_then(|previous| sections[previous]));
            sections.push(value);
        }
        TocProgress { items, groups, sections }
    }

    /// The section's previous entry and its entries with their fragments;
    /// `None` when no entry applies (`getProgress` returns null).
    pub fn items_for_section(&self, index: usize) -> Option<(Option<&TocItem>, Vec<(Option<String>, &TocItem)>)> {
        let group = &self.groups[(*self.sections.get(index)?)?];
        Some((group.prev.map(|i| &self.items[i]), group.items.iter().map(|(fragment, i)| (fragment.clone(), &self.items[*i])).collect()))
    }

    /// `getProgress(index, range)`. `starts_after(fragment)` tells whether
    /// the fragment's element comes after the range's start
    /// (`range.comparePoint(el, 0) > 0`), `None` when there is no such
    /// element; `None` for no range.
    pub fn get_progress(&self, index: usize, starts_after: Option<&dyn Fn(Option<&str>) -> Option<bool>>) -> Option<&TocItem> {
        let (prev, items) = self.items_for_section(index)?;
        let Some(starts_after) = starts_after else { return items.first().map(|(_, item)| *item) };
        if items.len() == 1 && items[0].0.as_deref().is_none_or(str::is_empty) {
            return Some(items[0].1);
        }
        for (i, (fragment, _)) in items.iter().enumerate() {
            if starts_after(fragment.as_deref()) == Some(true) {
                return i.checked_sub(1).map(|previous| items[previous].1).or(prev);
            }
        }
        items.last().map(|(_, item)| *item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, href: &str, subitems: Vec<TocItem>) -> TocItem {
        TocItem { label: label.into(), href: Some(href.into()), subitems, types: Vec::new() }
    }

    #[test]
    fn section_progress_matches_progress_js() {
        let progress = SectionProgress::new(&[(3000, true), (0, true), (1500, false), (6000, true)], SIZE_PER_LOC, SIZE_PER_TIME_UNIT);
        let p = progress.get_progress(3, 0.5, 0.25);
        assert_eq!(p.fraction, (3000.0 + 3000.0 + 1500.0) / 9000.0);
        assert_eq!((p.section_current, p.section_total), (3, 4));
        assert_eq!((p.location_current, p.location_next, p.location_total), (4.0, 5.0, 6.0));
        assert_eq!(p.time_section, 3000.0 / 1600.0);
        assert_eq!(p.time_total, 3000.0 / 1600.0);
        assert_eq!(progress.get_section(0.0), (0, 0.0));
        assert_eq!(progress.get_section(1.0), (3, 1.0));
        let (index, within) = progress.get_section(0.5);
        assert_eq!(index, 3);
        assert!((within - 0.25).abs() < 1e-9);
        let (index, within) = progress.get_section(0.2);
        assert_eq!(index, 0);
        assert!((within - 0.6).abs() < 1e-9);
    }

    #[test]
    fn toc_progress_groups_entries_by_section() {
        let toc = vec![
            item("One", "a.xhtml", vec![item("One.1", "a.xhtml#s1", vec![]), item("One.2", "a.xhtml#s2", vec![])]),
            item("Two", "c.xhtml", vec![]),
        ];
        let hrefs: Vec<String> = ["a.xhtml", "b.xhtml", "c.xhtml"].map(String::from).to_vec();
        let progress = TocProgress::new(&toc, &hrefs);
        assert_eq!(progress.get_progress(0, None).map(|i| i.label.as_str()), Some("One"));
        // b.xhtml has no entries: it takes a.xhtml's group.
        assert_eq!(progress.get_progress(1, None).map(|i| i.label.as_str()), Some("One"));
        let (prev, items) = progress.items_for_section(2).unwrap();
        assert_eq!(prev.map(|i| i.label.as_str()), Some("One.2"));
        assert_eq!(items.len(), 1);
        // The range is past s1 but before s2.
        let after = |fragment: Option<&str>| Some(fragment == Some("s2"));
        assert_eq!(progress.get_progress(0, Some(&after)).map(|i| i.label.as_str()), Some("One.1"));
        let none = |_: Option<&str>| None;
        assert_eq!(progress.get_progress(0, Some(&none)).map(|i| i.label.as_str()), Some("One.2"));
        assert_eq!(progress.get_progress(5, None), None);
    }
}
