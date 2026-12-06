//! A strip order worked out somewhere else (decision 254): a spreadsheet, a colleague or a
//! tool of the person's own. The schedule's scenes go out as a list
//! ([`scenes`], written by `method_schedule_format::order_file`); what comes back is only
//! each strip's key and its shoot day, in order. Nothing else in the answer is used.
//!
//! The answer is not trusted. [`plan`] reads it against the sub-board and refuses it, with a
//! list in plain words, unless every scene that went out comes back exactly once and the
//! days are numbered from 1 with none left out. [`apply`] then puts it on the board:
//!
//! - **Scenes** go to their day, in the answer's order. A scene with no day goes after the
//!   last day break: not scheduled.
//! - **Day breaks** keep their ids in order, so day 1 keeps day 1's call time and so on, as
//!   automatic day breaks do. More days make new ones; ones left over are parked in the
//!   Boneyard (decision 57) with what they carry.
//! - **Banners and omitted scenes** stay on their own day, after as many scenes as before. One
//!   whose day is gone goes after the last day break.
//! - **The Boneyard**: its scenes are part of it when the answer names any of them, and then
//!   all of them must be there.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::days::{days, first_parts};
use crate::model::{
    same_name, Board, BoardId, ElementId, Error, RedFlagDates, Schedule, SheetId, Strip, StripId,
    StripKind, SubBoard, SubBoardId,
};
use crate::optimize::{score, Score};
use crate::reports::id_order;
use crate::{Date, Eighths};

/// The most shoot days an answer may make.
pub const MAX_DAYS: u32 = 1_000;
/// How many of each kind of problem a refusal lists before it says how many more.
pub const LISTED: usize = 12;

/// The key a strip has in the file: `S118`.
pub fn key(id: StripId) -> String {
    format!("S{}", id.0)
}

/// The strip a key names: `S118`, in any case.
pub fn parse_key(text: &str) -> Option<StripId> {
    let t = text.trim();
    let digits = t.strip_prefix(['S', 's'])?;
    if digits.is_empty() || digits.len() > 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().map(StripId)
}

/// One scene strip as the file lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneLine {
    pub strip: StripId,
    pub sheet: SheetId,
    pub scenes: String,
    /// Which part of a scene spanning days, and of how many (decision 76).
    pub part: Option<(u32, u32)>,
    pub int_ext: String,
    pub set: String,
    pub time_of_day: String,
    pub location: String,
    /// Zero on a later part: a scene's pages and time count once.
    pub pages: Eighths,
    pub minutes: Option<u32>,
    /// The cast by board ID, then every other category's elements.
    pub cast: Vec<String>,
    pub others: Vec<(String, Vec<String>)>,
    /// The shoot day now; `None` when not scheduled.
    pub day: Option<u32>,
    /// Pinned, or already shot: it should stay on its day.
    pub stay: bool,
}

/// Dates an element of the scenes can't work, or would rather not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OffLine {
    pub element: ElementId,
    pub name: String,
    pub category: String,
    pub dates: RedFlagDates,
    pub hard: bool,
}

fn find(s: &Schedule, board: BoardId, sub: SubBoardId) -> Result<(&Board, &SubBoard), Error> {
    let b = s.board(board).ok_or(Error::NoSuchBoard(board))?;
    let sb = b
        .sub_boards
        .iter()
        .find(|x| x.id == sub)
        .ok_or(Error::NoSuchSubBoard(sub))?;
    Ok((b, sb))
}

/// A scene strip the list covers: not one a script revision left out (decision 91).
fn listed(s: &Schedule, st: &Strip) -> Option<SheetId> {
    match st.kind {
        StripKind::Sheet(h) if !s.plan.is_omitted(h) => Some(h),
        _ => None,
    }
}

