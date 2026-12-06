//! The features beyond the reference app (decisions.md, IMP-04 and BYD-01 to BYD-09): script
//! revisions, call sheet data, the running timeline and call times, locations and
//! sunrise and sunset, turnarounds and rest checks, schedule locks and drift, and the
//! strip order suggestion.

use method_schedule_core::callsheet::call_sheet;
use method_schedule_core::drift::{drift, drift_text, lock, unlock};
use method_schedule_core::model::{BoardId, StripId, SubBoardId};
use method_schedule_core::optimize::{apply, suggest, suggestion_text};
use method_schedule_core::plan::{
    self, clock_text, degrees_text, hours_text, offset_text, parse_clock, parse_daylight_saving,
    parse_degrees, parse_hours, parse_offset, GeoLocation,
};
use method_schedule_core::rest::rest_report;
use method_schedule_core::revise::{revise, revision_text};
use method_schedule_core::solar::Sun;
use method_schedule_core::timeline::{
    past_wrap, past_wrap_in, push_past_wrap, timelines, EntryKind,
};
use method_schedule_core::{fdx, fountain, Schedule};
use method_schedule_format::callsheet as cs;

use super::{first, flag, id_flag, load, positional, read, save, today, write_bytes};

pub const HELP: &str = "
beyond the reference app (decisions.md, IMP-04 and BYD-01 to BYD-09):
  import SCRIPT.fdx --into FILE --tags
                                  also bring in the script's production tags as elements
  revise FILE SCRIPT [--tags] [--dry-run]
                                  merge a revised draft: scenes matched by number, then
                                  heading, keep their tags and places; new ones go to the
                                  Boneyard; missing ones are marked omitted; lists changes
  timeline FILE [DAY] [--sub-board ID]
                                  each shoot day from its call time: strip times, wrap,
                                  length, sunrise and sunset, warnings, and what runs
                                  past the wrap (the call plus the long day limit)
  timeline FILE DAY --push [--sub-board ID]
                                  move what runs past day DAY's wrap, whole strips in
                                  order, to the start of the next shoot day
  call FILE DAY (TIME | --clear) [--sub-board ID]
                                  set or clear a shoot day's call time (6:30, 18:00)
  long-day FILE (HOURS | --default)
                                  the day length that counts as long (12 or 10:30)
  locations FILE                  locations on the map, and each one's sheets
  location FILE NAME LAT LON [UTC_OFFSET] [--dst RULE] | location FILE NAME --remove
                                  place a sheet location on the map (34.0522 -118.2437
                                  -7) for sunrise and sunset; RULE is a daylight saving
                                  rule (us_canada, eu, australia, new_zealand, israel,
                                  egypt, chile or none;
                                  left out, kept), and with
                                  one UTC_OFFSET is the standard (winter) offset
  sun FILE [--sub-board ID]       sunrise and sunset for each dated shoot day
  callsheet FILE DAY [--csv] [--out OUT] [--sub-board ID]
                                  a shoot day's call sheet data as JSON (or CSV)
                                  (docs/CALLSHEET.md)
  turnaround FILE CATEGORY (HOURS | --clear)
                                  the shortest rest between wrap and next call for a
                                  category's elements
  rest FILE [--board NAME]        rests shorter than their turnaround (warnings)
  lock FILE NAME                  save where every scene of the board is now
  unlock FILE NAME                delete a lock
  drift FILE NAME                 each actor's work days added, dropped and moved since
                                  the lock
  crew FILE [DEPARTMENT (OFFSET | --remove)]
                                  each department's call against the company's, every
                                  shoot day (-1:30, 0, +0:15)
  day-crew FILE DAY DEPARTMENT (OFFSET | off | --remove) [--sub-board ID]
                                  a department's call on one shoot day only, or off to
                                  leave it out of that day
  offsets FILE NAME TEXT          dates with a UTC offset of their own at a location on
                                  the map (\"2027-02-07 to 2027-03-14 +00:00; ...\", empty
                                  for none)
  directions FILE NAME [--address TEXT] [--directions TEXT] [--map PATH | --no-map]
                                  how to get to a location, for the call sheet
  order-weights FILE [A,B,C,D,E | --default]
                                  what a suggested order counts: an actor's day, a location
                                  change, a day and night switch, a red flag clash, an hour
                                  past the long day
  rename-draft FILE COLOR NAME    rename a script draft's color
  pin FILE STRIP... [--unpin]     keep strips in place when suggesting an order
  suggest FILE [--apply] [--sub-board ID]
                                  a strip order grouped by location, set and cast, with
                                  before and after counts; --apply saves it
  export-order FILE [--out OUT.xlsx | OUT.txt] [--boneyard] [--sub-board ID]
                                  the scenes as a list for any tool or person to put in
                                  order, saying what to send back; prints the text unless
                                  --out is given; --boneyard adds the Boneyard's scenes
  import-order FILE ANSWER [--apply] [--sub-board ID]
                                  reads the order sent back (CSV or text), and says what it
                                  would do or why it can't; --apply saves it
  export-breakdown FILE [--out OUT.xlsx | OUT.txt]
                                  the scenes as a list for any tool or person with the script
                                  to break down; prints the text unless --out is given
  import-breakdown FILE ANSWER [--apply]
                                  reads the breakdown sent back (CSV or text), and says what
                                  it would add or why it can't; --apply saves it
";

/// Runs one of this module's commands, or `None` when `cmd` is not one of them.
pub fn run(cmd: &str, rest: &[String]) -> Option<Result<String, String>> {
    Some(match cmd {
        "revise" => revise_cmd(rest),
        "timeline" => timeline_cmd(rest),
        "call" => call_cmd(rest),
        "long-day" => long_day_cmd(rest),
        "locations" => locations_cmd(rest),
        "location" => location_cmd(rest),
        "sun" => sun_cmd(rest),
        "callsheet" => callsheet_cmd(rest),
        "turnaround" => turnaround_cmd(rest),
        "rest" => rest_cmd(rest),
        "lock" => lock_cmd(rest),
        "unlock" => unlock_cmd(rest),
        "drift" => drift_cmd(rest),
        "crew" => crew_cmd(rest),
        "day-crew" => day_crew_cmd(rest),
        "offsets" => offsets_cmd(rest),
        "directions" => directions_cmd(rest),
        "order-weights" => order_weights_cmd(rest),
        "rename-draft" => rename_draft_cmd(rest),
        "pin" => pin_cmd(rest),
        "suggest" => suggest_cmd(rest),
        "export-order" => export_order_cmd(rest),
        "import-order" => import_order_cmd(rest),
        "export-breakdown" => export_breakdown_cmd(rest),
        "import-breakdown" => import_breakdown_cmd(rest),
        _ => return None,
    })
}

