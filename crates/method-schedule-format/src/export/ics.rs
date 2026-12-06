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
use method_schedule_core::model::{BoardId, ElementId, Error, Schedule, SubBoardId};
use method_schedule_core::plan::clock_text;
use method_schedule_core::shoot_calendar::{person_days, shoot_days, ShootDay};
use method_schedule_core::{Date, Eighths};

/// The product line every file carries.
pub const PRODID: &str = "-//Method Production Suite//Method Schedule//EN";

/// What goes in the calendar besides the days.
#[derive(Clone, Debug)]
pub struct CalendarInfo<'a> {
    /// The production's title: the calendar's name and each event's first words.
    pub title: &'a str,
    /// The sub-board's name, when the schedule has more than one.
    pub sub_board: Option<&'a str>,
    /// What keeps the events' `UID`s apart from other schedules': the same for each
    /// export of the same schedule. Letters, digits and `-` only.
    pub key: &'a str,
    /// When the file was made: seconds since 1970-01-01T00:00:00Z.
    pub stamp: i64,
    /// For one person's calendar (decision 231): their element's id and name.
    pub person: Option<(u32, &'a str)>,
    /// The key this schedule's events had before it had an id of its own (its title's hash
    /// and the board), when it has one now: an earlier export made then is still ours, so
    /// its days are cancelled and the new ones take their place (decision 252).
    pub earlier_key: Option<&'a str>,
}

impl CalendarInfo<'_> {
    /// What every `UID` of this calendar starts with: the schedule's key, then the
    /// person's element for a person's calendar. Kept apart so a company calendar and a
    /// person's never cancel each other's events.
    pub fn family(&self) -> String {
        Self::family_of(self.key, self.person)
    }

    fn family_of(key: &str, person: Option<(u32, &str)>) -> String {
        match person {
            Some((el, _)) => format!("{key}-p{el}-day"),
            None => format!("{key}-day"),
        }
    }

    /// Every family an earlier export of this calendar may have used.
    fn families(&self) -> Vec<String> {
        let mut out = vec![self.family()];
        if let Some(k) = self.earlier_key.filter(|k| *k != self.key) {
            out.push(Self::family_of(k, self.person));
        }
        out
    }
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
/// The seconds a `SEQUENCE` counts from: 2026-01-01T00:00:00Z.
const SEQUENCE_EPOCH: i64 = 1_767_225_600;