/// Every scene of the sub-board in board order, then the Boneyard's when asked for.
pub fn scenes(
    s: &Schedule,
    board: BoardId,
    sub: SubBoardId,
    boneyard: bool,
) -> Result<Vec<SceneLine>, Error> {
    let (b, sb) = find(s, board, sub)?;
    let first = first_parts(b);
    let mut total: HashMap<SheetId, u32> = HashMap::new();
    for (_, h, _) in b.sheet_parts() {
        *total.entry(h).or_default() += 1;
    }
    let mut part: HashMap<StripId, u32> = HashMap::new();
    let mut seen: HashMap<SheetId, u32> = HashMap::new();
    for (st, h, _) in b.sheet_parts() {
        let n = seen.entry(h).or_default();
        *n += 1;
        part.insert(st.id, *n);
    }
    let day_of = day_of(s, board, sub)?;
    let (sheets, elements, cast) = (s.sheet_index(), s.element_index(), s.cast());
    let yard: &[Strip] = if boneyard { &b.boneyard } else { &[] };
    let mut out = Vec::new();
    for st in sb.strips.iter().chain(yard) {
        let Some(h) = listed(s, st).and_then(|id| sheets.get(&id).copied()) else {
            continue;
        };
        let mut on: Vec<_> = h.elements.iter().filter_map(|e| elements.get(e)).collect();
        on.sort_by(|x, y| {
            id_order(x.board_id.as_deref(), y.board_id.as_deref()).then(x.name.cmp(&y.name))
        });
        let mut others: Vec<(String, Vec<String>)> = Vec::new();
        for c in s.categories.iter().filter(|c| Some(c.id) != cast) {
            let names: Vec<String> = on
                .iter()
                .filter(|e| e.category == c.id)
                .map(|e| match h.quantity(e.id).0 {
                    1 => e.name.clone(),
                    n => format!("{} x{n}", e.name),
                })
                .collect();
            if !names.is_empty() {
                others.push((c.name.clone(), names));
            }
        }
        let whole = first.contains(&st.id);
        out.push(SceneLine {
            strip: st.id,
            sheet: h.id,
            scenes: h.scenes.trim().to_string(),
            part: total
                .get(&h.id)
                .filter(|n| **n > 1)
                .map(|n| (part.get(&st.id).copied().unwrap_or(1), *n)),
            int_ext: h.int_ext.clone(),
            set: h.set.clone(),
            time_of_day: h.time_of_day.clone(),
            location: h.location.clone(),
            pages: if whole { h.pages } else { Eighths::ZERO },
            minutes: h.shoot_time.filter(|_| whole).map(|m| m.0),
            cast: on
                .iter()
                .filter(|e| Some(e.category) == cast)
                .map(|e| e.name.clone())
                .collect(),
            others,
            day: day_of.get(&st.id).copied(),
            stay: s.plan.is_pinned(st.id) || s.plan.is_complete(h.id),
        });
    }
    Ok(out)
}

/// The shoot day each strip of the sub-board is on now.
fn day_of(s: &Schedule, board: BoardId, sub: SubBoardId) -> Result<HashMap<StripId, u32>, Error> {
    Ok(days(s, board, sub)?
        .days
        .iter()
        .flat_map(|d| d.strips.iter().map(|x| (*x, d.number)))
        .collect())
}

/// The red flags of every element in `lines`, by element in schedule order. Their notes stay
/// in the schedule: they can be private, and the list may be handed to anyone.
pub fn off_dates(s: &Schedule, lines: &[SceneLine]) -> Vec<OffLine> {
    let sheets = s.sheet_index();
    let used: HashSet<ElementId> = lines
        .iter()
        .filter_map(|l| sheets.get(&l.sheet))
        .flat_map(|h| h.elements.iter().copied())
        .collect();
    s.elements
        .iter()
        .filter(|e| used.contains(&e.id))
        .flat_map(|e| {
            let category = s
                .category(e.category)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            e.red_flags.iter().map(move |f| OffLine {
                element: e.id,
                name: e.name.clone(),
                category: category.clone(),
                dates: f.dates,
                hard: f.hard,
            })
        })
        .collect()
}

/// The date of each shoot day, from 1: the sub-board's own days and `more` after them. Empty
/// without a start date, or when every weekday is off.
pub fn shoot_dates(
    s: &Schedule,
    board: BoardId,
    sub: SubBoardId,
    more: u32,
) -> Result<Vec<(u32, Date)>, Error> {
    let (_, sb) = find(s, board, sub)?;
    let Some(start) = sb.start else {
        return Ok(Vec::new());
    };
    let n = days(s, board, sub)?.days.len() as u32 + more;
    // Ten years of days: a calendar of holidays can't run this on for ever.
    Ok((0..3_660)
        .map(|i| start.add_days(i))
        .filter(|d| sb.calendar.is_shoot_day(*d))
        .take(n as usize)
        .zip(1..)
        .map(|(d, i)| (i, d))
        .collect())
}

