//! The Plan menu: the features beyond the reference app (decisions.md, IMP-04 and BYD-01
//! to BYD-09). The engine does the work (`method_schedule_core::{plan, revise, timeline,
//! solar, rest, drift, optimize, callsheet}`); this reads what the page typed, turns the
//! results into what ui/js/plan.js draws, and makes every change one undo step through
//! `Session::edit`.
//!
//! Security: script and save paths come only from native dialogs shown here. A picked
//! revision is kept here by token until it is applied or replaced; the page never names
//! a file. Typed values (times, degrees, offsets, hours) are read strictly in Rust.

use crate::view::sub_ref;
use method_schedule_core::callsheet::call_sheet;
use method_schedule_core::drift::{drift, WorkDay};
use method_schedule_core::fountain::ImportedScript;
use method_schedule_core::model::{BoardId, CategoryId, ElementId, StripId, SubBoardId};
use method_schedule_core::optimize::{apply as apply_order_to, suggest, Score};
use method_schedule_core::plan::{
    self as p, clock_text, crew_offset_text, crew_offset_words, degrees_text, hours_text,
    offset_periods_text, offset_text, parse_clock, parse_crew_offset, parse_daylight_saving,
    parse_degrees, parse_hours, parse_offset, parse_offset_periods, GeoLocation,
};
use method_schedule_core::rest::rest_report;
use method_schedule_core::revise::{revise, revision_text};
use method_schedule_core::solar::Sun;
use method_schedule_core::timeline::{
    past_wrap_in, push_past_wrap as push_strips, scene_name, timelines, EntryKind,
};
use method_schedule_core::Schedule;
use serde::Serialize;

pub fn ids(s: &Schedule, sub: u32) -> Result<(BoardId, SubBoardId), String> {
    let (b, sb) = sub_ref(s, sub)?;
    Ok((b.id, sb.id))
}

