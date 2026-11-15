//! Day-column layout for timed items, as in Google Calendar
//! (`src/tasks/layout.ts`): items that start close together share a
//! cluster's columns, and each widens into free columns to its right. An
//! item that starts well after everything it overlaps is drawn over them,
//! indented by its `depth`.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedItem {
    pub id: String,
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemPlacement {
    pub column: usize,
    pub span: usize,
    pub columns: usize,
    pub cluster: usize,
    pub depth: usize,
}

/// Minutes a block must start after every block it overlaps to be drawn over them.
pub const CASCADE_AFTER: i64 = 30;

struct Placed<'a> {
    item: &'a TimedItem,
    column: usize,
    depth: usize,
}

/// `layoutDay`.
pub fn layout_day(items: &[TimedItem]) -> HashMap<String, ItemPlacement> {
    let mut sorted: Vec<&TimedItem> = items.iter().collect();
    // At the same start, moments (no length) come first.
    sorted.sort_by(|a, b| {
        a.start.cmp(&b.start).then((b.start == b.end).cmp(&(a.start == a.end))).then(b.end.cmp(&a.end)).then(a.id.cmp(&b.id))
    });
    let mut placements = HashMap::new();
    let mut cluster: Vec<Placed> = Vec::new();
    let mut columns: Vec<i64> = Vec::new();
    let mut cluster_end = i64::MIN;
    let mut index = 0;
    let finish = |cluster: &mut Vec<Placed>,
                  columns: &mut Vec<i64>,
                  cluster_end: &mut i64,
                  index: &mut usize,
                  placements: &mut HashMap<String, ItemPlacement>| {
        for placed in cluster.iter() {
            let mut span = 1;
            // Widen while the next column is free for this item's whole interval.
            while placed.column + span < columns.len()
                && !cluster.iter().any(|other| {
                    other.column == placed.column + span && other.item.start < placed.item.end && placed.item.start < other.item.end
                })
            {
                span += 1;
            }
            placements.insert(
                placed.item.id.clone(),
                ItemPlacement { column: placed.column, span, columns: columns.len(), cluster: *index, depth: placed.depth },
            );
        }
        if !cluster.is_empty() {
            *index += 1;
        }
        cluster.clear();
        columns.clear();
        *cluster_end = i64::MIN;
    };
    for item in sorted {
        if item.start >= cluster_end {
            finish(&mut cluster, &mut columns, &mut cluster_end, &mut index, &mut placements);
        }
        // Started well after every block still running: draw it over the topmost one.
        let live: Vec<&Placed> = cluster.iter().filter(|p| p.item.end > item.start).collect();
        if item.end > item.start && !live.is_empty() && live.iter().all(|p| item.start - p.item.start >= CASCADE_AFTER) {
            let under = live.iter().fold(live[0], |top, entry| if entry.depth >= top.depth { entry } else { top });
            let (column, depth) = (under.column, under.depth + 1);
            columns[column] = columns[column].max(item.end);
            cluster.push(Placed { item, column, depth });
            cluster_end = cluster_end.max(item.end);
            continue;
        }
        let column = match columns.iter().position(|end| *end <= item.start) {
            Some(column) => {
                columns[column] = item.end;
                column
            }
            None => {
                columns.push(item.end);
                columns.len() - 1
            }
        };
        cluster.push(Placed { item, column, depth: 0 });
        cluster_end = cluster_end.max(item.end);
    }
    finish(&mut cluster, &mut columns, &mut cluster_end, &mut index, &mut placements);
    placements
}

/// Overlapping items shown together as one card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrowdedGroup {
    pub key: String,
    pub ids: Vec<String>,
    pub start: i64,
    pub end: i64,
}

impl CrowdedGroup {
    /// A run of short blocks (`run:`), rather than an overlapping cluster.
    pub fn is_run(&self) -> bool {
        self.key.starts_with("run:")
    }
}

fn group_of(prefix: &str, list: &mut [&TimedItem]) -> CrowdedGroup {
    list.sort_by(|a, b| a.start.cmp(&b.start).then(a.id.cmp(&b.id)));
    CrowdedGroup {
        key: format!("{prefix}:{}", list[0].id),
        ids: list.iter().map(|i| i.id.clone()).collect(),
        start: list[0].start,
        end: list.iter().map(|i| i.end).max().unwrap_or(list[0].end),
    }
}