/// One row of the answer: a strip's key and the shoot day it goes on, as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Which row of the answer, from 1, for messages.
    pub line: usize,
    pub key: String,
    /// `None`: not scheduled.
    pub day: Option<u32>,
    /// The scene number the answer gives, if it has one: checked, never used.
    pub scene: Option<String>,
}

/// Why an answer was refused. Nothing was changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refusal {
    /// Scenes that went out and didn't come back.
    pub missing: Vec<String>,
    /// Scenes that came back more than once.
    pub doubled: Vec<String>,
    /// Keys that aren't a scene of this sub-board.
    pub unknown: Vec<String>,
    /// Anything else, a sentence each.
    pub other: Vec<String>,
}

impl Refusal {
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty()
            && self.doubled.is_empty()
            && self.unknown.is_empty()
            && self.other.is_empty()
    }

    /// The refusal as plain lines, the longest lists cut short.
    pub fn lines(&self) -> Vec<String> {
        let list = |what: &str, v: &[String]| {
            (!v.is_empty()).then(|| {
                let more = v.len().saturating_sub(LISTED);
                let shown = v[..v.len() - more].join(", ");
                match more {
                    0 => format!("{what} ({}): {shown}.", v.len()),
                    n => format!("{what} ({}): {shown}, and {n} more.", v.len()),
                }
            })
        };
        self.other
            .iter()
            .cloned()
            .chain(list("Missing", &self.missing))
            .chain(list("There more than once", &self.doubled))
            .chain(list("Not in this schedule", &self.unknown))
            .collect()
    }
}

/// An answer that can go on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewOrder {
    pub board: BoardId,
    pub sub_board: SubBoardId,
    /// Each shoot day's scenes, in order.
    pub days: Vec<Vec<StripId>>,
    /// Scenes left after the last day break.
    pub unscheduled: Vec<StripId>,
    /// Scenes that would be on another day than now (or on one at all).
    pub moved: usize,
    /// Scenes that would come out of the Boneyard.
    pub from_boneyard: usize,
    pub before: Score,
    pub after: Score,
    /// What to look at before applying it, a sentence each.
    pub warnings: Vec<String>,
}

/// `S118 (scene 12)`.
fn label(s: &Schedule, st: &Strip) -> String {
    let scene = listed(s, st)
        .and_then(|h| s.sheet(h))
        .map(|h| h.scenes.trim().to_string())
        .unwrap_or_default();
    if scene.is_empty() {
        key(st.id)
    } else {
        format!("{} (scene {scene})", key(st.id))
    }
}

/// Text from the answer, safe to put in a message: one line, short.
fn shown(t: &str) -> String {
    let one: String = t
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(41)
        .collect();
    let one = one.trim();
    if one.chars().count() > 40 {
        format!(
            "\u{201c}{}\u{2026}\u{201d}",
            one.chars().take(40).collect::<String>()
        )
    } else {
        format!("\u{201c}{one}\u{201d}")
    }
}

