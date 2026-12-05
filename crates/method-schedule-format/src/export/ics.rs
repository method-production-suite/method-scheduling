//! Shoot days as an iCalendar file (RFC 5545, `.ics`): one event per dated shoot day,
//! from [`method_schedule_core::shoot_calendar::shoot_days`].
//!
//! - A day with a call time runs from the company call to the wrap. When the day shoots
//!   at a located place, its times are written in UTC from that place's offset on the
//!   date (decision 244), so a calendar anywhere shows the right moment; otherwise they
//!   are floating, the same clock reading in any zone.
//! - A day with no call time is an all-day event.
//! - Each event's `UID` is the schedule's key and the day's number, so importing a later
//!   export into the same calendar moves the days instead of adding them twice.
//!
//! Lines are folded and text escaped by `method-ical`. The output depends only on its
//! inputs: the stamp is the caller's clock.

use chrono::{Duration, NaiveDate, NaiveDateTime};
use method_ical::fold;
use method_ical::values::{
    at_midnight, escape_text, format_date, format_local, format_utc, to_timestamp,
};
use method_schedule_core::model::{BoardId, Error, Schedule, SubBoardId};
use method_schedule_core::plan::clock_text;
use method_schedule_core::shoot_calendar::{shoot_days, ShootDay};
use method_schedule_core::Date;

/// The product line every file carries.
pub const PRODID: &str = "-//Method Production Suite//Method Schedule//EN";

/// What goes in the calendar besides the days.
#[derive(Clone, Debug)]
pub struct CalendarInfo<'a> {
    /// The production's title: the calendar's name and each event's first words.
    pub title: &'a str,
    /// The sub-board's name, when the schedule has more than one.
    pub sub_board: Option<&'a str>,
    /// What keeps the events' `UID`s apart from other schedules' and boards': the same
    /// for each export of the same sub-board.
    pub key: &'a str,
    /// When the file was made: seconds since 1970-01-01T00:00:00Z.
    pub stamp: i64,
}

fn naive(d: Date) -> NaiveDate {
    let (y, m, day) = d.ymd();
    NaiveDate::from_ymd_opt(y, m, day).unwrap_or_default()
}

/// `minutes` after midnight on `d`, past 1440 into the next day.
fn wall(d: Date, minutes: i32) -> NaiveDateTime {
    at_midnight(naive(d)) + Duration::minutes(i64::from(minutes))
}

