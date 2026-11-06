//! A month's calendar page as `ui::MonthGrid` cells: the 42 days from the
//! week holding the 1st, today and the chosen day marked, each with its
//! long date as the tooltip. Date fields and schedulers build their
//! `ui::Calendar` from it.

use note_model::calendar::{date_key, parse_day};
use note_model::calendar_month::{Month, calendar_days, short_weekday};

pub struct MonthPage {
    /// The weekdays' initials, in the page's order.
    pub weekdays: Vec<&'static str>,
    /// Each cell's day (`2026-10-21`).
    pub keys: Vec<String>,
    pub cells: Vec<::ui::DayCell>,
}

/// `month`'s page; with `dim_past`, days before `today` are muted.
pub fn month_page(month: Month, monday: bool, today: &str, chosen: Option<&str>, dim_past: bool) -> MonthPage {
    let days = calendar_days(month, monday);
    let keys: Vec<String> = days.iter().map(|&d| date_key(d)).collect();
    let weekdays = days[..7].iter().map(|&day| &short_weekday(day)[..1]).collect();
    let cells = days
        .iter()
        .zip(&keys)
        .map(|(&day, key)| ::ui::DayCell {
            key: key.clone().into(),
            label: note_model::calendar::parts(day).2.to_string().into(),
            outside: !month.contains(day),
            today: key == today,
            selected: chosen == Some(key.as_str()),
            dim: dim_past && key.as_str() < today,
            tooltip: Some(note_model::time::long_date(key).into()),
            ..Default::default()
        })
        .collect();
    MonthPage { weekdays, keys, cells }
}

/// The month holding `day`, or else `today`.
pub fn month_of(day: Option<&str>, today: &str) -> Month {
    Month::of(day.and_then(parse_day).or_else(|| parse_day(today)).unwrap_or_default())
}