/// Reads an answer against the sub-board: what it would do, or why it can't.
pub fn plan(
    s: &Schedule,
    board: BoardId,
    sub: SubBoardId,
    rows: &[Row],
) -> Result<Result<NewOrder, Refusal>, Error> {
    let (b, sb) = find(s, board, sub)?;
    let mut no = Refusal::default();
    let here: BTreeMap<StripId, &Strip> = sb
        .strips
        .iter()
        .filter(|st| listed(s, st).is_some())
        .map(|st| (st.id, st))
        .collect();
    let yard: BTreeMap<StripId, &Strip> = b
        .boneyard
        .iter()
        .filter(|st| listed(s, st).is_some())
        .map(|st| (st.id, st))
        .collect();

    // Each key once, and only keys that went out.
    let mut got: HashMap<StripId, &Row> = HashMap::new();
    let mut twice = HashSet::new();
    for r in rows {
        match parse_key(&r.key) {
            Some(id) if here.contains_key(&id) || yard.contains_key(&id) => {
                let first = got.insert(id, r).is_none();
                if !first && twice.insert(id) {
                    let st = here.get(&id).or(yard.get(&id)).expect("one of the two");
                    no.doubled.push(label(s, st));
                }
            }
            _ => no
                .unknown
                .push(format!("row {}, {}", r.line, shown(&r.key))),
        }
    }
    let boneyard = yard.keys().any(|id| got.contains_key(id));
    let wanted: Vec<&Strip> = sb
        .strips
        .iter()
        .chain(if boneyard { &b.boneyard[..] } else { &[] })
        .filter(|st| listed(s, st).is_some())
        .collect();
    no.missing = wanted
        .iter()
        .filter(|st| !got.contains_key(&st.id))
        .map(|st| label(s, st))
        .collect();

    // The days, 1 to the last, none left out.
    let last = rows.iter().filter_map(|r| r.day).max().unwrap_or(0);
    if rows.is_empty() {
        no.other.push("There are no scenes in it.".into());
    } else if last == 0 {
        no.other
            .push("No scene has a day. Number the shoot days 1, 2, 3 and so on.".into());
    } else if rows.iter().any(|r| r.day == Some(0)) {
        no.other
            .push("There is a day 0. Number the shoot days from 1.".into());
    } else if last > MAX_DAYS {
        no.other.push(format!(
            "It goes up to day {last}. Number the shoot days 1, 2, 3 and so on, {MAX_DAYS} at most."
        ));
    } else {
        let used: HashSet<u32> = rows.iter().filter_map(|r| r.day).collect();
        let gaps: Vec<String> = (1..last)
            .filter(|d| !used.contains(d))
            .map(|d| d.to_string())
            .collect();
        if !gaps.is_empty() {
            let more = gaps.len().saturating_sub(LISTED);
            let tail = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            no.other.push(format!(
                "No scene is on day {}{tail}. Number the days with none left out; a date off belongs on the calendar.",
                gaps[..gaps.len() - more].join(", ")
            ));
        }
    }

    // The scene numbers it gives, where it gives them, should be these scenes'.
    let mut checked = 0;
    let mut wrong = Vec::new();
    for st in &wanted {
        let Some(said) = got.get(&st.id).and_then(|r| r.scene.as_deref()) else {
            continue;
        };
        let is = listed(s, st)
            .and_then(|h| s.sheet(h))
            .map(|h| h.scenes.trim().to_string())
            .unwrap_or_default();
        if said.trim().is_empty() || is.is_empty() {
            continue;
        }
        checked += 1;
        if !same_name(said, &is) {
            wrong.push(format!("{} says scene {}", label(s, st), shown(said)));
        }
    }
    if checked >= 2 && wrong.len() * 2 > checked {
        no.other.push(
            "Most of its scene numbers are other scenes' here, so it looks like another schedule's list."
                .into(),
        );
    }
    if !no.is_empty() {
        return Ok(Err(no));
    }

    let mut days_out: Vec<Vec<StripId>> = vec![Vec::new(); last as usize];
    let mut unscheduled = Vec::new();
    for r in rows {
        let Some(id) = parse_key(&r.key) else {
            continue;
        };
        match r.day {
            Some(d) => days_out[d as usize - 1].push(id),
            None => unscheduled.push(id),
        }
    }
    let was = day_of(s, board, sub)?;
    let mut new: HashMap<StripId, u32> = HashMap::new();
    for (i, d) in days_out.iter().enumerate() {
        new.extend(d.iter().map(|id| (*id, i as u32 + 1)));
    }
    let mut warnings = Vec::new();
    for st in &wanted {
        let Some(h) = listed(s, st) else { continue };
        let (a, z) = (was.get(&st.id), new.get(&st.id));
        if a == z || a.is_none() {
            continue;
        }
        let why = if s.plan.is_complete(h) {
            "is already shot"
        } else if s.plan.is_pinned(st.id) {
            "is pinned"
        } else {
            continue;
        };
        warnings.push(format!(
            "{} {why}, and would leave day {}.",
            label(s, st),
            a.copied().unwrap_or(0)
        ));
    }
    if !wrong.is_empty() {
        warnings.push(format!(
            "Some scene numbers don't match their keys, and the keys were used: {}.",
            wrong[..wrong.len().min(LISTED)].join(", ")
        ));
    }
    if !unscheduled.is_empty() {
        warnings.push(match unscheduled.len() {
            1 => "1 scene has no day, so it would go after the last day break.".to_string(),
            n => format!("{n} scenes have no day, so they would go after the last day break."),
        });
    }
    let had = sb
        .strips
        .iter()
        .filter(|st| st.kind == StripKind::DayBreak)
        .count();
    if had > last as usize {
        warnings.push(match had - last as usize {
            1 => "1 day break is left over and would go to the Boneyard.".to_string(),
            n => format!("{n} day breaks are left over and would go to the Boneyard."),
        });
    }
    let mut out = NewOrder {
        board,
        sub_board: sub,
        moved: wanted
            .iter()
            .filter(|st| was.get(&st.id) != new.get(&st.id))
            .count(),
        from_boneyard: yard.keys().filter(|id| got.contains_key(id)).count(),
        days: days_out,
        unscheduled,
        before: score(s, board, sub)?,
        after: Score::default(),
        warnings,
    };
    // Tried on a copy: what it would cost, and whether the schedule still hangs together.
    let mut trial = s.clone();
    let left = apply(&mut trial, &out)?;
    if left > 0 {
        out.warnings.push(match left {
            1 => "1 banner or omitted scene is on a day that would be gone, so it would go after the last day break.".to_string(),
            n => format!("{n} banners and omitted scenes are on days that would be gone, so they would go after the last day break."),
        });
    }
    trial.check()?;
    out.after = score(&trial, board, sub)?;
    Ok(Ok(out))
}

