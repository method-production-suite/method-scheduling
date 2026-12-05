//! The shoot days of a sub-board as calendar entries (ROADMAP M5, the calendar export):
//! each dated day with its company call and wrap, where it shoots and the clock there.
//! Data only: the `.ics` file is written elsewhere, from these entries.
//!
//! A day's times are local to where it shoots. When one of the day's locations is on the
//! map (decision 193), its UTC offset on that date comes with the day (decision 244), so
//! a calendar in another time zone shows the call at the right moment. Without one the
//! times are floating: the same clock reading wherever the calendar is.

use crate::model::{same_name, BoardId, Error, Schedule, SubBoardId};
use crate::timeline::{timelines, EntryKind};
use crate::{Date, Eighths};

/// One shoot day on the calendar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShootDay {
    /// The shoot day's number on the sub-board, from 1.
    pub day: u32,
    /// The id of the day break that closes the day: it stays with the day when days are
    /// moved, renumbered or redated, so it keys the calendar event.
    pub key: u32,
    pub date: Date,
    /// The company call, minutes after midnight; `None` for a day with no call time,
    /// which goes on the calendar as an all-day entry.
    pub call: Option<u32>,
    /// With a call: the wrap, minutes after midnight (1440 or more is the next day).
    pub wrap: Option<i32>,
    /// The day's locations in shooting order, each once.
    pub locations: Vec<String>,
    /// The first located place's address (decision 245), when it has one.
    pub address: String,
    /// Minutes ahead of UTC on the date, from the first of the day's locations that is on
    /// the map; `None` when none is.
    pub utc_offset: Option<i32>,
    /// The day's scene numbers in shooting order.
    pub scenes: Vec<String>,
    pub pages: Eighths,
}

/// The dated shoot days of a sub-board, in order. Days with no date (the sub-board has no
/// start date) are left out: a calendar has nowhere to put them.
pub fn shoot_days(s: &Schedule, board: BoardId, sub: SubBoardId) -> Result<Vec<ShootDay>, Error> {
    let sheets = s.sheet_index();
    let mut out = Vec::new();
    for t in timelines(s, board, sub)? {
        let Some(date) = t.date else { continue };
        let mut locations: Vec<String> = Vec::new();
        let mut scenes = Vec::new();
        let mut pages = Eighths::ZERO;
        for e in &t.entries {
            let EntryKind::Scene(id) = &e.kind else {
                continue;
            };
            let Some(h) = sheets.get(id) else { continue };
            let number = if h.scenes.trim().is_empty() {
                crate::timeline::scene_name(h)
            } else {
                h.scenes.trim().to_string()
            };
            // A scene spanning days is listed on each, its pages counted once (decision 76).
            if !e.later {
                pages += h.pages;
            }
            scenes.push(number);
            let place = h.location.trim();
            if !place.is_empty() && !locations.iter().any(|l| same_name(l, place)) {
                locations.push(place.to_string());
            }
        }
        let utc_offset = locations
            .iter()
            .find_map(|l| s.plan.location(l))
            .map(|g| g.offset_on(date));
        let address = locations
            .iter()
            .filter_map(|l| s.plan.location_guide(l))
            .map(|g| g.address.trim())
            .find(|a| !a.is_empty())
            .unwrap_or_default()
            .to_string();
        out.push(ShootDay {
            day: t.number,
            key: t.day.0,
            date,
            call: t.call,
            wrap: t.call.map(|_| t.wrap),
            locations,
            address,
            utc_offset,
            scenes,
            pages,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{GeoLocation, LocationGuide, OffsetPeriod};
    use crate::timeline::tests::la;

    #[test]
    fn each_dated_day_has_its_call_wrap_and_scenes() {
        let (s, b, sb) = la();
        let days = shoot_days(&s, b, sb).unwrap();
        let t = timelines(&s, b, sb).unwrap();
        assert_eq!(days.len(), t.len());
        assert_eq!(days[0].day, 1);
        assert_eq!(days[0].date, "2024-06-20".parse().unwrap());
        assert_eq!(days[0].call, Some(7 * 60));
        assert_eq!(days[0].wrap, Some(t[0].wrap));
        assert_eq!(days[1].call, Some(6 * 60));
        // Each day is keyed by the day break that closes it, not by its number or date.
        for (d, t) in days.iter().zip(&t) {
            assert_eq!(d.key, t.day.0);
        }
        let all: Vec<&String> = days.iter().flat_map(|d| &d.scenes).collect();
        assert!(all.iter().any(|x| x.as_str() == "1"));
        assert!(all.iter().any(|x| x.as_str() == "4"));
    }

    #[test]
    fn the_offset_is_the_located_place_on_that_date() {
        let (mut s, b, sb) = la();
        let days = shoot_days(&s, b, sb).unwrap();
        let pier = days
            .iter()
            .find(|d| d.locations.iter().any(|l| l == "Pier"))
            .expect("a day at the pier");
        assert_eq!(pier.utc_offset, Some(-420));
        let stage_only = days
            .iter()
            .find(|d| d.locations.iter().all(|l| l == "Stage 5"))
            .expect("a day on the stage alone");
        assert_eq!(stage_only.utc_offset, None);
        // A typed period wins on its dates (decision 244).
        let date = pier.date;
        s.plan
            .set_location(GeoLocation {
                name: "pier".into(),
                latitude: 34_052_200,
                longitude: -118_243_700,
                utc_offset: -420,
                daylight_saving: None,
                periods: vec![OffsetPeriod {
                    from: date,
                    to: date,
                    offset: -480,
                }],
            })
            .unwrap();
        s.plan
            .set_location_guide(LocationGuide {
                name: "PIER".into(),
                address: "1 Harbor Way".into(),
                ..Default::default()
            })
            .unwrap();
        let again = shoot_days(&s, b, sb).unwrap();
        let pier = again.iter().find(|d| d.date == date).unwrap();
        assert_eq!(pier.utc_offset, Some(-480));
        assert_eq!(pier.address, "1 Harbor Way");
    }

    #[test]
    fn a_sub_board_without_a_start_date_has_no_calendar_days() {
        let (mut s, b, sb) = la();
        s.set_start(b, sb, None).unwrap();
        assert!(shoot_days(&s, b, sb).unwrap().is_empty());
    }

    #[test]
    fn locations_are_listed_once_whatever_their_case() {
        let (mut s, b, sb) = la();
        for h in s.sheets.iter_mut() {
            if h.location == "Stage 5" {
                h.location = "STAGE 5".into();
                break;
            }
        }
        for d in shoot_days(&s, b, sb).unwrap() {
            let mut seen: Vec<String> = Vec::new();
            for l in &d.locations {
                assert!(
                    !seen.iter().any(|x| same_name(x, l)),
                    "{l} twice on day {}",
                    d.day
                );
                seen.push(l.clone());
            }
        }
    }
}