/// A UID part: letters, digits and `-` only.
fn uid_part(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn line(out: &mut String, name: &str, value: &str) {
    fold(out, &format!("{name}:{value}"));
}

fn text(out: &mut String, name: &str, value: &str) {
    line(out, name, &escape_text(value));
}

/// The start and end lines of a day.
fn times(out: &mut String, d: &ShootDay) {
    match (d.call, d.wrap) {
        (Some(call), Some(wrap)) => {
            let (start, end) = (
                wall(d.date, call as i32),
                wall(d.date, wrap.max(call as i32)),
            );
            match d.utc_offset {
                Some(off) => {
                    line(out, "DTSTART", &format_utc(to_timestamp(start, off)));
                    line(out, "DTEND", &format_utc(to_timestamp(end, off)));
                }
                None => {
                    line(out, "DTSTART", &format_local(start));
                    line(out, "DTEND", &format_local(end));
                }
            }
        }
        _ => {
            line(out, "DTSTART;VALUE=DATE", &format_date(naive(d.date)));
            line(
                out,
                "DTEND;VALUE=DATE",
                &format_date(naive(d.date.add_days(1))),
            );
        }
    }
}

/// The event's notes: call and wrap, the scenes and pages, the locations.
fn description(d: &ShootDay) -> String {
    let mut parts = Vec::new();
    if let (Some(call), Some(wrap)) = (d.call, d.wrap) {
        parts.push(format!(
            "Call {}, wrap {}",
            clock_text(call as i32),
            clock_text(wrap)
        ));
    }
    if !d.scenes.is_empty() {
        let label = if d.scenes.len() == 1 {
            "Scene"
        } else {
            "Scenes"
        };
        parts.push(format!(
            "{label} {} ({} pages)",
            d.scenes.join(", "),
            d.pages
        ));
    }
    if !d.locations.is_empty() {
        parts.push(format!("At {}", d.locations.join(", ")));
    }
    parts.join("\n")
}

/// The calendar file for `days`.
pub fn shoot_days_ics(info: &CalendarInfo<'_>, days: &[ShootDay]) -> String {
    let mut out = String::new();
    let name = match info.sub_board {
        Some(sb) if !sb.trim().is_empty() => format!("{} ({})", info.title.trim(), sb.trim()),
        _ => info.title.trim().to_string(),
    };
    line(&mut out, "BEGIN", "VCALENDAR");
    line(&mut out, "VERSION", "2.0");
    line(&mut out, "PRODID", PRODID);
    line(&mut out, "CALSCALE", "GREGORIAN");
    text(&mut out, "X-WR-CALNAME", &name);
    let stamp = format_utc(info.stamp);
    let total = days.len();
    for d in days {
        line(&mut out, "BEGIN", "VEVENT");
        line(
            &mut out,
            "UID",
            &format!("{}-day-{}@method-schedule", uid_part(info.key), d.day),
        );
        line(&mut out, "DTSTAMP", &stamp);
        times(&mut out, d);
        text(
            &mut out,
            "SUMMARY",
            &format!("{}: shoot day {} of {}", info.title.trim(), d.day, total),
        );
        let place = if d.address.is_empty() {
            d.locations.join(", ")
        } else {
            d.address.clone()
        };
        if !place.is_empty() {
            text(&mut out, "LOCATION", &place);
        }
        let notes = description(d);
        if !notes.is_empty() {
            text(&mut out, "DESCRIPTION", &notes);
        }
        line(&mut out, "TRANSP", "OPAQUE");
        line(&mut out, "END", "VEVENT");
    }
    line(&mut out, "END", "VCALENDAR");
    out
}

/// The calendar file of a sub-board's dated shoot days, stamped `stamp` (seconds since
/// 1970). The `UID`s key on the title and the board's and sub-board's ids; the sub-board's
/// name joins the calendar's when the schedule has more than one.
pub fn schedule_ics(
    s: &Schedule,
    board: BoardId,
    sub: SubBoardId,
    stamp: i64,
) -> Result<String, Error> {
    let days = shoot_days(s, board, sub)?;
    let several = s.boards.iter().map(|b| b.sub_boards.len()).sum::<usize>() > 1;
    let name = s
        .board(board)
        .and_then(|b| b.sub_boards.iter().find(|x| x.id == sub))
        .map(|x| x.name.clone())
        .unwrap_or_default();
    let key = format!("{}-{}-{}", s.title.trim(), board.0, sub.0);
    let info = CalendarInfo {
        title: &s.title,
        sub_board: several.then_some(name.as_str()),
        key: &key,
        stamp,
    };
    Ok(shoot_days_ics(&info, &days))
}

#[cfg(test)]
mod tests {
    use super::*;
    use method_ical::{ContentLine, Lines};
    use method_schedule_core::Eighths;

    fn day(n: u32, date: &str) -> ShootDay {
        ShootDay {
            day: n,
            date: date.parse().unwrap(),
            call: Some(7 * 60),
            wrap: Some(19 * 60),
            locations: vec!["Pier".into(), "Mill, upper".into()],
            address: String::new(),
            utc_offset: None,
            scenes: vec!["1".into(), "2A".into()],
            pages: Eighths::new(1, 5).unwrap(),
        }
    }

    fn info() -> CalendarInfo<'static> {
        CalendarInfo {
            title: "Field Station",
            sub_board: None,
            key: "abc 123",
            stamp: 1_796_000_000,
        }
    }

    fn values(ics: &str, name: &str) -> Vec<String> {
        Lines::new(ics)
            .filter_map(|l| ContentLine::parse(&l))
            .filter(|c| c.name.eq_ignore_ascii_case(name))
            .map(|c| c.value)
            .collect()
    }

    #[test]
    fn a_located_day_is_written_in_utc() {
        let mut d = day(1, "2027-04-12");
        d.utc_offset = Some(-420);
        let ics = shoot_days_ics(&info(), &[d]);
        assert_eq!(values(&ics, "DTSTART"), ["20270412T140000Z"]);
        assert_eq!(values(&ics, "DTEND"), ["20270413T020000Z"]);
    }

    #[test]
    fn an_unlocated_day_floats_and_a_wrap_past_midnight_ends_the_next_day() {
        let mut d = day(2, "2027-04-13");
        d.wrap = Some(25 * 60 + 30);
        let ics = shoot_days_ics(&info(), &[d]);
        assert_eq!(values(&ics, "DTSTART"), ["20270413T070000"]);
        assert_eq!(values(&ics, "DTEND"), ["20270414T013000"]);
    }

    #[test]
    fn a_day_without_a_call_is_all_day() {
        let mut d = day(3, "2027-04-30");
        d.call = None;
        d.wrap = None;
        let ics = shoot_days_ics(&info(), &[d]);
        assert!(ics.contains("DTSTART;VALUE=DATE:20270430\r\n"));
        assert!(ics.contains("DTEND;VALUE=DATE:20270501\r\n"));
        assert!(!values(&ics, "DESCRIPTION")[0].contains("Call"));
    }

    #[test]
    fn text_is_escaped_lines_folded_and_uids_stable() {
        let days = [day(1, "2027-04-12"), day(2, "2027-04-13")];
        let ics = shoot_days_ics(&info(), &days);
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
        assert!(ics.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(
            values(&ics, "UID"),
            [
                "abc-123-day-1@method-schedule",
                "abc-123-day-2@method-schedule"
            ]
        );
        assert_eq!(values(&ics, "LOCATION")[0], "Pier\\, Mill\\, upper");
        assert_eq!(
            values(&ics, "SUMMARY")[1],
            "Field Station: shoot day 2 of 2"
        );
        assert_eq!(values(&ics, "DTSTAMP"), ["20261130T005320Z"; 2]);
        // The same input gives the same bytes.
        assert_eq!(ics, shoot_days_ics(&info(), &days));
    }

    #[test]
    fn the_address_wins_over_the_location_names() {
        let mut d = day(1, "2027-04-12");
        d.address = "1 Harbor Way".into();
        let ics = shoot_days_ics(&info(), &[d]);
        assert_eq!(values(&ics, "LOCATION"), ["1 Harbor Way"]);
    }
}
