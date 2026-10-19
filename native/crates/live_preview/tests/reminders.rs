//! Reminder chips in live preview and Reading view (`ReminderChip` in
//! src/editor/live-preview.ts, `renderReminders` in src/reminders/render.ts).

use live_preview::{PreviewInput, SelectionRange, Widget};

fn chips(text: &str, reading: bool, caret: Option<u32>) -> Vec<(u32, u32, Option<Widget>)> {
    let tree = markdown::parse(text);
    let selection: Vec<SelectionRange> = caret.map(SelectionRange::caret).into_iter().collect();
    let input = PreviewInput { selection: &selection, focused: caret.is_some(), reading, ..Default::default() };
    live_preview::preview_decorations(text, &tree, &input)
        .replacements
        .into_iter()
        .filter(|r| text[r.from as usize..r.to as usize].contains("@reminder") || text[r.from as usize..r.to as usize].contains('🔁'))
        .map(|r| (r.from, r.to, r.widget))
        .collect()
}

fn chip(date: &str, time: &str, recurrence: Option<&str>) -> Option<Widget> {
    Some(Widget::Reminder { date: date.into(), time: time.into(), recurrence: recurrence.map(str::to_string) })
}

#[test]
fn live_preview_chips_and_hides_the_repeat_tail() {
    let text = "Call @reminder 2026-11-02 08:30 the dentist 🔁 every monday\n";
    let tail = text.find(" 🔁").unwrap() as u32;
    assert_eq!(chips(text, false, None), [(5, 31, chip("2026-11-02", "08:30", Some("every monday"))), (tail, text.len() as u32 - 1, None)]);
    // The caret on it shows its source.
    assert!(chips(text, false, Some(20)).is_empty());
}

#[test]
fn a_line_with_code_after_the_reminder_is_a_chip_only_in_reading_view() {
    let text = "Text @reminder 2027-01-03 10:00 dinner 🔁 daily and `code` stays.\n";
    assert!(chips(text, false, None).is_empty());
    let found = chips(text, true, None);
    assert_eq!(found[0], (5, 31, chip("2027-01-03", "10:00", Some("daily and"))));
    // The text before the rule stays; the rule up to the code span is hidden.
    let kept = text.find(" 🔁").unwrap() as u32;
    assert_eq!(found[1], (kept, text.find('`').unwrap() as u32, None));
}