/// The `SEQUENCE` of every event in an export: whole minutes since [`SEQUENCE_EPOCH`], so
/// each later export outranks the one before and a calendar takes its times.
fn sequence(stamp: i64) -> i64 {
    (stamp - SEQUENCE_EPOCH).max(0) / 60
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
        let unit = if d.pages <= Eighths::new(1, 0).unwrap_or(d.pages) {
            "page"
        } else {
            "pages"
        };
        parts.push(format!(
            "{label} {} ({} {unit})",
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
    let mut name = match info.sub_board {
        Some(sb) if !sb.trim().is_empty() => format!("{} ({})", info.title.trim(), sb.trim()),
        _ => info.title.trim().to_string(),
    };
    if let Some((_, who)) = info.person {
        name = format!("{name}: {}", who.trim());
    }
    let family = info.family();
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
            &format!("{family}{}@method-schedule", d.key),
        );
        line(&mut out, "DTSTAMP", &stamp);
        line(&mut out, "SEQUENCE", &sequence(info.stamp).to_string());
        times(&mut out, d);
        let summary = match info.person {
            Some((_, who)) => format!("{}: {}, shoot day {}", info.title.trim(), who.trim(), d.day),
            None => format!("{}: shoot day {} of {}", info.title.trim(), d.day, total),
        };
        text(&mut out, "SUMMARY", &summary);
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

/// The most events of an earlier export a new one cancels.
pub const MAX_CANCELLED: usize = 10_000;

/// One event of an earlier export: its `UID` and the lines to cancel it with.
struct Earlier {
    uid: String,
    lines: Vec<String>,
}

/// The events of `text`, an earlier export: for each, its `UID` and its `DTSTART`,
/// `DTEND` and `SUMMARY` lines as written (unfolded). Anything else is skipped.
fn earlier_events(text: &str) -> Vec<Earlier> {
    let mut out = Vec::new();
    let mut cur: Option<Earlier> = None;
    for raw in method_ical::Lines::new(text) {
        let Some(c) = method_ical::ContentLine::parse(&raw) else {
            continue;
        };
        let name = c.name.to_ascii_uppercase();
        match (name.as_str(), &mut cur) {
            ("BEGIN", None) if c.value.eq_ignore_ascii_case("VEVENT") => {
                cur = Some(Earlier {
                    uid: String::new(),
                    lines: Vec::new(),
                });
            }
            ("END", Some(_)) if c.value.eq_ignore_ascii_case("VEVENT") => {
                if let Some(e) = cur.take().filter(|e| !e.uid.is_empty()) {
                    out.push(e);
                }
                if out.len() >= MAX_CANCELLED * 4 {
                    break;
                }
            }
            ("UID", Some(e)) => e.uid = c.value.clone(),
            ("DTSTART" | "DTEND" | "SUMMARY", Some(e)) => e.lines.push(raw.clone()),
            _ => {}
        }
    }
    out
}

/// `new`, a calendar file from [`shoot_days_ics`], with the events of `earlier` (the
/// export it replaces) that are this calendar's but are gone from `new` added back as
/// cancelled (decision 252): a day taken off the schedule, or a day a person no longer
/// works, leaves the calendars that imported it. Events of another calendar (another
/// schedule, the company's or another person's) are left alone.
pub fn with_cancellations(info: &CalendarInfo<'_>, new: &str, earlier: &str) -> String {
    let families = info.families();
    let ours = |uid: &str| {
        families.iter().any(|family| {
            uid.strip_prefix(family.as_str())
                .and_then(|rest| rest.strip_suffix("@method-schedule"))
                .is_some_and(|day| !day.is_empty() && day.bytes().all(|b| b.is_ascii_digit()))
        })
    };
    let kept: std::collections::HashSet<String> =
        earlier_events(new).into_iter().map(|e| e.uid).collect();
    let mut seen = std::collections::HashSet::new();
    let gone: Vec<Earlier> = earlier_events(earlier)
        .into_iter()
        .filter(|e| ours(&e.uid) && !kept.contains(&e.uid) && seen.insert(e.uid.clone()))
        .take(MAX_CANCELLED)
        .collect();
    if gone.is_empty() {
        return new.to_string();
    }
    let end = "END:VCALENDAR\r\n";
    let body = new.strip_suffix(end).unwrap_or(new);
    let mut out = body.to_string();
    let stamp = format_utc(info.stamp);
    for e in gone {
        line(&mut out, "BEGIN", "VEVENT");
        line(&mut out, "UID", &e.uid);
        line(&mut out, "DTSTAMP", &stamp);
        line(&mut out, "SEQUENCE", &sequence(info.stamp).to_string());
        for l in &e.lines {
            fold(&mut out, l);
        }
        line(&mut out, "STATUS", "CANCELLED");
        line(&mut out, "END", "VEVENT");
    }
    out.push_str(end);
    out
}

/// The part of each `UID` that keeps one schedule's events from another's: the schedule's
/// own id (decision 251) and the board's. A file saved before it had an id keeps the hash
/// of its whole title in its place, so its earlier exports still match until it is saved.
fn schedule_key(id: Option<&str>, title: &str, board: BoardId) -> String {
    match id {
        Some(id) => format!("{id}-{}", board.0),
        None => format!(
            "{}-{}",
            crate::exchange::fnv1a64(title.trim().as_bytes()),
            board.0
        ),
    }
}

/// The calendar file of a sub-board's dated shoot days, or of the days one person works
/// (`person`, decision 252), stamped `stamp` (seconds since 1970). The `UID`s key on the
/// schedule's id (or its title's hash), the board's id, the person's for theirs, and each
/// day break's id; the sub-board's name joins the calendar's when the schedule has more
/// than one. `earlier` is the export this one replaces, if any: its events gone from this
/// one come back cancelled ([`with_cancellations`]).
pub fn schedule_ics(
    s: &Schedule,
    board: BoardId,
    sub: SubBoardId,
    person: Option<ElementId>,
    stamp: i64,
    earlier: Option<&str>,
) -> Result<String, Error> {
    let (days, who) = match person {
        Some(el) => {
            let name = s
                .element(el)
                .map(|e| e.name.clone())
                .ok_or_else(|| Error::Broken(format!("there is no element {}", el.0)))?;
            (person_days(s, board, sub, el)?, Some((el.0, name)))
        }
        None => (shoot_days(s, board, sub)?, None),
    };
    let several = s.boards.iter().map(|b| b.sub_boards.len()).sum::<usize>() > 1;
    let name = s
        .board(board)
        .and_then(|b| b.sub_boards.iter().find(|x| x.id == sub))
        .map(|x| x.name.clone())
        .unwrap_or_default();
    let key = schedule_key(s.id.as_deref(), &s.title, board);
    let legacy = s.id.as_ref().map(|_| schedule_key(None, &s.title, board));
    let info = CalendarInfo {
        title: &s.title,
        sub_board: several.then_some(name.as_str()),
        key: &key,
        stamp,
        person: who.as_ref().map(|(el, n)| (*el, n.as_str())),
        earlier_key: legacy.as_deref(),
    };
    let text = shoot_days_ics(&info, &days);
    Ok(match earlier {
        Some(old) => with_cancellations(&info, &text, old),
        None => text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use method_ical::{ContentLine, Lines};

    fn day(n: u32, date: &str) -> ShootDay {
        ShootDay {
            day: n,
            key: 100 + n,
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
            key: "abc-123",
            stamp: 1_796_000_000,
            person: None,
            earlier_key: None,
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
                "abc-123-day101@method-schedule",
                "abc-123-day102@method-schedule"
            ]
        );
        // 1_796_000_000 is 479,573 whole minutes after 2026-01-01; a later export outranks it.
        assert_eq!(values(&ics, "SEQUENCE"), ["479573"; 2]);
        let later = shoot_days_ics(
            &CalendarInfo {
                stamp: 1_796_000_060,
                ..info()
            },
            &days,
        );
        assert_eq!(values(&later, "SEQUENCE"), ["479574"; 2]);
        assert!(values(&ics, "DESCRIPTION")[0].contains("(1 5/8 pages)"));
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
    fn titles_in_any_script_keep_their_own_keys() {
        let a = schedule_key(None, "Ночь", BoardId(1));
        let b = schedule_key(None, "День", BoardId(1));
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        assert_eq!(a, schedule_key(None, " Ночь ", BoardId(1)));
    }

    #[test]
    fn a_schedule_with_an_id_keys_on_it_whatever_its_title() {
        let id = "0123456789abcdef0123456789abcdef";
        let a = schedule_key(Some(id), "Field Station", BoardId(2));
        assert_eq!(a, format!("{id}-2"));
        assert_eq!(
            a,
            schedule_key(Some(id), "Field Station, renamed", BoardId(2))
        );
    }

    #[test]
    fn a_page_or_less_is_one_page() {
        for (pages, eighths, text) in [
            (1, 0, "(1 page)"),
            (0, 3, "(3/8 page)"),
            (2, 0, "(2 pages)"),
        ] {
            let mut d = day(1, "2027-04-12");
            d.pages = Eighths::new(pages, eighths).unwrap();
            let ics = shoot_days_ics(&info(), &[d]);
            assert!(values(&ics, "DESCRIPTION")[0].contains(text), "{text}");
        }
    }

    #[test]
    fn a_persons_calendar_has_their_name_and_its_own_uids() {
        let who = CalendarInfo {
            person: Some((7, "ANN")),
            ..info()
        };
        let ics = shoot_days_ics(&who, &[day(1, "2027-04-12")]);
        assert_eq!(values(&ics, "UID"), ["abc-123-p7-day101@method-schedule"]);
        assert_eq!(
            values(&ics, "SUMMARY"),
            ["Field Station: ANN\\, shoot day 1"]
        );
        assert_eq!(values(&ics, "X-WR-CALNAME"), ["Field Station: ANN"]);
    }

    #[test]
    fn days_gone_since_the_earlier_export_come_back_cancelled() {
        let earlier = shoot_days_ics(&info(), &[day(1, "2027-04-12"), day(2, "2027-04-13")]);
        let later = CalendarInfo {
            stamp: 1_796_000_600,
            ..info()
        };
        let new = shoot_days_ics(&later, &[day(2, "2027-04-14")]);
        let out = with_cancellations(&later, &new, &earlier);
        assert!(out.ends_with("END:VCALENDAR\r\n"));
        assert_eq!(
            values(&out, "UID"),
            [
                "abc-123-day102@method-schedule",
                "abc-123-day101@method-schedule"
            ]
        );
        assert_eq!(values(&out, "STATUS"), ["CANCELLED"]);
        // The cancelled day keeps its times and outranks the earlier export.
        assert_eq!(values(&out, "DTSTART")[1], "20270412T070000");
        assert_eq!(values(&out, "SEQUENCE"), ["479583"; 2]);
        // Exporting again over that file cancels nothing new and nothing twice.
        let again = with_cancellations(&later, &new, &out);
        assert_eq!(values(&again, "STATUS"), ["CANCELLED"]);
        // Nothing gone: the new file as it is.
        assert_eq!(with_cancellations(&later, &new, &new), new);
    }

    #[test]
    fn days_exported_before_the_schedule_had_an_id_are_replaced() {
        let before = CalendarInfo {
            key: "titlehash-1",
            ..info()
        };
        let earlier = shoot_days_ics(&before, &[day(1, "2027-04-12")]);
        let now = CalendarInfo {
            key: "0123456789abcdef0123456789abcdef-1",
            earlier_key: Some("titlehash-1"),
            ..info()
        };
        let new = shoot_days_ics(&now, &[day(1, "2027-04-12")]);
        let out = with_cancellations(&now, &new, &earlier);
        assert_eq!(
            values(&out, "UID"),
            [
                "0123456789abcdef0123456789abcdef-1-day101@method-schedule",
                "titlehash-1-day101@method-schedule"
            ]
        );
        assert_eq!(values(&out, "STATUS"), ["CANCELLED"]);
    }

    #[test]
    fn another_calendars_events_are_never_cancelled() {
        let company = shoot_days_ics(&info(), &[day(1, "2027-04-12")]);
        let ann = CalendarInfo {
            person: Some((7, "ANN")),
            ..info()
        };
        let other = CalendarInfo {
            key: "zzz-9",
            ..info()
        };
        let empty_ann = shoot_days_ics(&ann, &[]);
        assert_eq!(with_cancellations(&ann, &empty_ann, &company), empty_ann);
        let empty_other = shoot_days_ics(&other, &[]);
        assert_eq!(
            with_cancellations(&other, &empty_other, &company),
            empty_other
        );
        // Text that isn't a calendar cancels nothing.
        assert_eq!(
            with_cancellations(&ann, &empty_ann, "not a calendar\u{0}"),
            empty_ann
        );
    }

    #[test]
    fn the_address_wins_over_the_location_names() {
        let mut d = day(1, "2027-04-12");
        d.address = "1 Harbor Way".into();
        let ics = shoot_days_ics(&info(), &[d]);
        assert_eq!(values(&ics, "LOCATION"), ["1 Harbor Way"]);
    }
}