/// The board (`--board`, the first by default) and the sub-board `--sub-board` names
/// (its first by default).
fn pick(s: &Schedule, args: &[String]) -> Result<(BoardId, SubBoardId), String> {
    let (b, first_sub) = first(s)?;
    match id_flag(args, "--sub-board")? {
        None => Ok((b, first_sub)),
        Some(id) => {
            let board = s.board(b).ok_or("the schedule has no board")?;
            if board.sub_boards.iter().any(|x| x.id == SubBoardId(id)) {
                Ok((b, SubBoardId(id)))
            } else {
                Err(format!("the board {:?} has no sub-board {id}", board.name))
            }
        }
    }
}

const VALUE_FLAGS: &[&str] = &["--sub-board", "--board", "--out", "--lines-per-page"];

fn args_of<'a>(args: &'a [String], usage: &str, n: usize) -> Result<Vec<&'a str>, String> {
    let p = positional(args, VALUE_FLAGS);
    if p.len() < n {
        return Err(format!("usage: method-schedule {usage}"));
    }
    Ok(p)
}

fn day_number(v: &str) -> Result<u32, String> {
    v.parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{v:?} is not a shoot day number"))
}

/// Lines a Fountain page from `--lines-per-page N` (40 to 70), else the default 56
/// (decision 195).
pub fn lines_per_page(args: &[String]) -> Result<u32, String> {
    use fountain::{LINES_PER_PAGE, MAX_LINES_PER_PAGE, MIN_LINES_PER_PAGE};
    let Some(i) = args.iter().position(|a| a == "--lines-per-page") else {
        return Ok(LINES_PER_PAGE);
    };
    let v = args.get(i + 1).ok_or("--lines-per-page needs a number")?;
    v.parse::<u32>()
        .ok()
        .filter(|n| (MIN_LINES_PER_PAGE..=MAX_LINES_PER_PAGE).contains(n))
        .ok_or_else(|| {
            format!("--lines-per-page is {MIN_LINES_PER_PAGE} to {MAX_LINES_PER_PAGE}, not {v:?}")
        })
}

/// Reads a script, with production tags when asked for (`.fdx` only); a Fountain one at
/// `lines` a page.
pub fn read_script(path: &str, tags: bool, lines: u32) -> Result<fountain::ImportedScript, String> {
    let text = read(path)?;
    if path.to_ascii_lowercase().ends_with(".mscenes") {
        // Storyteller's breakdown tags come with it; they are used only with tags asked
        // for (decision 253).
        method_schedule_format::mscenes::parse(&text).map_err(|e| format!("{path}: {e}"))
    } else if path.to_ascii_lowercase().ends_with(".fdx") {
        let r = if tags {
            fdx::parse_with_tags(&text)
        } else {
            fdx::parse(&text)
        };
        r.map_err(|e| format!("{path}: {e}"))
    } else if tags {
        Err(format!(
            "{path}: production tags come only from .fdx and .mscenes files"
        ))
    } else {
        Ok(fountain::parse_with(&text, lines))
    }
}

fn revise_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(
        args,
        "revise FILE SCRIPT [--tags] [--dry-run] [--lines-per-page N]",
        2,
    )?;
    let (path, script_path) = (p[0], p[1]);
    let tags = args.iter().any(|a| a == "--tags");
    let script = read_script(script_path, tags, lines_per_page(args)?)?;
    let mut s = load(path)?;
    let cast = s.cast_or_add();
    let r = revise(&mut s, &script, cast, tags, today()).map_err(|e| e.to_string())?;
    let text = revision_text(&s, &r);
    if args.iter().any(|a| a == "--dry-run") {
        return Ok(format!("{text}(dry run: nothing saved)\n"));
    }
    s.check().map_err(|e| e.to_string())?;
    save(path, &s)?;
    Ok(text)
}

fn timeline_cmd(args: &[String]) -> Result<String, String> {
    let usage = "timeline FILE [DAY] [--push] [--sub-board ID]";
    let p = args_of(args, usage, 1)?;
    let mut s = load(p[0])?;
    let only = p.get(1).map(|v| day_number(v)).transpose()?;
    let (b, sb) = pick(&s, args)?;
    if args.iter().any(|a| a == "--push") {
        let n = only.ok_or(format!("usage: method-schedule {usage}"))?;
        let past = past_wrap(&s, b, sb, n).map_err(|e| e.to_string())?;
        push_past_wrap(&mut s, b, sb, n, &past.strips).map_err(|e| e.to_string())?;
        save(p[0], &s)?;
        return Ok(format!(
            "{}\nMoved {}; the day breaks stayed.\n",
            past.text(),
            super::count(past.strips.len(), "strip")
        ));
    }
    let mut out = String::new();
    let all = timelines(&s, b, sb).map_err(|e| e.to_string())?;
    for t in &all {
        if only.is_some_and(|n| n != t.number) {
            continue;
        }
        let date = t.date.map_or(String::new(), |d| format!(" {d}"));
        let call = t.call.map_or("no call time".to_string(), |c| {
            format!("call {}", clock_text(c as i32))
        });
        out.push_str(&format!(
            "Day {}{date}: {call}, wrap {}, {} long",
            t.number,
            t.time_text(t.wrap),
            hours_text(t.length)
        ));
        if let Some(sun) = &t.sun {
            if let Sun::Times { rise, set } = sun.sun {
                out.push_str(&format!(
                    ", sunrise {} sunset {} at {}",
                    clock_text(rise),
                    clock_text(set),
                    sun.location
                ));
            }
        }
        out.push('\n');
        for e in &t.entries {
            let what = match &e.kind {
                EntryKind::Scene(id) => s.sheet(*id).map_or(String::new(), |h| {
                    format!(
                        "{} {} {} {}",
                        method_schedule_core::timeline::scene_name(h),
                        h.int_ext,
                        h.set,
                        h.time_of_day
                    )
                }),
                EntryKind::Banner(text) => format!("-- {text}"),
            };
            let untimed = if e.untimed { " (no shoot time)" } else { "" };
            out.push_str(&format!(
                "  {:>8} {:>8}  {what}{untimed}\n",
                t.time_text(e.start),
                t.time_text(e.end)
            ));
        }
        for w in &t.warnings {
            out.push_str(&format!("  ! {w}\n"));
        }
        let past = past_wrap_in(&s, b, sb, &all, t.number).map_err(|e| e.to_string())?;
        if !past.strips.is_empty() {
            out.push_str(&format!("  > {}\n", past.text()));
        }
    }
    if out.is_empty() {
        out.push_str("No shoot days.\n");
    }
    Ok(out)
}