/// `crowdedGroups`: clusters needing more columns than fit.
pub fn crowded_groups(items: &[TimedItem], placements: &HashMap<String, ItemPlacement>, max_columns: usize) -> Vec<CrowdedGroup> {
    let mut clusters: Vec<(usize, Vec<&TimedItem>)> = Vec::new();
    for item in items {
        if let Some(place) = placements.get(&item.id)
            && place.columns > max_columns
        {
            match clusters.iter_mut().find(|(c, _)| *c == place.cluster) {
                Some((_, list)) => list.push(item),
                None => clusters.push((place.cluster, vec![item])),
            }
        }
    }
    clusters.into_iter().map(|(_, mut list)| group_of("group", &mut list)).collect()
}

/// Snaps minutes to a step, within one day.
pub fn snap_minutes(minutes: f64, step: i64) -> i64 {
    let snapped = (minutes / step as f64).round() as i64 * step;
    snapped.clamp(0, 24 * 60 - step)
}

pub fn minutes_of(time: &str) -> i64 {
    let mut parts = time.split(':').map(|p| p.parse::<i64>().unwrap_or(0));
    parts.next().unwrap_or(0) * 60 + parts.next().unwrap_or(0)
}

pub fn time_of(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Line height of event text in the time grid.
pub const EVENT_LINE: f32 = 14.;
/// Calendar blocks never draw shorter than this.
pub const MIN_EVENT_HEIGHT: f32 = 20.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeFit {
    Range,
    Compact,
    Start,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventFit {
    pub title_lines: usize,
    pub time_line: bool,
    pub time: TimeFit,
    pub checkbox: bool,
    pub marks: bool,
}

/// `eventFit`: how an event's text fits its block.
pub fn event_fit(height: f32, width: f32) -> EventFit {
    let lines = (((height - 4.) / EVENT_LINE).floor() as i64).max(1) as usize;
    let checkbox = width >= 60.;
    let marks = width >= 130.;
    let time = if width >= 170. {
        TimeFit::Range
    } else if width >= 120. {
        TimeFit::Compact
    } else {
        TimeFit::Start
    };
    if lines >= 2 && !(time == TimeFit::Start && lines == 2) {
        return EventFit { title_lines: lines - 1, time_line: true, time, checkbox, marks };
    }
    if lines >= 2 {
        return EventFit { title_lines: 2, time_line: false, time: TimeFit::None, checkbox, marks };
    }
    EventFit { title_lines: 1, time_line: false, time: if width >= 120. { TimeFit::Start } else { TimeFit::None }, checkbox, marks }
}

/// `hourHeight`: pixels per hour for a view, before zoom.
pub fn hour_height(days: usize, zoom: f32) -> f32 {
    let base = if days == 1 { 72. } else { 68. };
    (base * zoom.clamp(0.5, 2.5)).round()
}

/// `sequenceGroups`: runs of three or more back-to-back blocks too short to
/// hold a line of text become one card at their real times.
pub fn sequence_groups(
    items: &[TimedItem],
    placements: &HashMap<String, ItemPlacement>,
    hour: f32,
    min_count: usize,
    gap: i64,
) -> Vec<CrowdedGroup> {
    let mut full: Vec<&TimedItem> = items.iter().filter(|i| placements.get(&i.id).map_or(1, |p| p.columns) == 1).collect();
    full.sort_by(|a, b| a.start.cmp(&b.start).then((a.end - a.start).cmp(&(b.end - b.start))).then(a.id.cmp(&b.id)));
    let short = |item: &TimedItem| ((item.end - item.start) as f32) * hour / 60. < MIN_EVENT_HEIGHT + 2.;
    let mut groups = Vec::new();
    let mut run: Vec<&TimedItem> = Vec::new();
    let mut end = i64::MIN / 2;
    let emit = |run: &mut Vec<&TimedItem>, end: &mut i64, groups: &mut Vec<CrowdedGroup>| {
        if run.len() >= min_count {
            groups.push(CrowdedGroup {
                key: format!("run:{}", run[0].id),
                ids: run.iter().map(|i| i.id.clone()).collect(),
                start: run[0].start,
                end: run.iter().map(|i| i.end).max().unwrap_or(0),
            });
        }
        run.clear();
        *end = i64::MIN / 2;
    };
    for item in full {
        if !short(item) || item.start > end + gap {
            emit(&mut run, &mut end, &mut groups);
        }
        if !short(item) {
            continue;
        }
        run.push(item);
        end = end.max(item.end);
    }
    emit(&mut run, &mut end, &mut groups);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, start: i64, end: i64) -> TimedItem {
        TimedItem { id: id.into(), start, end }
    }
    fn place(column: usize, span: usize, columns: usize, depth: usize) -> (usize, usize, usize, usize) {
        (column, span, columns, depth)
    }
    fn of(p: &ItemPlacement) -> (usize, usize, usize, usize) {
        (p.column, p.span, p.columns, p.depth)
    }

    // tests/tasks.test.ts › schedule layout
    #[test]
    fn shares_columns_among_close_starts() {
        let placed = layout_day(&[item("a", 540, 570), item("b", 545, 620), item("c", 570, 600), item("d", 720, 750)]);
        assert_eq!(of(&placed["a"]), place(0, 1, 2, 0));
        assert_eq!(of(&placed["b"]), place(1, 1, 2, 0));
        assert_eq!(of(&placed["c"]), place(0, 1, 2, 0));
        assert_eq!((placed["d"].column, placed["d"].span, placed["d"].columns, placed["d"].cluster), (0, 1, 1, 1));
        let same = layout_day(&[item("a", 540, 600), item("b", 540, 600)]);
        assert_eq!((same["a"].columns, same["a"].depth, same["b"].columns, same["b"].depth), (2, 0, 2, 0));
        assert_eq!(snap_minutes(547., 15), 540);
        assert_eq!(snap_minutes(24. * 60., 15), 24 * 60 - 15);
    }

    #[test]
    fn cascades_late_starts_over_earlier_blocks() {
        let placed = layout_day(&[item("workout", 960, 1010), item("work", 1005, 1140)]);
        assert_eq!(of(&placed["workout"]), place(0, 1, 1, 0));
        assert_eq!(of(&placed["work"]), place(0, 1, 1, 1));
        let wide = layout_day(&[item("a", 0, 120), item("b", 0, 30), item("c", 0, 30), item("d", 60, 90)]);
        assert_eq!(of(&wide["d"]), place(0, 3, 3, 1));
        let deep = layout_day(&[item("a", 0, 180), item("b", 40, 160), item("c", 80, 120)]);
        assert_eq!((deep["b"].depth, deep["c"].depth), (1, 2));
    }

    #[test]
    fn collapses_crowded_clusters() {
        let mut items: Vec<TimedItem> = (0..8).map(|i| item(&format!("r{i}"), 1290 + i * 8, 1320 + i * 8)).collect();
        items.push(item("late", 1400, 1430));
        let placed = layout_day(&items);
        assert_eq!(
            crowded_groups(&items, &placed, 2),
            vec![CrowdedGroup { key: "group:r0".into(), ids: (0..8).map(|i| format!("r{i}")).collect(), start: 1290, end: 1376 }]
        );
        assert!(crowded_groups(&items, &placed, 8).is_empty());
    }

    // tests/tasks.test.ts › calendar block fitting
    #[test]
    fn fits_text_to_blocks() {
        let fit = event_fit(200., 240.);
        assert_eq!((fit.time_line, fit.time, fit.checkbox, fit.marks, fit.title_lines), (true, TimeFit::Range, true, true, 13));
        assert_eq!(event_fit(32., 73.), EventFit { title_lines: 2, time_line: false, time: TimeFit::None, checkbox: true, marks: false });
        assert!(!event_fit(32., 50.).checkbox);
        let fit = event_fit(48., 100.);
        assert_eq!((fit.title_lines, fit.time_line, fit.time, fit.checkbox), (2, true, TimeFit::Start, true));
        let fit = event_fit(20., 150.);
        assert_eq!((fit.title_lines, fit.time_line, fit.time), (1, false, TimeFit::Start));
        assert_eq!(
            [hour_height(1, 1.), hour_height(3, 1.), hour_height(7, 1.), hour_height(7, 2.), hour_height(7, 9.)],
            [72., 68., 68., 136., 170.]
        );
    }

    // tests/tasks.test.ts › calendar runs of short blocks
    #[test]
    fn joins_runs_of_short_blocks() {
        let at = |h: i64, m: i64| h * 60 + m;
        let items = [
            item("shower", at(8, 5), at(8, 20)),
            item("cooldown", at(8, 20), at(8, 25)),
            item("floss", at(8, 25), at(8, 30)),
            item("brush", at(8, 30), at(8, 35)),
            item("meal", at(8, 35), at(8, 55)),
            item("sunscreen", at(8, 35), at(8, 35)),
            item("walk", at(8, 55), at(10, 25)),
            item("face", at(10, 25), at(10, 40)),
            item("pair-a", at(18, 35), at(18, 50)),
            item("pair-b", at(18, 50), at(18, 55)),
        ];
        let groups = sequence_groups(&items, &layout_day(&items), 72., 3, 5);
        assert_eq!(
            groups.iter().map(|g| g.ids.clone()).collect::<Vec<_>>(),
            vec![vec!["shower", "cooldown", "floss", "brush", "sunscreen"]]
        );
        assert_eq!((groups[0].start, groups[0].end), (at(8, 5), at(8, 35)));
    }
}
