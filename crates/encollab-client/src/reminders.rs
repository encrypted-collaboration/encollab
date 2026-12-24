use chrono::{Datelike, Duration, Local, TimeZone, Timelike};

use crate::local_db::CalendarEventView;

pub const DEFAULT_REMINDER_MINUTES: i32 = 30;
pub const REMINDER_OFF: i32 = -1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueReminder {
    pub space_id: String,
    pub event_id: String,
    pub title: String,
    pub occurrence_start_ms: i64,
    pub occurrence_end_ms: i64,
    pub reminder_minutes: i32,
    pub fire_key: String,
}

pub fn normalize_reminder_minutes(minutes: i32) -> i32 {
    if minutes < 0 {
        REMINDER_OFF
    } else {
        minutes
    }
}

pub fn reminder_body(title: &str, reminder_minutes: i32, start_ms: i64, now_ms: i64) -> String {
    let when = Local
        .timestamp_millis_opt(start_ms)
        .single()
        .map(|d| d.format("%a %H:%M").to_string())
        .unwrap_or_default();
    if now_ms >= start_ms {
        format!("Reminder: \"{title}\" is starting now ({when})")
    } else if reminder_minutes <= 0 {
        format!("Reminder: \"{title}\" starts at {when}")
    } else {
        let mins = ((start_ms - now_ms) + 59_999) / 60_000;
        let unit = if mins == 1 { "minute" } else { "minutes" };
        format!("Reminder: \"{title}\" starts in {mins} {unit} ({when})")
    }
}

pub fn due_reminders(events: &[CalendarEventView], now_ms: i64) -> Vec<DueReminder> {
    let range_start = now_ms - 86_400_000;
    let range_end = now_ms + 3 * 86_400_000;
    let mut due = Vec::new();
    for event in events {
        let reminder_minutes = normalize_reminder_minutes(event.reminder_minutes);
        if reminder_minutes < 0 {
            continue;
        }
        for (start_ms, end_ms) in expand_occurrences(event, range_start, range_end) {
            let fire_at = start_ms - i64::from(reminder_minutes) * 60_000;
            if now_ms >= fire_at && now_ms < end_ms {
                due.push(DueReminder {
                    space_id: event.space_id.clone(),
                    event_id: event.event_id.clone(),
                    title: event.title.clone(),
                    occurrence_start_ms: start_ms,
                    occurrence_end_ms: end_ms,
                    reminder_minutes,
                    fire_key: format!(
                        "{}:{}:{}:{}",
                        event.space_id, event.event_id, start_ms, reminder_minutes
                    ),
                });
            }
        }
    }
    due
}

fn expand_occurrences(
    event: &CalendarEventView,
    range_start_ms: i64,
    range_end_ms: i64,
) -> Vec<(i64, i64)> {
    let dur = (event.end_ms - event.start_ms).max(0);
    let Some(rrule) = event.rrule.as_deref().filter(|r| !r.is_empty()) else {
        if event.end_ms >= range_start_ms && event.start_ms <= range_end_ms {
            return vec![(event.start_ms, event.end_ms)];
        }
        return Vec::new();
    };

    let mut cur = event.start_ms;
    if let Some(jumped) = jump_near_range(cur, rrule, range_start_ms) {
        cur = jumped;
    }
    let mut out = Vec::new();
    let mut safety = 0;
    while cur <= range_end_ms && safety < 400 {
        safety += 1;
        if cur + dur >= range_start_ms {
            out.push((cur, cur + dur));
        }
        let Some(next) = next_occurrence(cur, rrule) else {
            break;
        };
        if next <= cur {
            break;
        }
        cur = next;
    }
    out
}