/// The day break closing shoot day `n`.
fn day_break(s: &Schedule, b: BoardId, sb: SubBoardId, n: u32) -> Result<StripId, String> {
    let all = method_schedule_core::days::days(s, b, sb).map_err(|e| e.to_string())?;
    all.days
        .iter()
        .find(|d| d.number == n)
        .map(|d| d.break_id)
        .ok_or_else(|| {
            let have = super::count(all.days.len(), "shoot day");
            format!("the sub-board has {have}; no day {n}")
        })
}

fn call_cmd(args: &[String]) -> Result<String, String> {
    let usage = "call FILE DAY (TIME | --clear) [--sub-board ID]";
    let p = args_of(args, usage, 2)?;
    let mut s = load(p[0])?;
    let (b, sb) = pick(&s, args)?;
    let n = day_number(p[1])?;
    let day = day_break(&s, b, sb, n)?;
    let time = if args.iter().any(|a| a == "--clear") {
        None
    } else {
        let v = p.get(2).ok_or(format!("usage: method-schedule {usage}"))?;
        Some(parse_clock(v)?)
    };
    plan::set_call_time(&mut s, day, time).map_err(|e| e.to_string())?;
    save(p[0], &s)?;
    Ok(match time {
        Some(t) => format!("day {n} calls at {}\n", clock_text(t as i32)),
        None => format!("day {n} has no call time\n"),
    })
}

fn long_day_cmd(args: &[String]) -> Result<String, String> {
    let usage = "long-day FILE (HOURS | --default)";
    let p = args_of(args, usage, 1)?;
    let mut s = load(p[0])?;
    let m = if args.iter().any(|a| a == "--default") {
        None
    } else {
        Some(parse_hours(
            p.get(1).ok_or(format!("usage: method-schedule {usage}"))?,
        )?)
    };
    plan::set_long_day(&mut s, m).map_err(|e| e.to_string())?;
    save(p[0], &s)?;
    Ok(format!(
        "a day longer than {} is long\n",
        hours_text(s.plan.long_day())
    ))
}

fn locations_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "locations FILE", 1)?;
    let s = load(p[0])?;
    let mut names: Vec<String> = Vec::new();
    for h in &s.sheets {
        let n = h.location.trim();
        if !n.is_empty() && !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
            names.push(n.to_string());
        }
    }
    for l in &s.plan.locations {
        if !names.iter().any(|x| x.eq_ignore_ascii_case(&l.name)) {
            names.push(l.name.clone());
        }
    }
    let mut out = String::new();
    for n in names {
        let sheets = s
            .sheets
            .iter()
            .filter(|h| h.location.trim().eq_ignore_ascii_case(&n))
            .count();
        let at = s
            .plan
            .location(&n)
            .map_or("not on the map".to_string(), |l| {
                let dst = l
                    .daylight_saving
                    .map_or(String::new(), |r| format!(" ({} summer time)", r.label()));
                format!(
                    "{} {} UTC{}{dst}",
                    degrees_text(l.latitude),
                    degrees_text(l.longitude),
                    offset_text(l.utc_offset)
                )
            });
        out.push_str(&format!("{n:<28} {sheets:>4} sheets  {at}\n"));
    }
    if out.is_empty() {
        out.push_str("No sheet has a location.\n");
    }
    Ok(out)
}

fn location_cmd(args: &[String]) -> Result<String, String> {
    let usage =
        "location FILE NAME LAT LON [UTC_OFFSET] [--dst RULE] | location FILE NAME --remove";
    // Negative numbers are values here, not flags.
    let dst_at = args.iter().position(|a| a == "--dst");
    let p: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            *a != "--remove" && Some(*i) != dst_at && Some(*i) != dst_at.map(|d| d + 1)
        })
        .map(|(_, a)| a.as_str())
        .collect();
    if p.len() < 2 {
        return Err(format!("usage: method-schedule {usage}"));
    }
    let mut s = load(p[0])?;
    let name = p[1];
    if args.iter().any(|a| a == "--remove") {
        if !s.plan.remove_location(name) {
            return Err(format!("{name:?} is not on the map"));
        }
        save(p[0], &s)?;
        return Ok(format!("{name} is off the map\n"));
    }
    if p.len() < 4 {
        return Err(format!("usage: method-schedule {usage}"));
    }
    let lat = parse_degrees(p[2], 90)?;
    let lon = parse_degrees(p[3], 180)?;
    // Without an offset, the sun's own: an hour for every 15 degrees.
    let offset = match p.get(4) {
        Some(v) => parse_offset(v)?,
        None => ((lon as i64 * 60 / 15 / 1_000_000) as i32 / 60) * 60,
    };
    // Without --dst, the rule the location had stays (decision 193).
    let daylight_saving = match dst_at {
        Some(i) => parse_daylight_saving(
            args.get(i + 1)
                .ok_or(format!("usage: method-schedule {usage}"))?,
        )?,
        None => s.plan.location(name).and_then(|l| l.daylight_saving),
    };
    // Periods of its own offset (decision 244) are kept as they were.
    let periods = s
        .plan
        .location(name)
        .map_or_else(Vec::new, |l| l.periods.clone());
    s.plan
        .set_location(GeoLocation {
            name: name.to_string(),
            latitude: lat,
            longitude: lon,
            utc_offset: offset,
            daylight_saving,
            periods,
        })
        .map_err(|e| e.to_string())?;
    save(p[0], &s)?;
    let dst = daylight_saving.map_or(String::new(), |r| format!(", {} summer time", r.label()));
    Ok(format!(
        "{name} at {} {}, UTC{}{dst}\n",
        degrees_text(lat),
        degrees_text(lon),
        offset_text(offset)
    ))
}