/// Puts an answer on the board. Returns how many banners and omitted scenes had no day left.
/// Refused when the scenes changed since it was worked out.
pub fn apply(s: &mut Schedule, new: &NewOrder) -> Result<usize, Error> {
    let changed =
        || Error::Broken("the board changed since this order was read; read it again".to_string());
    let moving: HashSet<StripId> = new
        .days
        .iter()
        .flatten()
        .chain(&new.unscheduled)
        .copied()
        .collect();
    let (b, sb) = find(s, new.board, new.sub_board)?;
    let mut strips: HashMap<StripId, Strip> = sb
        .strips
        .iter()
        .chain(&b.boneyard)
        .filter(|st| moving.contains(&st.id) && listed(s, st).is_some())
        .map(|st| (st.id, st.clone()))
        .collect();
    let count = new.days.iter().map(Vec::len).sum::<usize>() + new.unscheduled.len();
    let stays = sb
        .strips
        .iter()
        .any(|st| listed(s, st).is_some() && !moving.contains(&st.id));
    if strips.len() != moving.len() || count != moving.len() || stays {
        return Err(changed());
    }

    // What stays on its day: the day (from 0), how many scenes come before it, the strip.
    let mut kept: Vec<(usize, usize, Strip)> = Vec::new();
    let mut breaks: Vec<Strip> = Vec::new();
    let (mut day, mut before) = (0, 0);
    for st in &sb.strips {
        match st.kind {
            StripKind::DayBreak => {
                breaks.push(st.clone());
                day += 1;
                before = 0;
            }
            _ if moving.contains(&st.id) => before += 1,
            _ => kept.push((day, before, st.clone())),
        }
    }
    let old_days = breaks.len();
    while breaks.len() < new.days.len() {
        let id = StripId(s.fresh());
        breaks.push(Strip {
            id,
            kind: StripKind::DayBreak,
        });
    }
    let parked = breaks.split_off(new.days.len());

    let mut left = 0;
    let mut tail: Vec<Strip> = Vec::new();
    let mut out: Vec<Strip> = Vec::new();
    let mut day_kept: HashMap<usize, Vec<(usize, Strip)>> = HashMap::new();
    for (d, n, st) in kept {
        if d < old_days && d < new.days.len() {
            day_kept.entry(d).or_default().push((n, st));
        } else {
            left += usize::from(d < old_days);
            tail.push(st);
        }
    }
    for ((i, ids), close) in new.days.iter().enumerate().zip(breaks) {
        let mut stay = day_kept
            .remove(&i)
            .unwrap_or_default()
            .into_iter()
            .peekable();
        for (n, id) in ids.iter().enumerate() {
            while stay.peek().is_some_and(|(at, _)| *at <= n) {
                out.extend(stay.next().map(|(_, st)| st));
            }
            out.push(strips.remove(id).ok_or_else(changed)?);
        }
        out.extend(stay.map(|(_, st)| st));
        out.push(close);
    }
    for id in &new.unscheduled {
        out.push(strips.remove(id).ok_or_else(changed)?);
    }
    out.extend(tail);

    let b = s
        .boards
        .iter_mut()
        .find(|x| x.id == new.board)
        .ok_or(Error::NoSuchBoard(new.board))?;
    b.boneyard.retain(|st| !moving.contains(&st.id));
    b.boneyard.extend(parked);
    let sb = b
        .sub_boards
        .iter_mut()
        .find(|x| x.id == new.sub_board)
        .ok_or(Error::NoSuchSubBoard(new.sub_board))?;
    sb.strips = out;
    crate::plan::tidy(s);
    Ok(left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Place, Sheet};
    use crate::timeline::tests::la;

    /// The sub-board as `1 2 | B 3 |`: scene numbers, B a banner, | a day break.
    fn drawn(s: &Schedule) -> String {
        s.boards[0].sub_boards[0]
            .strips
            .iter()
            .map(|st| match &st.kind {
                StripKind::Sheet(h) => s.sheet(*h).unwrap().scenes.clone(),
                StripKind::Banner(_) => "B".into(),
                StripKind::DayBreak => "|".into(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn strip(s: &Schedule, scene: &str) -> StripId {
        let h = s.sheets.iter().find(|h| h.scenes == scene).unwrap().id;
        s.boards[0].sheet_parts().find(|x| x.1 == h).unwrap().0.id
    }

    /// Rows from `1:2` words: scene 1 on day 2; `1:` has no day.
    fn rows(s: &Schedule, text: &str) -> Vec<Row> {
        text.split_whitespace()
            .enumerate()
            .map(|(i, w)| {
                let (scene, day) = w.split_once(':').unwrap();
                Row {
                    line: i + 1,
                    key: key(strip(s, scene)),
                    day: day.parse().ok(),
                    scene: None,
                }
            })
            .collect()
    }

    fn go(s: &mut Schedule, text: &str) -> NewOrder {
        let (b, sb) = (s.boards[0].id, s.boards[0].sub_boards[0].id);
        let new = plan(s, b, sb, &rows(s, text)).unwrap().unwrap();
        apply(s, &new).unwrap();
        s.check().unwrap();
        new
    }

    fn refused(s: &Schedule, r: &[Row]) -> Refusal {
        let (b, sb) = (s.boards[0].id, s.boards[0].sub_boards[0].id);
        plan(s, b, sb, r).unwrap().unwrap_err()
    }

    #[test]
    fn keys_are_only_keys() {
        assert_eq!(parse_key(&key(StripId(118))), Some(StripId(118)));
        assert_eq!(parse_key(" s7 "), Some(StripId(7)));
        for bad in [
            "",
            "S",
            "7",
            "S-1",
            "S1.0",
            "SS1",
            "S99999999999",
            "S1 S2",
            "\u{ff33}1",
        ] {
            assert_eq!(parse_key(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn scenes_move_and_banners_and_call_times_stay_with_their_days() {
        let (mut s, b, sb) = la();
        assert_eq!(drawn(&s), "1 B 2 3 | 4 |");
        let breaks: Vec<StripId> = days(&s, b, sb)
            .unwrap()
            .days
            .iter()
            .map(|d| d.break_id)
            .collect();
        let new = go(&mut s, "4:1 3:1 1:2 2:2");
        assert_eq!(drawn(&s), "4 B 3 | 1 2 |");
        assert_eq!((new.moved, new.from_boneyard), (3, 0));
        assert_eq!(new.before.shoot_days, 2);
        // Rows are grouped by day whatever order they come in.
        go(&mut s, "1:2 4:1 2:2 3:1");
        assert_eq!(drawn(&s), "4 B 3 | 1 2 |");
        let now: Vec<StripId> = days(&s, b, sb)
            .unwrap()
            .days
            .iter()
            .map(|d| d.break_id)
            .collect();
        assert_eq!(now, breaks);
        assert_eq!(s.plan.call_times.len(), 2);
    }

    #[test]
    fn more_days_fewer_days_and_scenes_with_none() {
        let (mut s, b, sb) = la();
        let calls = s.plan.call_times.clone();
        go(&mut s, "1:1 2:2 3:3 4:4");
        assert_eq!(drawn(&s), "1 B | 2 | 3 | 4 |");
        // Down to one day: the other breaks are parked, with day 2's call time.
        go(&mut s, "4:1 3:1 2:1 1:1");
        assert_eq!(drawn(&s), "4 B 3 2 1 |");
        assert_eq!(s.boards[0].boneyard.len(), 3);
        assert_eq!(s.plan.call_times, calls);
        let new = go(&mut s, "4:1 3: 2:1 1:");
        assert_eq!(drawn(&s), "4 B 2 | 3 1");
        assert!(
            new.warnings
                .iter()
                .any(|w| w.contains("2 scenes have no day")),
            "{:?}",
            new.warnings
        );
        assert_eq!(days(&s, b, sb).unwrap().days.len(), 1);
    }

    #[test]
    fn a_banner_whose_day_is_gone_goes_after_the_last_break() {
        let (mut s, _, _) = la();
        go(&mut s, "2:1 1:2 3:2 4:2");
        // Put the banner on day 2, then make one day.
        let (b, sb) = (s.boards[0].id, s.boards[0].sub_boards[0].id);
        let at = s.boards[0].sub_boards[0].strips.len() - 1;
        let banner = s.boards[0].sub_boards[0]
            .strips
            .iter()
            .find(|x| matches!(x.kind, StripKind::Banner(_)))
            .unwrap()
            .id;
        s.move_strips(
            b,
            &[banner],
            Place {
                sub_board: Some(sb),
                index: at,
            },
        )
        .unwrap();
        let new = go(&mut s, "1:1 2:1 3:1 4:1");
        assert_eq!(drawn(&s), "1 2 3 4 | B");
        assert!(
            new.warnings.iter().any(|w| w.contains("1 banner")),
            "{:?}",
            new.warnings
        );
    }

    #[test]
    fn the_boneyards_scenes_come_all_or_not_at_all() {
        let (mut s, _, _) = la();
        for n in ["5", "6"] {
            s.add_sheet(Sheet {
                scenes: n.into(),
                ..Sheet::default()
            });
        }
        // Left alone when none is named.
        go(&mut s, "1:1 2:1 3:2 4:2");
        assert_eq!(s.boards[0].boneyard.len(), 2);
        let no = refused(&s, &rows(&s, "1:1 2:1 3:2 4:2 5:2"));
        assert_eq!(no.missing.len(), 1);
        assert!(no.missing[0].contains("scene 6"));
        let new = go(&mut s, "5:1 1:1 2:1 6:1 3:2 4:2");
        assert_eq!(drawn(&s), "5 B 1 2 6 | 3 4 |");
        assert_eq!((new.from_boneyard, s.boards[0].boneyard.len()), (2, 0));
    }

    #[test]
    fn every_scene_exactly_once_or_a_plain_list_of_what_is_wrong() {
        let (s, _, _) = la();
        let row = |line, k: &str, day| Row {
            line,
            key: k.into(),
            day,
            scene: None,
        };
        let mut r = rows(&s, "1:1 2:1 2:2 2:2 4:2");
        r.push(row(6, "S9999", Some(2)));
        r.push(row(
            7,
            "the\nkitchen scene where everyone finally sits down to eat",
            Some(2),
        ));
        let no = refused(&s, &r);
        assert_eq!(
            (no.missing.len(), no.doubled.len(), no.unknown.len()),
            (1, 1, 2)
        );
        let lines = no.lines();
        assert!(
            lines[0].starts_with("Missing (1): S") && lines[0].contains("(scene 3)"),
            "{lines:?}"
        );
        assert!(lines[1].contains("(scene 2)"), "{lines:?}");
        assert!(
            lines[2].contains("row 6, \u{201c}S9999\u{201d}"),
            "{lines:?}"
        );
        assert!(
            lines[2].contains("the kitchen scene") && lines[2].len() < 160,
            "{lines:?}"
        );
        assert!(!lines.concat().contains('\n'));
        // A banner's or a day break's key is not a scene's.
        for st in &s.boards[0].sub_boards[0].strips {
            if !matches!(st.kind, StripKind::Sheet(_)) {
                let mut r = rows(&s, "1:1 2:1 3:1 4:1");
                r.push(row(5, &key(st.id), Some(1)));
                assert_eq!(refused(&s, &r).unknown.len(), 1);
            }
        }
        // The days.
        let why = |t: &str| refused(&s, &rows(&s, t)).other.join(" ");
        assert!(why("1:1 2:1 3:4 4:4").contains("day 2, 3"));
        assert!(why("1:0 2:1 3:1 4:1").contains("day 0"));
        assert!(why("1: 2: 3: 4:").contains("No scene has a day"));
        assert!(why("1:1 2:1 3:1 4:4000000000").contains("1000 at most"));
        assert!(refused(&s, &[]).other[0].contains("no scenes"));
        // Nothing was changed by any of it.
        assert_eq!(drawn(&s), "1 B 2 3 | 4 |");
    }

    #[test]
    fn another_schedules_list_is_noticed() {
        let (s, b, sb) = la();
        let mut r = rows(&s, "1:1 2:1 3:2 4:2");
        for (x, n) in r.iter_mut().zip(["1", "2", "3", "40"]) {
            x.scene = Some(n.into());
        }
        let ok = plan(&s, b, sb, &r).unwrap().unwrap();
        assert!(
            ok.warnings.iter().any(|w| w.contains("\u{201c}40\u{201d}")),
            "{:?}",
            ok.warnings
        );
        for x in &mut r {
            x.scene = Some("77".into());
        }
        assert!(refused(&s, &r).other[0].contains("another schedule"));
    }

    #[test]
    fn pinned_shot_and_omitted_scenes() {
        let (mut s, b, sb) = la();
        let one = strip(&s, "1");
        s.plan.pinned.push(one);
        let new = plan(&s, b, sb, &rows(&s, "2:1 3:1 1:2 4:2"))
            .unwrap()
            .unwrap();
        assert!(
            new.warnings[0].contains("scene 1) is pinned, and would leave day 1"),
            "{:?}",
            new.warnings
        );
        assert!(scenes(&s, b, sb, false).unwrap()[0].stay);
        // An omitted scene isn't asked for, and stays where it is.
        let three = s.sheets.iter().find(|h| h.scenes == "3").unwrap().id;
        s.plan.omitted.push(three);
        assert_eq!(scenes(&s, b, sb, false).unwrap().len(), 3);
        go(&mut s, "2:1 1:2 4:2");
        assert_eq!(drawn(&s), "2 B 3 | 1 4 |");
    }

    /// Any order of Field Station's scenes over any number of days: the schedule hangs
    /// together, every strip is there once, and the answer is what the board then says.
    #[test]
    fn any_order_keeps_every_strip() {
        let s = crate::sample::field_station();
        let (b, sb) = (s.boards[0].id, s.boards[0].sub_boards[0].id);
        let ids = |s: &Schedule| {
            let x = &s.boards[0];
            let mut v: Vec<u32> = x.sub_boards[0]
                .strips
                .iter()
                .chain(&x.boneyard)
                .filter(|st| st.kind != StripKind::DayBreak)
                .map(|st| st.id.0)
                .collect();
            v.sort_unstable();
            v
        };
        let mut seed = 42u64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut x = s.clone();
        for _ in 0..40 {
            let mut lines = scenes(&x, b, sb, true).unwrap();
            for i in (1..lines.len()).rev() {
                lines.swap(i, next(i + 1));
            }
            let n = 1 + next(40);
            let r: Vec<Row> = lines
                .iter()
                .enumerate()
                .map(|(i, l)| Row {
                    line: i + 1,
                    key: key(l.strip),
                    day: Some((i % n) as u32 + 1),
                    scene: Some(l.scenes.clone()),
                })
                .collect();
            let new = plan(&x, b, sb, &r).unwrap().unwrap();
            apply(&mut x, &new).unwrap();
            x.check().unwrap();
            assert_eq!(ids(&x), ids(&s));
            for (l, want) in lines.iter().zip(&r) {
                assert_eq!(day_of(&x, b, sb).unwrap().get(&l.strip).copied(), want.day);
            }
            assert_eq!(score(&x, b, sb).unwrap(), new.after);
        }
        // Read on one board, applied on another that changed since: refused.
        let r: Vec<Row> = rows_now(&s, b, sb);
        let new = plan(&s, b, sb, &r).unwrap().unwrap();
        let mut later = s.clone();
        let h = later.sheets[0].id;
        later.delete_sheet(h).unwrap();
        assert!(apply(&mut later, &new).is_err());
    }

    fn rows_now(s: &Schedule, b: BoardId, sb: SubBoardId) -> Vec<Row> {
        scenes(s, b, sb, false)
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, l)| Row {
                line: i + 1,
                key: key(l.strip),
                day: l.day,
                scene: None,
            })
            .collect()
    }
}
