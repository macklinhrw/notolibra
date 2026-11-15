//! Compares `parse_reminder`, `parse_quick_add`, `reminder_label`,
//! `extract_reminders` and `draft_reminder` with the Electron app's own
//! functions (and chrono-node) on every case in `tests/golden/reminders.json.zst`
//! (written by archive/electron/scripts/native-editor/reminders.golden.test.ts). Node ran the
//! cases in `America/Los_Angeles` and `UTC`; here those are
//! `Zone::UsRules(-480)` and `Zone::Fixed(0)`.

use note_model::calendar::date_key_of;
use note_model::js_date::{JsDate, Zone};
use note_model::quick_add::{QuickAddContext, SpanKind, parse_quick_add};
use note_model::reminders::{draft_reminder, extract_reminders, parse_reminder, reminder_label};
use serde_json::{Value, json};

fn zone(name: &str) -> Zone {
    match name {
        "America/Los_Angeles" => Zone::UsRules(-480),
        "UTC" => Zone::Fixed(0),
        other => panic!("unknown zone {other}"),
    }
}

fn moment(case: &Value) -> JsDate {
    let m: Vec<i64> = case["moment"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
    JsDate::local(zone(case["zone"].as_str().unwrap()), m[0], m[1], m[2], m[3], m[4], m[5], 0)
}

fn kind(kind: SpanKind) -> &'static str {
    match kind {
        SpanKind::Date => "date",
        SpanKind::Recurrence => "recurrence",
        SpanKind::Duration => "duration",
        SpanKind::Priority => "priority",
        SpanKind::Project => "project",
        SpanKind::Section => "section",
        SpanKind::Label => "label",
    }
}

fn report(name: &str, failures: &[String], total: usize) -> usize {
    println!("{name}: {} of {total} match ({:.2}%)", total - failures.len(), 100. * (total - failures.len()) as f64 / total.max(1) as f64);
    for failure in failures.iter().take(25) {
        println!("  {failure}");
    }
    failures.len()
}

#[test]
fn reminders_match_the_electron_app() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/reminders.json.zst");
    let file = std::fs::File::open(path).expect("golden file");
    let decoder = ruzstd::decoding::StreamingDecoder::new(file).expect("zstd golden");
    let golden: Value = serde_json::from_reader(std::io::BufReader::new(decoder)).unwrap();
    let mut failed = 0;

    let cases = golden["cases"].as_array().unwrap();
    let (mut reminder_failures, mut quick_failures) = (Vec::new(), Vec::new());
    for case in cases {
        let now = moment(case);
        assert_eq!(now.time, case["epoch"].as_i64().unwrap(), "moment {:?} in {}", case["moment"], case["zone"]);
        let input = case["input"].as_str().unwrap();
        let reminder = parse_reminder(input, now, "09:00").map_or(Value::Null, |r| {
            let mut value = json!({ "date": r.date, "time": r.time, "text": r.text });
            if let Some(rule) = r.recurrence {
                value["recurrence"] = json!(rule);
            }
            value
        });
        if reminder != case["reminder"] {
            reminder_failures
                .push(format!("{} {:?} {input:?}: expected {} got {reminder}", case["zone"], case["moment"], case["reminder"]));
        }
        let today = date_key_of(now);
        let quick =
            parse_quick_add(input, &QuickAddContext { projects: &[], today: &today, inbox: None, now: Some(now), zone: now.zone }, true);
        let quick = json!({
            "title": quick.title, "date": quick.date, "time": quick.time, "seconds": quick.seconds, "duration": quick.duration,
            "recurrence": quick.recurrence, "priority": quick.priority, "labels": quick.labels,
            "spans": quick.spans.iter().map(|s| json!({ "from": s.from, "to": s.to, "kind": kind(s.kind) })).collect::<Vec<_>>(),
        });
        if quick != case["quick"] {
            quick_failures.push(format!("{} {:?} {input:?}: expected {} got {quick}", case["zone"], case["moment"], case["quick"]));
        }
    }
    failed += report("parseReminder", &reminder_failures, cases.len());
    failed += report("parseQuickAdd", &quick_failures, cases.len());

    let labels = golden["labels"].as_array().unwrap();
    let mut label_failures = Vec::new();
    for case in labels {
        let label = reminder_label(case["date"].as_str().unwrap(), case["time"].as_str().unwrap(), moment(case));
        let actual = json!({ "text": label.text, "due": label.due, "full": label.full });
        let expected = json!({ "text": case["text"], "due": case["due"], "full": case["full"] });
        if actual != expected {
            label_failures
                .push(format!("{} {:?} {} {}: expected {expected} got {actual}", case["zone"], case["moment"], case["date"], case["time"]));
        }
    }
    failed += report("reminderLabel", &label_failures, labels.len());

    let notes = golden["extracted"].as_array().unwrap();
    let mut extract_failures = Vec::new();
    for case in notes {
        let note = case["note"].as_str().unwrap();
        let actual: Vec<Value> = extract_reminders(note)
            .into_iter()
            .map(|r| json!({ "from": r.from, "to": r.to, "date": r.date, "time": r.time, "text": r.text, "recurrence": r.recurrence }))
            .collect();
        if Value::Array(actual.clone()) != case["reminders"] {
            extract_failures.push(format!("{note:?}: expected {} got {}", case["reminders"], Value::Array(actual)));
        }
    }
    failed += report("extractReminders", &extract_failures, notes.len());

    let drafts = golden["drafts"].as_array().unwrap();
    let mut draft_failures = Vec::new();
    for case in drafts {
        let line = case["line"].as_str().unwrap();
        let actual = draft_reminder(line).map_or(Value::Null, |d| json!({ "from": d.from, "text": d.text }));
        if actual != case["draft"] {
            draft_failures.push(format!("{line:?}: expected {} got {actual}", case["draft"]));
        }
    }
    failed += report("draftReminder", &draft_failures, drafts.len());

    assert_eq!(failed, 0, "golden mismatches");
}