fn sun_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "sun FILE [--sub-board ID]", 1)?;
    let s = load(p[0])?;
    let (b, sb) = pick(&s, args)?;
    let mut out = String::new();
    for t in timelines(&s, b, sb).map_err(|e| e.to_string())? {
        let Some(date) = t.date else { continue };
        let line = match &t.sun {
            None => "no located scene".to_string(),
            Some(x) => match x.sun {
                Sun::Times { rise, set } => format!(
                    "sunrise {} sunset {} at {}",
                    clock_text(rise),
                    clock_text(set),
                    x.location
                ),
                Sun::AlwaysUp => format!("the sun stays up at {}", x.location),
                Sun::AlwaysDown => format!("the sun does not rise at {}", x.location),
            },
        };
        out.push_str(&format!("Day {:>3} {date}  {line}\n", t.number));
    }
    if out.is_empty() {
        out.push_str("No dated shoot days: set a start date.\n");
    }
    Ok(out)
}

fn callsheet_cmd(args: &[String]) -> Result<String, String> {
    let usage = "callsheet FILE DAY [--csv] [--out OUT] [--sub-board ID]";
    let p = args_of(args, usage, 2)?;
    let s = load(p[0])?;
    let (b, sb) = pick(&s, args)?;
    let c = call_sheet(&s, b, sb, day_number(p[1])?).map_err(|e| e.to_string())?;
    let bytes = if args.iter().any(|a| a == "--csv") {
        cs::to_csv(&c)
    } else {
        cs::to_json(&c).into_bytes()
    };
    match flag(args, "--out") {
        Some(out) => {
            write_bytes(out, &bytes)?;
            Ok(format!("wrote {out}\n"))
        }
        None => String::from_utf8(bytes).map_err(|e| e.to_string()),
    }
}

fn turnaround_cmd(args: &[String]) -> Result<String, String> {
    let usage = "turnaround FILE CATEGORY (HOURS | --clear)";
    let p = args_of(args, usage, 2)?;
    let mut s = load(p[0])?;
    let cat = s
        .category_named(p[1])
        .ok_or_else(|| format!("no category {:?}", p[1]))?;
    let m = if args.iter().any(|a| a == "--clear") {
        None
    } else {
        Some(parse_hours(
            p.get(2).ok_or(format!("usage: method-schedule {usage}"))?,
        )?)
    };
    plan::set_turnaround(&mut s, cat, m).map_err(|e| e.to_string())?;
    save(p[0], &s)?;
    Ok(match m {
        Some(m) => format!("{} rests {} at least\n", p[1], hours_text(m)),
        None => format!("{} has no turnaround minimum\n", p[1]),
    })
}

fn rest_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "rest FILE [--board NAME]", 1)?;
    let s = load(p[0])?;
    let b = first(&s)?.0;
    if s.plan.turnarounds.is_empty() {
        return Ok("No category has a turnaround minimum.\n".to_string());
    }
    let r = rest_report(&s, b).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for x in &r.short {
        out.push_str(&format!("{}\n", x.text));
    }
    if r.short.is_empty() {
        out.push_str("Every rest meets its turnaround.\n");
    }
    if r.unchecked > 0 {
        out.push_str(&format!(
            "{} work days were not checked: they need a date and a call time.\n",
            r.unchecked
        ));
    }
    Ok(out)
}

fn lock_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "lock FILE NAME", 2)?;
    let mut s = load(p[0])?;
    let (b, _) = first(&s)?;
    lock(&mut s, b, p[1], today()).map_err(|e| e.to_string())?;
    let n = s.plan.lock(p[1]).map_or(0, |l| l.scenes.len());
    save(p[0], &s)?;
    Ok(format!("locked {n} scheduled scenes as {:?}\n", p[1]))
}

fn unlock_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "unlock FILE NAME", 2)?;
    let mut s = load(p[0])?;
    unlock(&mut s, p[1]).map_err(|e| e.to_string())?;
    save(p[0], &s)?;
    Ok(format!("deleted the lock {:?}\n", p[1]))
}

fn drift_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "drift FILE NAME", 2)?;
    let s = load(p[0])?;
    let d = drift(&s, p[1]).map_err(|e| e.to_string())?;
    Ok(drift_text(&s, &d))
}