pub fn upper(e: impl ToString) -> String {
    let t = e.to_string();
    let mut c = t.chars();
    match c.next() {
        Some(f) => {
            let mut out: String = f.to_uppercase().chain(c).collect();
            if !out.ends_with('.') {
                out.push('.');
            }
            out
        }
        None => String::new(),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RevisionDto {
    pub token: u64,
    pub file: String,
    pub matched: usize,
    pub changed: usize,
    pub added: usize,
    pub omitted: usize,
    /// The report, one line each.
    pub lines: Vec<String>,
}

/// What a revision would do to `s`, worked out on a copy.
pub fn revision_preview(
    s: &Schedule,
    script: &ImportedScript,
    tags: bool,
) -> Result<(usize, usize, usize, usize, Vec<String>), String> {
    let mut copy = s.clone();
    let cast = copy.cast_or_add();
    let r = revise(&mut copy, script, cast, tags, crate::clock::today()).map_err(upper)?;
    let lines = revision_text(&copy, &r)
        .lines()
        .map(str::to_string)
        .collect();
    Ok((
        r.matched.len(),
        r.changed().count(),
        r.added.len(),
        r.omitted.len(),
        lines,
    ))
}

// ---------------------------------------------------------------------------
// The timeline and call times

#[derive(Clone, Debug, Serialize)]
pub struct EntryDto {
    pub strip: u32,
    pub kind: &'static str,
    pub text: String,
    pub start: String,
    pub end: String,
    pub untimed: bool,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DayDto {
    pub number: u32,
    pub date: Option<String>,
    /// The day break that closes the day: call times are kept by it.
    pub day: u32,
    pub call: String,
    pub wrap: String,
    pub length: String,
    pub sun: String,
    pub entries: Vec<EntryDto>,
    pub warnings: Vec<String>,
    /// What runs past the wrap, in words (decision 192); empty when nothing does.
    pub past_wrap: String,
    /// The strips that would move to the next day, as `push_past_wrap` wants them back;
    /// empty when nothing runs past or this is the last day.
    pub push: Vec<u32>,
    /// The day they would move to.
    pub next: Option<u32>,
    /// Who works the day (cast, and any category with a turnaround), with their own call
    /// and wrap where they have one (decision 231).
    pub people: Vec<PersonDto>,
    /// The crew calls on the day (decision 243), as the call sheet lists them.
    pub crew: Vec<DayCrewDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DayCrewDto {
    pub department: String,
    /// This day's own offset as typed back (`-1:30`), or `off` when it isn't called that
    /// day (decision 248); empty when it follows every day's.
    pub this_day: String,
    /// The every-day offset (`-1:30`); empty for a department called this day alone.
    pub every_day: String,
    /// The day's call for the department; empty without a call time.
    pub call: String,
}

fn day_crew(s: &Schedule, t: &method_schedule_core::timeline::DayTimeline) -> Vec<DayCrewDto> {
    let off = s.plan.crew_off(t.day).into_iter().map(|name| DayCrewDto {
        department: name.to_string(),
        this_day: "off".to_string(),
        every_day: s
            .plan
            .crew_call(name)
            .map_or(String::new(), |c| crew_offset_text(c.offset)),
        call: String::new(),
    });
    let on: Vec<DayCrewDto> = s
        .plan
        .crew_on(t.day)
        .into_iter()
        .map(|x| DayCrewDto {
            this_day: if x.this_day {
                crew_offset_text(x.offset)
            } else {
                String::new()
            },
            every_day: s
                .plan
                .crew_call(&x.department)
                .map_or(String::new(), |c| crew_offset_text(c.offset)),
            call: t
                .call
                .map_or(String::new(), |c| t.time_text(c as i32 + x.offset)),
            department: x.department,
        })
        .collect();
    on.into_iter().chain(off).collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct PersonDto {
    pub element: u32,
    pub name: String,
    /// Their own call and wrap as clock times; empty when they keep the company's.
    pub call: String,
    pub wrap: String,
}

/// The day's people in scene order: cast and any element whose category has a turnaround,
/// then anyone with a call of their own whose scenes have since moved.
fn people(s: &Schedule, t: &method_schedule_core::timeline::DayTimeline) -> Vec<PersonDto> {
    let cast = s.cast();
    let mut els: Vec<ElementId> = Vec::new();
    for e in &t.entries {
        let EntryKind::Scene(id) = e.kind else {
            continue;
        };
        for el in s.sheet(id).map_or(&[][..], |h| &h.elements[..]) {
            let shown = s.element(*el).is_some_and(|x| {
                Some(x.category) == cast || s.plan.turnaround(x.category).is_some()
            });
            if shown && !els.contains(el) {
                els.push(*el);
            }
        }
    }
    for x in s.plan.person_calls.iter().filter(|x| x.day == t.day) {
        if !els.contains(&x.element) {
            els.push(x.element);
        }
    }
    els.into_iter()
        .filter_map(|el| {
            let name = s.element(el)?.name.clone();
            let own = s.plan.person_call(t.day, el);
            Some(PersonDto {
                element: el.0,
                name,
                call: own
                    .and_then(|x| x.call)
                    .map_or(String::new(), |c| clock_text(c as i32)),
                wrap: own
                    .and_then(|x| x.wrap)
                    .map_or(String::new(), |w| t.time_text(w as i32)),
            })
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct TimelineDto {
    pub sub_board: u32,
    pub sub_board_name: String,
    pub long_day: String,
    pub days: Vec<DayDto>,
    /// The day holding the strip asked about (its index in `days`), else 0.
    pub focus: usize,
}

fn sun_text(sun: Option<&method_schedule_core::timeline::DaySun>) -> String {
    match sun {
        None => String::new(),
        Some(x) => match x.sun {
            Sun::Times { rise, set } => format!(
                "Sunrise {}, sunset {} at {}",
                clock_text(rise),
                clock_text(set),
                x.location
            ),
            Sun::AlwaysUp => format!("The sun stays up at {}", x.location),
            Sun::AlwaysDown => format!("The sun does not rise at {}", x.location),
        },
    }
}

pub fn timeline_view(s: &Schedule, sub: u32, strip: Option<u32>) -> Result<TimelineDto, String> {
    let (b, sb) = ids(s, sub)?;
    let name = sub_ref(s, sub)?.1.name.clone();
    let mut focus = 0;
    let mut days = Vec::new();
    let all = timelines(s, b, sb).map_err(upper)?;
    for (i, t) in all.iter().enumerate() {
        if strip.is_some_and(|x| t.day.0 == x || t.entries.iter().any(|e| e.strip.0 == x)) {
            focus = i;
        }
        let past = past_wrap_in(s, b, sb, &all, t.number).map_err(upper)?;
        let push = if past.next.is_some() {
            past.strips.iter().map(|x| x.0).collect()
        } else {
            Vec::new()
        };
        days.push(DayDto {
            number: t.number,
            date: t.date.map(|d| d.to_string()),
            day: t.day.0,
            call: t.call.map_or(String::new(), |c| clock_text(c as i32)),
            wrap: if t.call.is_some() {
                t.time_text(t.wrap)
            } else {
                String::new()
            },
            length: hours_text(t.length),
            sun: sun_text(t.sun.as_ref()),
            entries: t
                .entries
                .iter()
                .map(|e| {
                    let (kind, text) = match &e.kind {
                        EntryKind::Scene(id) => (
                            "scene",
                            s.sheet(*id).map_or(String::new(), |h| {
                                format!(
                                    "{} {} {} {}",
                                    scene_name(h),
                                    h.int_ext,
                                    h.set,
                                    h.time_of_day
                                )
                            }),
                        ),
                        EntryKind::Banner(text) => ("banner", text.clone()),
                    };
                    EntryDto {
                        strip: e.strip.0,
                        kind,
                        text,
                        start: t.time_text(e.start),
                        end: t.time_text(e.end),
                        untimed: e.untimed,
                        warnings: e.warnings.clone(),
                    }
                })
                .collect(),
            warnings: t.warnings.clone(),
            past_wrap: if past.strips.is_empty() {
                String::new()
            } else {
                past.text()
            },
            push,
            next: past.next,
            people: people(s, t),
            crew: day_crew(s, t),
        });
    }
    Ok(TimelineDto {
        sub_board: sub,
        sub_board_name: name,
        long_day: hours_text(s.plan.long_day()),
        days,
        focus,
    })
}

/// Moves what runs past shoot day `day`'s wrap to the start of the next day (decision
/// 192), refused when it is no longer the `strips` previewed. Returns how many moved.
pub fn push_past(s: &mut Schedule, sub: u32, day: u32, strips: &[u32]) -> Result<usize, String> {
    let (b, sb) = ids(s, sub)?;
    let seen: Vec<StripId> = strips.iter().copied().map(StripId).collect();
    push_strips(s, b, sb, day, &seen).map_err(upper)
}

/// Sets the call time of the day closed by `day` (a day break), or clears it when empty.
pub fn set_call(s: &mut Schedule, day: u32, call: &str) -> Result<(), String> {
    let call = call.trim();
    let minutes = if call.is_empty() {
        None
    } else {
        Some(parse_clock(call).map_err(upper)?)
    };
    p::set_call_time(s, StripId(day), minutes).map_err(upper)
}

/// Sets `element`'s own call and wrap on the day `day` closes (decision 231), as typed;
/// empty keeps the company's. A wrap at or before the call is read as after midnight.
pub fn set_own_call(
    s: &mut Schedule,
    day: u32,
    element: u32,
    call: &str,
    wrap: &str,
) -> Result<(), String> {
    let clock = |x: &str| {
        let x = x.trim();
        if x.is_empty() {
            Ok(None)
        } else {
            parse_clock(x).map(Some).map_err(upper)
        }
    };
    let call = clock(call)?;
    let day = StripId(day);
    let wrap = clock(wrap)?.map(|w| match call.or(s.plan.call_time(day)) {
        Some(c) if w <= c => w + 24 * 60,
        _ => w,
    });
    p::set_person_call(s, day, ElementId(element), call, wrap).map_err(upper)
}

/// Sets `department`'s call on the day `day` closes only (decision 243), from its typed
/// offset; `off` leaves it out of the day (decision 248); empty follows the every-day call
/// again.
pub fn set_day_crew(
    s: &mut Schedule,
    day: u32,
    department: &str,
    value: &str,
) -> Result<(), String> {
    let v = value.trim();
    if v.eq_ignore_ascii_case("off") {
        return p::set_day_crew_off(s, StripId(day), department).map_err(upper);
    }
    let m = if v.is_empty() {
        None
    } else {
        Some(parse_crew_offset(v).map_err(upper)?)
    };
    p::set_day_crew_call(s, StripId(day), department, m).map_err(upper)
}

/// Records what was shot of `sheet` on the day `day` closes (M5): `eighths` as typed
/// (`3/8`, `1 2/8`; empty for none) and whether that day finished it.
pub fn set_scene_shot(
    s: &mut Schedule,
    sheet: u32,
    day: u32,
    eighths: &str,
    complete: bool,
) -> Result<(), String> {
    let e = eighths.trim();
    let e = if e.is_empty() {
        method_schedule_core::Eighths::ZERO
    } else {
        e.parse::<method_schedule_core::Eighths>()
            .map_err(|_| format!("{e:?} isn't a page length, such as 3/8 or 1 2/8."))?
    };
    p::record_shot(
        s,
        method_schedule_core::model::SheetId(sheet),
        StripId(day),
        e,
        complete,
    )
    .map_err(upper)
}

/// The long day limit as typed (`12`, `10:30`); empty for the default.
pub fn set_long(s: &mut Schedule, value: &str) -> Result<(), String> {
    let v = value.trim();
    let m = if v.is_empty() {
        None
    } else {
        Some(parse_hours(v).map_err(upper)?)
    };
    p::set_long_day(s, m).map_err(upper)
}

// ---------------------------------------------------------------------------
// Locations

/// A merged script draft as the Script Drafts dialog lists it (decision 233).
#[derive(Clone, Debug, Serialize)]
pub struct DraftDto {
    pub color: String,
    /// `YYYY-MM-DD`, or empty when not known.
    pub date: String,
    /// The scenes as people know them (`Scene 12, INT. BOAT`), in draft order.
    pub changed: Vec<String>,
    pub added: Vec<String>,
    pub omitted: Vec<String>,
}

/// Every draft, oldest first.
pub fn drafts_view(s: &Schedule) -> Vec<DraftDto> {
    let names = |v: &[method_schedule_core::model::SheetId]| {
        v.iter()
            .filter_map(|id| s.sheet(*id))
            .map(method_schedule_core::model::Sheet::title)
            .collect()
    };
    s.plan
        .drafts
        .iter()
        .map(|d| DraftDto {
            color: d.color.clone(),
            date: d.date.map_or(String::new(), |x| x.to_string()),
            changed: names(&d.changed),
            added: names(&d.added),
            omitted: names(&d.omitted),
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct LocationDto {
    pub name: String,
    pub sheets: usize,
    pub latitude: String,
    pub longitude: String,
    pub utc_offset: String,
    /// The daylight saving rule's name (`us_canada`, `eu`, `australia`, `new_zealand`, `israel`, `egypt`, `chile`), empty for
    /// none (decisions 193 and 230).
    pub daylight_saving: String,
    /// Dates with a UTC offset of their own as typed back (`2027-02-07 to 2027-03-14
    /// +00:00; ...`), empty for none (decision 244).
    pub offsets: String,
    /// How to get there (decision 245); the map is its stored path, empty for none.
    pub address: String,
    pub directions: String,
    pub map: String,
}

pub fn locations_view(s: &Schedule) -> Vec<LocationDto> {
    let mut names: Vec<String> = Vec::new();
    for h in &s.sheets {
        let n = h.location.trim();
        if !n.is_empty() && !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
            names.push(n.to_string());
        }
    }
    for g in &s.plan.locations {
        if !names.iter().any(|x| x.eq_ignore_ascii_case(&g.name)) {
            names.push(g.name.clone());
        }
    }
    for g in &s.plan.location_guides {
        if !names.iter().any(|x| x.eq_ignore_ascii_case(&g.name)) {
            names.push(g.name.clone());
        }
    }
    names
        .into_iter()
        .map(|n| {
            let g = s.plan.location(&n);
            let guide = s.plan.location_guide(&n);
            LocationDto {
                address: guide.map_or(String::new(), |x| x.address.clone()),
                directions: guide.map_or(String::new(), |x| x.directions.clone()),
                map: guide.and_then(|x| x.map.clone()).unwrap_or_default(),
                sheets: s
                    .sheets
                    .iter()
                    .filter(|h| h.location.trim().eq_ignore_ascii_case(&n))
                    .count(),
                latitude: g.map_or(String::new(), |g| degrees_text(g.latitude)),
                longitude: g.map_or(String::new(), |g| degrees_text(g.longitude)),
                utc_offset: g.map_or(String::new(), |g| offset_text(g.utc_offset)),
                daylight_saving: g
                    .and_then(|g| g.daylight_saving)
                    .map_or(String::new(), |r| r.name().to_string()),
                offsets: g.map_or(String::new(), |g| offset_periods_text(&g.periods)),
                name: n,
            }
        })
        .collect()
}

/// A location's address and directions as typed; its map stays (decision 245). All empty
/// takes the guide off.
pub fn set_guide_text(
    s: &mut Schedule,
    name: &str,
    address: &str,
    directions: &str,
) -> Result<(), String> {
    let map = s.plan.location_guide(name).and_then(|g| g.map.clone());
    s.plan
        .set_location_guide(p::LocationGuide {
            name: name.to_string(),
            address: address.to_string(),
            directions: directions.to_string(),
            map,
        })
        .map_err(upper)
}

/// Gives a location a map picture, by its stored path, or takes it off; the file itself is
/// never touched. Its address and directions stay.
pub fn set_guide_map(s: &mut Schedule, name: &str, map: Option<String>) -> Result<(), String> {
    if map
        .as_deref()
        .is_some_and(|m| crate::elements::image_type(std::path::Path::new(m)).is_none())
    {
        return Err("Choose a PNG, JPEG, GIF, WebP, TIFF, HEIC or BMP image.".to_string());
    }
    let g = s.plan.location_guide(name);
    let (address, directions) = g.map_or((String::new(), String::new()), |g| {
        (g.address.clone(), g.directions.clone())
    });
    s.plan
        .set_location_guide(p::LocationGuide {
            name: name.to_string(),
            address,
            directions,
            map,
        })
        .map_err(upper)
}

/// Places `name` on the map from typed degrees and offset and a daylight saving rule
/// (`us_canada`, `eu`, `australia`, `new_zealand`, `israel`, `egypt`, `chile`, empty for none); both degrees empty takes it off. An empty offset
/// is the longitude's hour.
pub fn place_location(
    s: &mut Schedule,
    name: &str,
    latitude: &str,
    longitude: &str,
    utc_offset: &str,
    daylight_saving: &str,
) -> Result<(), String> {
    place_location_with(
        s,
        name,
        latitude,
        longitude,
        utc_offset,
        daylight_saving,
        None,
    )
}

/// [`place_location`] with the location's dates of their own offset as typed (decision
/// 244: `2027-02-07 to 2027-03-14 +00:00; ...`, empty for none); `None` keeps them.
pub fn place_location_with(
    s: &mut Schedule,
    name: &str,
    latitude: &str,
    longitude: &str,
    utc_offset: &str,
    daylight_saving: &str,
    offsets: Option<&str>,
) -> Result<(), String> {
    if latitude.trim().is_empty() && longitude.trim().is_empty() {
        s.plan.remove_location(name);
        return Ok(());
    }
    if latitude.trim().is_empty() || longitude.trim().is_empty() {
        return Err("Type both a latitude and a longitude, or neither.".to_string());
    }
    let lat = parse_degrees(latitude, 90).map_err(upper)?;
    let lon = parse_degrees(longitude, 180).map_err(upper)?;
    let offset = if utc_offset.trim().is_empty() {
        ((i64::from(lon) * 60 / 15 / 1_000_000) as i32 / 60) * 60
    } else {
        parse_offset(utc_offset).map_err(upper)?
    };
    let daylight_saving = parse_daylight_saving(daylight_saving).map_err(upper)?;
    let periods = match offsets {
        Some(t) => parse_offset_periods(t).map_err(upper)?,
        None => s
            .plan
            .location(name)
            .map_or_else(Vec::new, |l| l.periods.clone()),
    };
    s.plan
        .set_location(GeoLocation {
            name: name.to_string(),
            latitude: lat,
            longitude: lon,
            utc_offset: offset,
            daylight_saving,
            periods,
        })
        .map_err(upper)
}

// ---------------------------------------------------------------------------
// Turnarounds and rest

#[derive(Clone, Debug, Serialize)]
pub struct TurnaroundDto {
    pub category: u32,
    pub name: String,
    pub minimum: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RestDto {
    pub turnarounds: Vec<TurnaroundDto>,
    pub short: Vec<String>,
    pub unchecked: usize,
}

pub fn rest_view(s: &Schedule, board: u32) -> Result<RestDto, String> {
    let b = crate::view::board_ref(s, board)?.id;
    let r = rest_report(s, b).map_err(upper)?;
    Ok(RestDto {
        turnarounds: s
            .categories
            .iter()
            .map(|c| TurnaroundDto {
                category: c.id.0,
                name: c.name.clone(),
                minimum: s.plan.turnaround(c.id).map_or(String::new(), hours_text),
            })
            .collect(),
        short: r.short.into_iter().map(|x| x.text).collect(),
        unchecked: r.unchecked,
    })
}

pub fn set_minimum(s: &mut Schedule, category: u32, value: &str) -> Result<(), String> {
    let v = value.trim();
    let m = if v.is_empty() {
        None
    } else {
        Some(parse_hours(v).map_err(upper)?)
    };
    p::set_turnaround(s, CategoryId(category), m).map_err(upper)
}

// ---------------------------------------------------------------------------
// Crew calls (decision 242)

#[derive(Clone, Debug, Serialize)]
pub struct CrewDto {
    pub department: String,
    /// As typed back: `-1:30`, `0:00`, `+0:15`.
    pub offset: String,
    /// In words: `1:30 before the call`.
    pub words: String,
}

pub fn crew_view(s: &Schedule) -> Vec<CrewDto> {
    s.plan
        .crew_calls
        .iter()
        .map(|x| CrewDto {
            department: x.department.clone(),
            offset: crew_offset_text(x.offset),
            words: crew_offset_words(x.offset),
        })
        .collect()
}

/// Sets a department's crew call from its typed offset; an empty one removes it.
pub fn set_crew(s: &mut Schedule, department: &str, value: &str) -> Result<(), String> {
    let v = value.trim();
    let m = if v.is_empty() {
        None
    } else {
        Some(parse_crew_offset(v).map_err(upper)?)
    };
    p::set_crew_call(s, department, m).map_err(upper)
}

// ---------------------------------------------------------------------------
// Locks and drift

#[derive(Clone, Debug, Serialize)]
pub struct LockDto {
    pub name: String,
    pub made: String,
    pub scenes: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct ActorDto {
    pub name: String,
    pub board_id: String,
    pub before: usize,
    pub after: usize,
    pub added: String,
    pub dropped: String,
    pub moved: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DriftDto {
    pub lock: String,
    pub actors: Vec<ActorDto>,
    /// Actors with no change, not listed.
    pub unchanged: usize,
}

pub fn drift_view(s: &Schedule, name: &str) -> Result<DriftDto, String> {
    let d = drift(s, name).map_err(upper)?;
    let days = |v: &[WorkDay]| v.iter().map(|w| w.text(s)).collect::<Vec<_>>().join(", ");
    let unchanged = d.actors.iter().filter(|a| a.is_empty()).count();
    Ok(DriftDto {
        lock: d.lock.clone(),
        actors: d
            .changed()
            .map(|a| ActorDto {
                name: a.name.clone(),
                board_id: a.board_id.clone().unwrap_or_default(),
                before: a.before,
                after: a.after,
                added: days(&a.added),
                dropped: days(&a.dropped),
                moved: a
                    .moved
                    .iter()
                    .map(|m| {
                        let scene = s.sheet(m.sheet).map_or_else(
                            || "A scene no longer in the schedule".to_string(),
                            scene_name,
                        );
                        format!("{scene}: {} to {}", m.from.text(s), m.to.text(s))
                    })
                    .collect(),
            })
            .collect(),
        unchanged,
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct ScoreRow {
    pub label: &'static str,
    pub before: u64,
    pub after: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SuggestionDto {
    pub sub_board: u32,
    pub sub_board_name: String,
    /// Every strip of the sub-board in the suggested order: Apply sends it back.
    pub order: Vec<u32>,
    pub moved: usize,
    pub pinned: usize,
    pub groups: usize,
    pub rows: Vec<ScoreRow>,
    /// The rule followed, or `the order on the board` when none costs less (decision
    /// 234), and each rule tried with its cost.
    pub rule: &'static str,
    pub tried: Vec<TriedDto>,
    /// What each count costs, in the order `set_order_weights` takes them (decision 246).
    pub weights: Vec<WeightDto>,
}

/// A strip order read from outside (decision 254): what it would do, or why it can't.
#[derive(Clone, Debug, Serialize)]
pub struct OrderPreviewDto {
    pub sub_board: u32,
    pub sub_board_name: String,
    /// Why it was refused, a line each; empty when it can be applied.
    pub refused: Vec<String>,
    pub scenes: usize,
    pub days: usize,
    /// Scenes that would be on another day than now.
    pub moved: usize,
    pub from_boneyard: usize,
    pub rows: Vec<ScoreRow>,
    /// What to look at first.
    pub warnings: Vec<String>,
}

/// Reads the answer in `text` against sub-board `sub`: the order, or why not, a line each.
fn read_order(
    s: &Schedule,
    sub: u32,
    text: &str,
) -> Result<Result<method_schedule_core::order::NewOrder, Vec<String>>, String> {
    let (b, sb) = ids(s, sub)?;
    let rows = match method_schedule_format::order_file::parse(text.as_bytes()) {
        Ok(r) => r,
        Err(e) => return Ok(Err(vec![e])),
    };
    Ok(method_schedule_core::order::plan(s, b, sb, &rows)
        .map_err(upper)?
        .map_err(|no| no.lines()))
}

/// Import Strip Order's preview.
pub fn order_preview(s: &Schedule, sub: u32, text: &str) -> Result<OrderPreviewDto, String> {
    let mut out = OrderPreviewDto {
        sub_board: sub,
        sub_board_name: sub_ref(s, sub)?.1.name.clone(),
        refused: Vec::new(),
        scenes: 0,
        days: 0,
        moved: 0,
        from_boneyard: 0,
        rows: Vec::new(),
        warnings: Vec::new(),
    };
    match read_order(s, sub, text)? {
        Err(why) => out.refused = why,
        Ok(new) => {
            out.scenes = new.days.iter().map(Vec::len).sum::<usize>() + new.unscheduled.len();
            out.days = new.days.len();
            out.moved = new.moved;
            out.from_boneyard = new.from_boneyard;
            out.rows = rows(&new.before, &new.after, &s.plan.order_weights());
            out.warnings = new.warnings;
        }
    }
    Ok(out)
}

/// Applies the answer in `text`, read again: the same checks as the preview's.
pub fn apply_read_order(s: &mut Schedule, sub: u32, text: &str) -> Result<usize, String> {
    let new = read_order(s, sub, text)?.map_err(|why| why.join(" "))?;
    method_schedule_core::order::apply(s, &new).map_err(upper)?;
    Ok(new.days.iter().map(Vec::len).sum::<usize>() + new.unscheduled.len())
}

/// A breakdown read from outside (decision 257): everything it would add, or why it can't.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AdditionsDto {
    /// Why it was refused, a line each; empty when it can be added.
    pub refused: Vec<String>,
    /// Elements put on scenes, in all, and rows already there.
    pub tags: usize,
    pub already: usize,
    pub new_categories: Vec<String>,
    pub new_elements: Vec<NamesDto>,
    /// Scene numbers that aren't their keys', a line each.
    pub warnings: Vec<String>,
    /// New names close to another, a line each.
    pub close: Vec<String>,
    pub gains: Vec<GainDto>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NamesDto {
    pub category: String,
    pub names: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GainDto {
    pub scene: String,
    pub lines: Vec<String>,
}

/// Import Breakdown's preview.
pub fn breakdown_preview(s: &Schedule, text: &str) -> Result<AdditionsDto, String> {
    let refused = |refused| AdditionsDto {
        refused,
        ..AdditionsDto::default()
    };
    let rows = match method_schedule_format::breakdown_file::parse(text.as_bytes()) {
        Ok(r) => r,
        Err(e) => return Ok(refused(vec![e])),
    };
    let read = method_schedule_core::breakdown::plan(s, &rows).map_err(upper)?;
    Ok(match read {
        Err(why) => refused(why),
        Ok(a) => AdditionsDto {
            refused: Vec::new(),
            tags: a.tags,
            already: a.already,
            new_categories: a.new_categories,
            new_elements: a
                .new_elements
                .into_iter()
                .map(|(category, names)| NamesDto { category, names })
                .collect(),
            warnings: a.warnings,
            close: a.close,
            gains: a
                .gains
                .into_iter()
                .map(|g| GainDto {
                    scene: g.scene,
                    lines: g.lines,
                })
                .collect(),
        },
    })
}

/// Adds the breakdown in `text`, read again: the same checks as the preview's.
pub fn add_breakdown(s: &mut Schedule, text: &str) -> Result<usize, String> {
    let rows = method_schedule_format::breakdown_file::parse(text.as_bytes())?;
    method_schedule_core::breakdown::apply(s, &rows)
        .map_err(upper)?
        .map_err(|why| why.join(" "))
}

/// A draft's color and date in words, as the Breakdown tab and the board's mark say it.
pub fn draft_text(d: &p::Draft) -> String {
    match d.date {
        Some(x) => format!("{} draft, {x}", d.color),
        None => format!("{} draft", d.color),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct WeightDto {
    pub label: &'static str,
    pub value: u32,
    pub standard: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct TriedDto {
    pub rule: &'static str,
    pub cost: u64,
}

/// Sets what each count costs: cast day, location change, day and night switch, red flag
/// clash, hour past the long day. Empty goes back to the defaults.
pub fn set_order_weights(s: &mut Schedule, values: &[u32]) -> Result<(), String> {
    let w = match values {
        [] => None,
        [a, b, c, d, e] => Some(p::OrderWeights::from_values([*a, *b, *c, *d, *e])),
        _ => return Err("Give all five weights, or none for the defaults.".to_string()),
    };
    s.plan.set_order_weights(w).map_err(upper)
}

fn rows(a: &Score, b: &Score, w: &p::OrderWeights) -> Vec<ScoreRow> {
    vec![
        ScoreRow {
            label: "Shoot days",
            before: a.shoot_days.into(),
            after: b.shoot_days.into(),
        },
        ScoreRow {
            label: "Cast work days",
            before: a.cast_days.into(),
            after: b.cast_days.into(),
        },
        ScoreRow {
            label: "Location changes in a day",
            before: a.location_changes.into(),
            after: b.location_changes.into(),
        },
        ScoreRow {
            label: "Day/night switches in a day",
            before: a.day_night_switches.into(),
            after: b.day_night_switches.into(),
        },
        ScoreRow {
            label: "Red flag clashes",
            before: a.red_flag_clashes.into(),
            after: b.red_flag_clashes.into(),
        },
        ScoreRow {
            label: "Hours past the long day",
            before: a.long_day_hours.into(),
            after: b.long_day_hours.into(),
        },
        ScoreRow {
            label: "Cost",
            before: a.cost(w),
            after: b.cost(w),
        },
    ]
}

pub fn suggestion_view(s: &Schedule, sub: u32) -> Result<SuggestionDto, String> {
    let (b, sb) = ids(s, sub)?;
    let sug = suggest(s, b, sb).map_err(upper)?;
    Ok(SuggestionDto {
        sub_board: sub,
        sub_board_name: sub_ref(s, sub)?.1.name.clone(),
        order: sug.order.iter().map(|x| x.0).collect(),
        moved: sug.moved,
        pinned: sug.pinned,
        groups: sug.groups,
        rows: rows(&sug.before, &sug.after, &sug.weights),
        rule: sug.rule,
        tried: sug
            .tried
            .iter()
            .map(|(rule, cost)| TriedDto { rule, cost: *cost })
            .collect(),
        weights: [
            "An actor's day",
            "A location change in a day",
            "A day and night switch in a day",
            "A red flag clash",
            "An hour past the long day",
        ]
        .into_iter()
        .zip(sug.weights.values())
        .zip(p::OrderWeights::default().values())
        .map(|((label, value), standard)| WeightDto {
            label,
            value,
            standard,
        })
        .collect(),
    })
}

/// Puts the previewed order on the board, refused when it is no longer the suggestion
/// (the board changed since the preview).
pub fn apply_order(s: &mut Schedule, sub: u32, order: &[u32]) -> Result<usize, String> {
    let (b, sb) = ids(s, sub)?;
    let sug = suggest(s, b, sb).map_err(upper)?;
    if sug.order.iter().map(|x| x.0).collect::<Vec<_>>() != order {
        return Err("The board changed since the preview; suggest the order again.".to_string());
    }
    apply_order_to(s, &sug).map_err(upper)?;
    Ok(sug.moved)
}

// ---------------------------------------------------------------------------
// Call sheet data

/// The call sheet file's bytes for shoot day `day` of a sub-board: JSON or CSV.
pub fn call_sheet_bytes(s: &Schedule, sub: u32, day: u32, csv: bool) -> Result<Vec<u8>, String> {
    let (b, sb) = ids(s, sub)?;
    let c = call_sheet(s, b, sb, day).map_err(upper)?;
    Ok(if csv {
        method_schedule_format::callsheet::to_csv(&c)
    } else {
        method_schedule_format::callsheet::to_json(&c).into_bytes()
    })
}