fn jump_near_range(start_ms: i64, rrule: &str, range_start_ms: i64) -> Option<i64> {
    if start_ms >= range_start_ms {
        return None;
    }
    let start = Local.timestamp_millis_opt(start_ms).single()?;
    let range = Local.timestamp_millis_opt(range_start_ms).single()?;
    let mut cursor = start;
    match rrule {
        "FREQ=DAILY" => {
            let days = (range.date_naive() - start.date_naive()).num_days().max(0);
            cursor = cursor.checked_add_signed(Duration::days(days.saturating_sub(1)))?;
        }
        "FREQ=WEEKLY" => {
            let days = (range.date_naive() - start.date_naive()).num_days().max(0);
            let weeks = (days / 7).saturating_sub(1);
            cursor = cursor.checked_add_signed(Duration::weeks(weeks))?;
        }
        "FREQ=MONTHLY" => {
            let months = ((range.year() - start.year()) * 12 + range.month() as i32
                - start.month() as i32)
                .max(0)
                .saturating_sub(1);
            for _ in 0..months {
                cursor = add_months(cursor, 1)?;
            }
        }
        _ => return None,
    }
    Some(cursor.timestamp_millis())
}

fn next_occurrence(start_ms: i64, rrule: &str) -> Option<i64> {
    let cur = Local.timestamp_millis_opt(start_ms).single()?;
    let next = match rrule {
        "FREQ=DAILY" => cur.checked_add_signed(Duration::days(1))?,
        "FREQ=WEEKLY" => cur.checked_add_signed(Duration::weeks(1))?,
        "FREQ=MONTHLY" => add_months(cur, 1)?,
        _ => return None,
    };
    Some(next.timestamp_millis())
}

fn add_months(dt: chrono::DateTime<Local>, months: i32) -> Option<chrono::DateTime<Local>> {
    let mut month0 = dt.month0() as i32 + months;
    let mut year = dt.year() + month0.div_euclid(12);
    month0 = month0.rem_euclid(12);
    let month = (month0 + 1) as u32;
    let day = dt.day();
    Local
        .with_ymd_and_hms(year, month, day, dt.hour(), dt.minute(), dt.second())
        .single()
        .or_else(|| {
            // Match civil overflow loosely by clamping to the last valid day.
            for d in (1..day).rev() {
                if let Some(clamped) = Local
                    .with_ymd_and_hms(year, month, d, dt.hour(), dt.minute(), dt.second())
                    .single()
                {
                    return Some(clamped);
                }
            }
            year += 0;
            None
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use encollab_proto::RsvpStatus;

    fn event(start_ms: i64, rrule: Option<&str>, reminder_minutes: i32) -> CalendarEventView {
        CalendarEventView {
            space_id: "me".into(),
            event_id: "evt".into(),
            invite_uid: None,
            title: "Standup".into(),
            start_ms,
            end_ms: start_ms + 30 * 60_000,
            timezone: "UTC".into(),
            rrule: rrule.map(str::to_string),
            reminder_minutes,
            location: String::new(),
            description: String::new(),
            organizer_id: "org".into(),
            rsvps: Vec::<(String, RsvpStatus)>::new(),
        }
    }

    #[test]
    fn default_window_fires_thirty_minutes_before_start() {
        let start = 1_800_000_000_000;
        let ev = event(start, None, DEFAULT_REMINDER_MINUTES);
        assert!(due_reminders(&[ev.clone()], start - 31 * 60_000).is_empty());
        let due = due_reminders(&[ev.clone()], start - 30 * 60_000);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].occurrence_start_ms, start);
        assert!(due_reminders(&[ev], start + 31 * 60_000).is_empty());
    }

    #[test]
    fn disabled_reminder_never_fires() {
        let start = 1_800_000_000_000;
        let ev = event(start, None, REMINDER_OFF);
        assert!(due_reminders(&[ev], start - 5 * 60_000).is_empty());
    }

    #[test]
    fn recurring_daily_event_fires_for_each_occurrence() {
        let start = Local
            .with_ymd_and_hms(2026, 12, 20, 9, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let ev = event(start, Some("FREQ=DAILY"), 30);
        let day2 = Local
            .with_ymd_and_hms(2026, 12, 22, 8, 30, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let due = due_reminders(&[ev], day2);
        assert_eq!(due.len(), 1);
        let expected = Local
            .with_ymd_and_hms(2026, 12, 22, 9, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        assert_eq!(due[0].occurrence_start_ms, expected);
        assert_ne!(due[0].fire_key, format!("me:evt:{start}:30"));
    }
}