fn pin_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "pin FILE STRIP... [--unpin]", 2)?;
    let mut s = load(p[0])?;
    let ids = p[1..]
        .iter()
        .map(|v| {
            v.parse::<u32>()
                .map(StripId)
                .map_err(|_| format!("{v:?}: not a strip id"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let on = !args.iter().any(|a| a == "--unpin");
    let n = plan::set_pinned(&mut s, &ids, on).map_err(|e| e.to_string())?;
    save(p[0], &s)?;
    Ok(format!(
        "{} {n} strip(s)\n",
        if on { "pinned" } else { "unpinned" }
    ))
}

/// The arguments without `flags` and the value after each of `valued`. Negative numbers
/// stay values here, where a crew offset can be one.
fn plain<'a>(args: &'a [String], flags: &[&str], valued: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if valued.contains(&a.as_str()) {
            it.next();
        } else if !flags.contains(&a.as_str()) {
            out.push(a.as_str());
        }
    }
    out
}

fn crew_cmd(args: &[String]) -> Result<String, String> {
    let usage = "crew FILE [DEPARTMENT (OFFSET | --remove)]";
    let p = plain(args, &["--remove"], &[]);
    let file = p.first().ok_or(format!("usage: method-schedule {usage}"))?;
    let mut s = load(file)?;
    let Some(department) = p.get(1) else {
        let mut out = String::new();
        for c in &s.plan.crew_calls {
            out.push_str(&format!(
                "{}  {}\n",
                c.department,
                plan::crew_offset_text(c.offset)
            ));
        }
        return Ok(if out.is_empty() {
            "no crew calls set\n".to_string()
        } else {
            out
        });
    };
    let offset = if args.iter().any(|a| a == "--remove") {
        None
    } else {
        let v = p.get(2).ok_or(format!("usage: method-schedule {usage}"))?;
        Some(plan::parse_crew_offset(v)?)
    };
    plan::set_crew_call(&mut s, department, offset).map_err(|e| e.to_string())?;
    save(file, &s)?;
    Ok(match offset {
        Some(o) => format!("{department}: {}\n", plan::crew_offset_words(o)),
        None => format!("{department}: no call of its own\n"),
    })
}

fn day_crew_cmd(args: &[String]) -> Result<String, String> {
    let usage = "day-crew FILE DAY DEPARTMENT (OFFSET | off | --remove) [--sub-board ID]";
    let p = plain(args, &["--remove"], &["--sub-board", "--board"]);
    if p.len() < 3 {
        return Err(format!("usage: method-schedule {usage}"));
    }
    let mut s = load(p[0])?;
    let (b, sb) = pick(&s, args)?;
    let n: u32 = p[1]
        .parse()
        .map_err(|_| format!("{:?} is not a shoot day number", p[1]))?;
    let day = method_schedule_core::days::days(&s, b, sb)
        .map_err(|e| e.to_string())?
        .days
        .iter()
        .find(|d| d.number == n)
        .map(|d| d.break_id)
        .ok_or(format!("there is no shoot day {n}"))?;
    if p.get(3).is_some_and(|v| v.eq_ignore_ascii_case("off")) {
        plan::set_day_crew_off(&mut s, day, p[2]).map_err(|e| e.to_string())?;
        save(p[0], &s)?;
        return Ok(format!("{} on day {n}: not called\n", p[2]));
    }
    let offset = if args.iter().any(|a| a == "--remove") {
        None
    } else {
        let v = p.get(3).ok_or(format!("usage: method-schedule {usage}"))?;
        Some(plan::parse_crew_offset(v)?)
    };
    plan::set_day_crew_call(&mut s, day, p[2], offset).map_err(|e| e.to_string())?;
    save(p[0], &s)?;
    Ok(match offset {
        Some(o) => format!("{} on day {n}: {}\n", p[2], plan::crew_offset_words(o)),
        None => format!("{} on day {n}: follows the every-day call\n", p[2]),
    })
}

fn offsets_cmd(args: &[String]) -> Result<String, String> {
    let usage = "offsets FILE NAME TEXT";
    let [file, name, text] = args else {
        return Err(format!("usage: method-schedule {usage}"));
    };
    let mut s = load(file)?;
    let Some(l) = s.plan.location(name).cloned() else {
        return Err(format!("{name:?} is not on the map"));
    };
    let periods = plan::parse_offset_periods(text)?;
    s.plan
        .set_location(GeoLocation { periods, ..l })
        .map_err(|e| e.to_string())?;
    save(file, &s)?;
    let now = s.plan.location(name).map_or(&[][..], |l| &l.periods);
    Ok(if now.is_empty() {
        format!("{name} has no dates of its own offset\n")
    } else {
        format!("{name}: {}\n", plan::offset_periods_text(now))
    })
}

fn directions_cmd(args: &[String]) -> Result<String, String> {
    let usage = "directions FILE NAME [--address TEXT] [--directions TEXT] [--map PATH | --no-map]";
    let p = plain(args, &["--no-map"], &["--address", "--directions", "--map"]);
    let [file, name] = p[..] else {
        return Err(format!("usage: method-schedule {usage}"));
    };
    let mut s = load(file)?;
    let old = s.plan.location_guide(name).cloned().unwrap_or_default();
    let value = |f: &str| flag(args, f).map(str::to_string);
    let map = if args.iter().any(|a| a == "--no-map") {
        None
    } else {
        value("--map").or(old.map)
    };
    s.plan
        .set_location_guide(plan::LocationGuide {
            name: name.to_string(),
            address: value("--address").unwrap_or(old.address),
            directions: value("--directions").unwrap_or(old.directions),
            map,
        })
        .map_err(|e| e.to_string())?;
    save(file, &s)?;
    Ok(match s.plan.location_guide(name) {
        Some(g) => format!(
            "{name}: {}; {}; map {}\n",
            if g.address.is_empty() {
                "no address"
            } else {
                &g.address
            },
            if g.directions.is_empty() {
                "no directions"
            } else {
                &g.directions
            },
            g.map.as_deref().unwrap_or("none")
        ),
        None => format!("{name} has no directions\n"),
    })
}

fn order_weights_cmd(args: &[String]) -> Result<String, String> {
    let usage = "order-weights FILE [A,B,C,D,E | --default]";
    let p = plain(args, &["--default"], &[]);
    let file = p.first().ok_or(format!("usage: method-schedule {usage}"))?;
    let mut s = load(file)?;
    let reset = args.iter().any(|a| a == "--default");
    if reset || p.len() > 1 {
        let w = if reset {
            None
        } else {
            let v: Vec<u32> = p[1]
                .split(',')
                .map(|x| {
                    x.trim()
                        .parse()
                        .map_err(|_| format!("{x:?} is not a whole number"))
                })
                .collect::<Result<_, String>>()?;
            let v: [u32; 5] = v
                .try_into()
                .map_err(|_| "give all five weights".to_string())?;
            Some(plan::OrderWeights::from_values(v))
        };
        s.plan.set_order_weights(w).map_err(|e| e.to_string())?;
        save(file, &s)?;
    }
    let w = s.plan.order_weights();
    Ok(format!(
        "an actor's day {}, a location change {}, a day and night switch {}, a red flag clash {}, an hour past the long day {}\n",
        w.cast_day, w.location_change, w.day_night_switch, w.red_flag_clash, w.long_day_hour
    ))
}

fn rename_draft_cmd(args: &[String]) -> Result<String, String> {
    let [file, color, name] = args else {
        return Err("usage: method-schedule rename-draft FILE COLOR NAME".to_string());
    };
    let mut s = load(file)?;
    s.plan
        .rename_draft(color, name)
        .map_err(|e| e.to_string())?;
    save(file, &s)?;
    Ok(format!("the {color} draft is now {}\n", name.trim()))
}

fn suggest_cmd(args: &[String]) -> Result<String, String> {
    let p = args_of(args, "suggest FILE [--apply] [--sub-board ID]", 1)?;
    let mut s = load(p[0])?;
    let (b, sb) = pick(&s, args)?;
    let sug = suggest(&s, b, sb).map_err(|e| e.to_string())?;
    let mut out = suggestion_text(&sug);
    if args.iter().any(|a| a == "--apply") {
        apply(&mut s, &sug).map_err(|e| e.to_string())?;
        save(p[0], &s)?;
        out.push_str("Saved the new order.\n");
    } else {
        out.push_str("Nothing changed; --apply saves this order.\n");
    }
    Ok(out)
}

fn export_order_cmd(args: &[String]) -> Result<String, String> {
    use method_schedule_format::{export::xlsx, order_file};
    let p = args_of(
        args,
        "export-order FILE [--out OUT.xlsx | OUT.txt] [--boneyard] [--sub-board ID]",
        1,
    )?;
    let s = load(p[0])?;
    let (b, sb) = pick(&s, args)?;
    let boneyard = args.iter().any(|a| a == "--boneyard");
    let Some(out) = flag(args, "--out") else {
        if args.iter().any(|a| a == "--out") {
            return Err("--out needs a file name".to_string());
        }
        return order_file::text(&s, b, sb, boneyard).map_err(|e| e.to_string());
    };
    let lower = out.to_ascii_lowercase();
    let bytes = if lower.ends_with(".xlsx") {
        let wb = order_file::workbook(&s, b, sb, boneyard).map_err(|e| e.to_string())?;
        xlsx::write(&wb).map_err(|e| e.to_string())?
    } else if lower.ends_with(".txt") {
        order_file::text(&s, b, sb, boneyard)
            .map_err(|e| e.to_string())?
            .into_bytes()
    } else {
        return Err("--out ends in .xlsx or .txt".to_string());
    };
    super::write_bytes(out, &bytes)?;
    Ok(format!("wrote {out}\n"))
}

fn import_order_cmd(args: &[String]) -> Result<String, String> {
    use method_schedule_core::order;
    let p = args_of(
        args,
        "import-order FILE ANSWER [--apply] [--sub-board ID]",
        2,
    )?;
    let mut s = load(p[0])?;
    let (b, sb) = pick(&s, args)?;
    let bytes = read_answer(p[1])?;
    let rows =
        method_schedule_format::order_file::parse(&bytes).map_err(|e| format!("{}: {e}", p[1]))?;
    let new = order::plan(&s, b, sb, &rows)
        .map_err(|e| e.to_string())?
        .map_err(|no| {
            format!(
                "{}: this order can't be used, so nothing was changed.\n{}",
                p[1],
                no.lines().join("\n")
            )
        })?;
    let w = s.plan.order_weights();
    let mut out = format!(
        "{} scenes over {} days: {} would change day ({} from the Boneyard).\n",
        new.days.iter().map(Vec::len).sum::<usize>() + new.unscheduled.len(),
        new.days.len(),
        new.moved,
        new.from_boneyard
    );
    for (name, a, z) in [
        (
            "Shoot days",
            new.before.shoot_days.into(),
            new.after.shoot_days.into(),
        ),
        (
            "Cast work days",
            new.before.cast_days.into(),
            new.after.cast_days.into(),
        ),
        (
            "Red flag clashes",
            new.before.red_flag_clashes.into(),
            new.after.red_flag_clashes.into(),
        ),
        ("Cost", new.before.cost(&w), new.after.cost(&w)),
    ] {
        out.push_str(&format!("  {name:<20} {a:>5} -> {z}\n"));
    }
    for x in &new.warnings {
        out.push_str(&format!("{x}\n"));
    }
    if args.iter().any(|a| a == "--apply") {
        order::apply(&mut s, &new).map_err(|e| e.to_string())?;
        save(p[0], &s)?;
        out.push_str("Saved the new order.\n");
    } else {
        out.push_str("Nothing changed; --apply saves this order.\n");
    }
    Ok(out)
}

/// An answer's bytes, when it's a likely size.
fn read_answer(path: &str) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{path}: {e}"))?
        .len();
    if size > method_schedule_format::answer::MAX_BYTES as u64 {
        return Err(format!("{path}: too big to be an answer"));
    }
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

fn export_breakdown_cmd(args: &[String]) -> Result<String, String> {
    use method_schedule_format::{breakdown_file, export::xlsx};
    let p = args_of(args, "export-breakdown FILE [--out OUT.xlsx | OUT.txt]", 1)?;
    let s = load(p[0])?;
    let Some(out) = flag(args, "--out") else {
        if args.iter().any(|a| a == "--out") {
            return Err("--out needs a file name".to_string());
        }
        return Ok(breakdown_file::text(&s));
    };
    let lower = out.to_ascii_lowercase();
    let bytes = if lower.ends_with(".xlsx") {
        xlsx::write(&breakdown_file::workbook(&s)).map_err(|e| e.to_string())?
    } else if lower.ends_with(".txt") {
        breakdown_file::text(&s).into_bytes()
    } else {
        return Err("--out ends in .xlsx or .txt".to_string());
    };
    super::write_bytes(out, &bytes)?;
    Ok(format!("wrote {out}\n"))
}

fn import_breakdown_cmd(args: &[String]) -> Result<String, String> {
    use method_schedule_core::breakdown;
    let p = args_of(args, "import-breakdown FILE ANSWER [--apply]", 2)?;
    let mut s = load(p[0])?;
    let bytes = read_answer(p[1])?;
    let rows = method_schedule_format::breakdown_file::parse(&bytes)
        .map_err(|e| format!("{}: {e}", p[1]))?;
    let new = breakdown::plan(&s, &rows)
        .map_err(|e| e.to_string())?
        .map_err(|no| {
            format!(
                "{}: this breakdown can't be used, so nothing was changed.\n{}",
                p[1],
                no.join("\n")
            )
        })?;
    let mut out = if new.tags == 0 && !new.gains.is_empty() {
        format!(
            "No new elements; how many there are would change in {} scenes.\n",
            new.gains.len()
        )
    } else {
        format!(
            "{} scenes would gain {} elements; {} rows are there already.\n",
            new.gains.len(),
            new.tags,
            new.already
        )
    };
    for w in &new.warnings {
        out.push_str(&format!("{w}\n"));
    }
    for c in &new.new_categories {
        out.push_str(&format!("New category: {c}\n"));
    }
    for (c, names) in &new.new_elements {
        out.push_str(&format!("New in {c}: {}\n", names.join(", ")));
    }
    for c in &new.close {
        out.push_str(&format!("Check: {c}\n"));
    }
    for g in &new.gains {
        out.push_str(&format!("  {}: {}\n", g.scene, g.lines.join("; ")));
    }
    if new.gains.is_empty() {
        out.push_str("Nothing to add.\n");
    } else if args.iter().any(|a| a == "--apply") {
        breakdown::apply(&mut s, &rows)
            .map_err(|e| e.to_string())?
            .map_err(|no| no.join("\n"))?;
        save(p[0], &s)?;
        out.push_str("Saved the breakdown.\n");
    } else {
        out.push_str("Nothing changed; --apply saves this.\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::run as run_cli;

    /// The list out, its board's own order back, then one day's scenes moved.
    #[test]
    fn an_order_goes_out_and_comes_back() {
        let dir = std::env::temp_dir().join(format!("ms-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |n: &str| dir.join(n).to_string_lossy().into_owned();
        let f = at("fs.mtsc");
        run(&["sample", "--field-station", &f]).unwrap();
        let before = std::fs::read(&f).unwrap();
        for out in ["list.xlsx", "list.txt"] {
            run(&["export-order", &f, "--out", &at(out)]).unwrap();
        }
        assert!(run(&["export-order", &f, "--out", &at("list.pdf")]).is_err());
        let list = run(&["export-order", &f]).unwrap();
        assert_eq!(list, std::fs::read_to_string(at("list.txt")).unwrap());
        assert!(run(&["import-order", &f, &at("list.txt")])
            .unwrap_err()
            .contains("Method Schedule made"));
        assert!(run(&["import-order", &f, &at("list.xlsx")])
            .unwrap_err()
            .contains("CSV"));
        // Every scene, five a day, as a tool might answer.
        let keys: Vec<&str> = list
            .split("\nSCENES\n")
            .nth(1)
            .unwrap()
            .lines()
            .map_while(|l| l.split(',').next().filter(|k| !k.is_empty()))
            .skip(1)
            .collect();
        assert_eq!(keys.len(), 90);
        let answer: String = keys
            .iter()
            .enumerate()
            .map(|(i, k)| format!("{k},{}\n", i / 5 + 1))
            .collect();
        let a = at("answer.csv");
        std::fs::write(&a, format!("Strip ID,Day\n{answer}")).unwrap();
        let said = run(&["import-order", &f, &a]).unwrap();
        assert!(said.contains("90 scenes over 18 days"), "{said}");
        assert_eq!(
            std::fs::read(&f).unwrap(),
            before,
            "a preview writes nothing"
        );
        run(&["import-order", &f, &a, "--apply"]).unwrap();
        run(&["check", &f]).unwrap();
        assert!(run(&["import-order", &f, &a])
            .unwrap()
            .contains(" 0 would change day"));
        // One left out: refused by name, nothing written.
        let now = std::fs::read(&f).unwrap();
        std::fs::write(
            &a,
            format!("Strip ID,Day\n{}", answer.split_once('\n').unwrap().1),
        )
        .unwrap();
        let no = run(&["import-order", &f, &a, "--apply"]).unwrap_err();
        assert!(no.contains("Missing (1)") && no.contains(keys[0]), "{no}");
        assert_eq!(std::fs::read(&f).unwrap(), now);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_breakdown_goes_out_and_comes_back() {
        let dir = std::env::temp_dir().join(format!("ms-breakdown-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |n: &str| dir.join(n).to_string_lossy().into_owned();
        let f = at("fs.mtsc");
        run(&["sample", "--field-station", &f]).unwrap();
        let before = std::fs::read(&f).unwrap();
        for out in ["list.xlsx", "list.txt"] {
            run(&["export-breakdown", &f, "--out", &at(out)]).unwrap();
        }
        assert!(run(&["export-breakdown", &f, "--out", &at("list.pdf")]).is_err());
        let list = run(&["export-breakdown", &f]).unwrap();
        assert_eq!(list, std::fs::read_to_string(at("list.txt")).unwrap());
        assert!(run(&["import-breakdown", &f, &at("list.txt")]).is_err());
        let scenes = list.split("\nSCENES\n").nth(1).unwrap();
        let key = scenes.lines().nth(1).unwrap().split(',').next().unwrap();
        let a = at("answer.csv");
        let head = "Scene ID,Category,Element,Quantity";
        std::fs::write(&a, format!("{head}\n{key},Hand props,ZTEST LAMP,3\n")).unwrap();
        let said = run(&["import-breakdown", &f, &a]).unwrap();
        assert!(said.contains("Hand props: ZTEST LAMP x3"), "{said}");
        assert_eq!(std::fs::read(&f).unwrap(), before, "a look writes nothing");
        run(&["import-breakdown", &f, &a, "--apply"]).unwrap();
        run(&["check", &f]).unwrap();
        let now = std::fs::read(&f).unwrap();
        assert!(run(&["import-breakdown", &f, &a, "--apply"])
            .unwrap()
            .contains("Nothing to add"));
        std::fs::write(&a, format!("{head}\nC999999,Hand props,LAMP,\n")).unwrap();
        let no = run(&["import-breakdown", &f, &a, "--apply"]).unwrap_err();
        assert!(no.contains("C999999"), "{no}");
        assert_eq!(std::fs::read(&f).unwrap(), now);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn run(args: &[&str]) -> Result<String, String> {
        run_cli(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn the_plan_setters_work_end_to_end() {
        let dir = std::env::temp_dir().join(format!("ms-setters-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.mtsc");
        let f = file.to_str().unwrap();
        let _ = std::fs::remove_file(&file);
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/scripts/harbor-light.fountain"
        );
        run(&["import", script, "--into", f]).unwrap();
        run(&["schedule", f]).unwrap();
        run(&["breaks", f, "--pages", "5"]).unwrap();
        // Crew calls, every day and for one day; a negative offset is a value.
        assert!(run(&["crew", f, "Camera", "-1:30"])
            .unwrap()
            .contains("1:30 before"));
        assert!(run(&["crew", f]).unwrap().contains("Camera  -1:30"));
        assert!(run(&["day-crew", f, "1", "Stunts", "+0:45"])
            .unwrap()
            .contains("day 1"));
        assert!(run(&["day-crew", f, "99", "Stunts", "0"]).is_err());
        run(&["day-crew", f, "1", "Stunts", "--remove"]).unwrap();
        assert!(run(&["day-crew", f, "1", "Camera", "off"])
            .unwrap()
            .contains("not called"));
        assert!(run(&["day-crew", f, "1", "Stunts", "off"]).is_err());
        run(&["day-crew", f, "1", "Camera", "--remove"]).unwrap();
        run(&["crew", f, "Camera", "--remove"]).unwrap();
        assert!(run(&["crew", f]).unwrap().contains("no crew calls"));
        // Offsets need a location on the map, and read back.
        assert!(run(&["offsets", f, "Pier", "2027-02-07 +00:00"]).is_err());
        run(&["location", f, "Pier", "34.05", "-118.24", "-7"]).unwrap();
        let t = run(&["offsets", f, "Pier", "2027-02-07 to 2027-03-14 +00:00"]).unwrap();
        assert!(t.contains("2027-02-07"), "{t}");
        assert!(run(&["offsets", f, "Pier", ""])
            .unwrap()
            .contains("no dates"));
        // Directions: each part alone, the others kept, nothing left takes them off.
        run(&["directions", f, "Pier", "--address", "1 Harbor Road"]).unwrap();
        let t = run(&["directions", f, "Pier", "--map", "images/pier.png"]).unwrap();
        assert!(
            t.contains("1 Harbor Road") && t.contains("images/pier.png"),
            "{t}"
        );
        assert!(run(&["directions", f, "Pier", "--no-map"])
            .unwrap()
            .contains("map none"));
        assert!(run(&["directions", f, "Pier", "--map", "notes.txt"]).is_err());
        let t = run(&["directions", f, "Pier", "--address", ""]).unwrap();
        assert!(t.contains("has no directions"), "{t}");
        // Weights: read, set, refused, back to the defaults.
        assert!(run(&["order-weights", f])
            .unwrap()
            .contains("an actor's day 4"));
        assert!(run(&["order-weights", f, "9,3,1,20,5"])
            .unwrap()
            .contains("an actor's day 9"));
        assert!(run(&["order-weights", f, "1,2"]).is_err());
        assert!(run(&["order-weights", f, "1001,3,1,20,5"]).is_err());
        assert!(run(&["order-weights", f, "--default"])
            .unwrap()
            .contains("an actor's day 4"));
        // A draft to rename; none by that color, or a name taken, is refused.
        assert!(run(&["rename-draft", f, "Blue", "Teal"]).is_err());
        let mut s = super::super::load(f).unwrap();
        for color in ["Blue", "Pink"] {
            s.plan.drafts.push(method_schedule_core::plan::Draft {
                color: color.to_string(),
                date: None,
                changed: Vec::new(),
                added: Vec::new(),
                omitted: Vec::new(),
            });
        }
        super::super::save(f, &s).unwrap();
        assert!(run(&["rename-draft", f, "Blue", "pink"]).is_err());
        assert!(run(&["rename-draft", f, "Blue", "Teal"])
            .unwrap()
            .contains("now Teal"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_beyond_commands_work_end_to_end() {
        let dir = std::env::temp_dir().join(format!("ms-beyond-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s.mtsc");
        let f = file.to_str().unwrap();
        let _ = std::fs::remove_file(&file);
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/scripts/harbor-light.fountain"
        );
        run(&["import", script, "--into", f]).unwrap();
        run(&["schedule", f]).unwrap();
        run(&["start", f, "2027-03-01"]).unwrap();
        run(&["breaks", f, "--pages", "5"]).unwrap();
        assert!(run(&["call", f, "1", "7:00"]).unwrap().contains("07:00"));
        let t = run(&["timeline", f, "1"]).unwrap();
        assert!(t.starts_with("Day 1 2027-03-01: call 07:00"), "{t}");
        // Seven hours a scene: day 1 runs past its 19:00 wrap, and --push moves the rest
        // of it to day 2 (decision 192).
        let mut s = super::super::load(f).unwrap();
        for h in &mut s.sheets {
            h.shoot_time = Some(method_schedule_core::model::Minutes(420));
        }
        super::super::save(f, &s).unwrap();
        let t = run(&["timeline", f, "1"]).unwrap();
        assert!(
            t.contains("  > ") && t.contains("past 19:00 on day 1"),
            "{t}"
        );
        // Day 1 is the last day, so nothing moves until a day break follows it.
        assert!(run(&["timeline", f, "1", "--push"])
            .unwrap_err()
            .contains("the last shoot day"));
        let sub = Some(s.boards[0].sub_boards[0].id);
        let at = method_schedule_core::model::Place {
            sub_board: sub,
            index: usize::MAX,
        };
        let b = s.boards[0].id;
        s.insert_strip(b, method_schedule_core::model::StripKind::DayBreak, at)
            .unwrap();
        super::super::save(f, &s).unwrap();
        let m = run(&["timeline", f, "1", "--push"]).unwrap();
        assert!(m.contains("They would move to the start of day 2."), "{m}");
        assert!(m.contains("; the day breaks stayed."), "{m}");
        assert!(!run(&["timeline", f, "1"]).unwrap().contains("  > "));
        assert!(run(&["timeline", f, "1", "--push"]).is_err());
        assert!(run(&["timeline", f, "--push"]).is_err());
        assert!(run(&["location", f, "Harbor", "41.5", "-70.6", "-5"])
            .unwrap()
            .contains("UTC-05:00"));
        assert!(run(&["locations", f]).unwrap().contains("Harbor"));
        // A daylight saving rule (decision 193): kept when --dst is left out.
        assert!(run(&[
            "location",
            f,
            "Harbor",
            "41.5",
            "-70.6",
            "-5",
            "--dst",
            "us_canada"
        ])
        .unwrap()
        .ends_with("UTC-05:00, US and Canada summer time\n"));
        assert!(run(&["location", f, "Harbor", "41.5", "-70.6", "-5"])
            .unwrap()
            .contains("US and Canada summer time"));
        assert!(run(&["locations", f])
            .unwrap()
            .contains("UTC-05:00 (US and Canada summer time)"));
        assert!(run(&["location", f, "Harbor", "41.5", "-70.6", "--dst", "mars"]).is_err());
        assert!(
            !run(&["location", f, "Harbor", "41.5", "-70.6", "-5", "--dst", "none"])
                .unwrap()
                .contains("summer")
        );
        assert!(run(&["sun", f]).unwrap().starts_with("Day   1 2027-03-01"));
        let j = run(&["callsheet", f, "1"]).unwrap();
        assert!(j.contains("\"format\": \"method-schedule-callsheet\""));
        assert!(run(&["callsheet", f, "1", "--csv"])
            .unwrap()
            .starts_with("\u{feff}Field,Value"));
        assert!(run(&["turnaround", f, "Cast", "12"])
            .unwrap()
            .contains("12:00"));
        run(&["rest", f]).unwrap();
        assert!(run(&["lock", f, "White"]).unwrap().starts_with("locked"));
        assert!(run(&["drift", f, "White"])
            .unwrap()
            .contains("No actor's days changed"));
        let sug = run(&["suggest", f]).unwrap();
        assert!(sug.contains("Cast work days"), "{sug}");
        run(&["suggest", f, "--apply"]).unwrap();
        run(&["drift", f, "White"]).unwrap();
        let r = run(&["revise", f, script, "--dry-run"]).unwrap();
        assert!(r.contains("0 new, 0 omitted"), "{r}");
        assert!(run(&["revise", f, script, "--tags"]).is_err());
        run(&["unlock", f, "White"]).unwrap();
        assert!(run(&["long-day", f, "10:30"]).unwrap().contains("10:30"));
        run(&["check", f]).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
