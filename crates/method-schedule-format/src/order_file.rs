//! The scene list a person hands to a tool or a colleague to work out a shooting order, and
//! the answer read back (decision 254; `method_schedule_core::order`).
//!
//! Out: a workbook ([`workbook`]) or one plain text file ([`text`]), each with a short note
//! saying what to send back, the scenes, the dates people and things can't work, and the
//! date of each shoot day. No synopsis, notes or contact details: the list may go to anyone.
//!
//! Back: a table of `Strip ID` and `Day`, read by [`parse`] from a CSV file or pasted text
//! (a chat's answer, with words around it, a fenced block or a Markdown table). It reads
//! nothing else, and trusts none of it.

use method_schedule_core::model::{BoardId, Error, RedFlagDates, Schedule, SubBoardId};
use method_schedule_core::order::{self, OffLine, Row, SceneLine};
use method_schedule_core::plan::hours_text;
use method_schedule_core::Date;

use crate::answer::{self, Column};
use crate::export::csv::{self, Delimiter};
use crate::export::{Cell, Sheet, Workbook};

/// How many shoot dates past the sub-board's own days the list gives, for an order that
/// takes more.
const MORE_DATES: u32 = 30;

/// The two columns the answer must have, as the list names them.
pub const KEY: &str = "Strip ID";
pub const DAY: &str = "Day";
/// Everything the list says.
struct Parts {
    title: String,
    sub_board: String,
    lines: Vec<SceneLine>,
    off: Vec<OffLine>,
    dates: Vec<(u32, Date)>,
    long_day: u32,
}

fn parts(s: &Schedule, board: BoardId, sub: SubBoardId, boneyard: bool) -> Result<Parts, Error> {
    let lines = order::scenes(s, board, sub, boneyard)?;
    Ok(Parts {
        title: s.title.clone(),
        sub_board: s
            .board(board)
            .and_then(|b| b.sub_boards.iter().find(|x| x.id == sub))
            .map(|x| x.name.clone())
            .unwrap_or_default(),
        off: order::off_dates(s, &lines),
        dates: order::shoot_dates(s, board, sub, MORE_DATES)?,
        long_day: s.plan.long_day(),
        lines,
    })
}

/// The note: what this is and what to send back.
fn note(p: &Parts) -> Vec<String> {
    let mut out = vec![
        format!("A shooting order, please, for {} ({}).", p.title.trim(), p.sub_board.trim()),
        String::new(),
        "The Scenes table lists every scene to shoot. Work out which shoot day each one goes on, and in what order.".into(),
        String::new(),
        "WHAT TO SEND BACK".into(),
        format!("A CSV table with two columns, {KEY} and {DAY}, one row for each scene, in shooting order:"),
        String::new(),
    ];
    let example: Vec<&SceneLine> = p.lines.iter().take(3).collect();
    out.push(format!("{KEY},{DAY}"));
    for (i, l) in example.iter().enumerate() {
        out.push(format!(
            "{},{}",
            order::key(l.strip),
            if i < 2 { 1 } else { 2 }
        ));
    }
    out.extend([
        String::new(),
        "RULES".into(),
        format!("- Use every {KEY} in the Scenes table exactly once. Add none and leave none out."),
        "- Number the days 1, 2, 3 and so on, with none left out.".into(),
        "- A scene marked Stay keeps the day it is on now.".into(),
    ]);
    if !p.dates.is_empty() {
        out.push("- The Shoot dates table has each day's date.".into());
    }
    if !p.off.is_empty() {
        out.push("- The Unavailable table has dates when someone or something in a scene can't work (hard) or would rather not (soft).".into());
    }
    out.extend([
        String::new(),
        "A GOOD ORDER".into(),
        "- Keeps scenes at one location together.".into(),
        "- Gives each cast member as few days as it can, close together.".into(),
        "- Doesn't mix day and night scenes in one day.".into(),
        format!(
            "- Keeps a day's shoot time under {} hours.",
            hours_text(p.long_day)
        ),
    ]);
    out
}

/// What to do with the answer, for the person rather than the tool.
const AFTER: &str = "When you have the answer, open Method Schedule and choose Plan > Import Strip Order. It shows what would change before anything does.";

fn scenes_sheet(p: &Parts) -> Sheet {
    Sheet {
        name: "Scenes",
        columns: [
            KEY,
            "Scene",
            "Part",
            "I/E",
            "Set",
            "Time of day",
            "Location",
            "Pages",
            "Shoot time (minutes)",
            "Cast",
            "Other elements",
            "Day now",
            "Stay",
        ]
        .map(String::from)
        .to_vec(),
        rows: p
            .lines
            .iter()
            .map(|l| {
                vec![
                    Cell::text(order::key(l.strip)),
                    Cell::text(l.scenes.as_str()),
                    Cell::text(
                        l.part
                            .map_or(String::new(), |(k, n)| format!("part {k} of {n}")),
                    ),
                    Cell::text(l.int_ext.as_str()),
                    Cell::text(l.set.as_str()),
                    Cell::text(l.time_of_day.as_str()),
                    Cell::text(l.location.as_str()),
                    Cell::text(l.pages.to_string()),
                    l.minutes.map_or(Cell::Empty, |m| Cell::Int(m.into())),
                    Cell::text(l.cast.join("; ")),
                    Cell::text(
                        l.others
                            .iter()
                            .map(|(c, v)| format!("{c}: {}", v.join(", ")))
                            .collect::<Vec<_>>()
                            .join("; "),
                    ),
                    l.day.map_or(Cell::Empty, |d| Cell::Int(d.into())),
                    Cell::text(if l.stay { "Stay" } else { "" }),
                ]
            })
            .collect(),
    }
}

fn off_sheet(p: &Parts) -> Sheet {
    Sheet {
        name: "Unavailable",
        columns: ["Name", "Category", "From", "To", "Hard or soft"]
            .map(String::from)
            .to_vec(),
        rows: p
            .off
            .iter()
            .map(|o| {
                let (from, to) = match o.dates {
                    RedFlagDates::Range { from, to } => (from.to_string(), to.to_string()),
                    RedFlagDates::NotBefore(d) => {
                        ("any earlier date".into(), d.add_days(-1).to_string())
                    }
                    RedFlagDates::NotAfter(d) => {
                        (d.add_days(1).to_string(), "any later date".into())
                    }
                };
                vec![
                    Cell::text(o.name.as_str()),
                    Cell::text(o.category.as_str()),
                    Cell::text(from),
                    Cell::text(to),
                    Cell::text(if o.hard { "hard" } else { "soft" }),
                ]
            })
            .collect(),
    }
}

fn dates_sheet(p: &Parts) -> Sheet {
    Sheet {
        name: "Shoot dates",
        columns: [DAY, "Date", "Weekday"].map(String::from).to_vec(),
        rows: p
            .dates
            .iter()
            .map(|(n, d)| {
                vec![
                    Cell::Int((*n).into()),
                    Cell::Date(*d),
                    Cell::text(format!("{:?}", d.weekday())),
                ]
            })
            .collect(),
    }
}

/// The list as a workbook: the note, then a sheet for each table that has rows.
pub fn workbook(
    s: &Schedule,
    board: BoardId,
    sub: SubBoardId,
    boneyard: bool,
) -> Result<Workbook, Error> {
    let p = parts(s, board, sub, boneyard)?;
    let mut sheets = vec![
        Sheet {
            name: "Read me",
            columns: vec!["What this is".into()],
            rows: note(&p)
                .into_iter()
                .chain([String::new(), AFTER.into()])
                .map(|l| vec![Cell::text(l)])
                .collect(),
        },
        scenes_sheet(&p),
    ];
    sheets.extend(
        [off_sheet(&p), dates_sheet(&p)]
            .into_iter()
            .filter(|x| !x.rows.is_empty()),
    );
    Ok(Workbook {
        title: p.title,
        sheets,
    })
}

/// The list as one plain text file, to attach or paste: the note, then each table as CSV.
pub fn text(
    s: &Schedule,
    board: BoardId,
    sub: SubBoardId,
    boneyard: bool,
) -> Result<String, Error> {
    let p = parts(s, board, sub, boneyard)?;
    let mut out = note(&p).join("\n");
    out.push_str("\n\n");
    for sheet in [scenes_sheet(&p), off_sheet(&p), dates_sheet(&p)] {
        if sheet.rows.is_empty() && sheet.name != "Scenes" {
            continue;
        }
        let table = String::from_utf8(csv::write(&sheet, Delimiter::Comma, false))
            .unwrap_or_default()
            .replace("\r\n", "\n");
        out.push_str(&format!("{}\n{table}\n", sheet.name.to_uppercase()));
    }
    Ok(out)
}

/// Reads an answer: the last table in it with a Strip ID column and a Day column. Refused,
/// in words, when there is none.
pub fn parse(bytes: &[u8]) -> Result<Vec<Row>, String> {
    let rows = answer::read(
        bytes,
        &[
            Column {
                names: &["strip id", "strip_id", "stripid", "strip"],
                needed: true,
            },
            Column {
                names: &["day", "shoot day", "shoot_day"],
                needed: true,
            },
            Column {
                names: &["scene", "scenes"],
                needed: false,
            },
        ],
        |c| order::parse_key(c).is_some(),
        &format!("There's no table with a {KEY} column and a {DAY} column in that."),
    )?;
    if rows.is_empty() {
        return Err(format!(
            "The {KEY} column has no strips in it (they look like S118)."
        ));
    }
    rows.into_iter()
        .enumerate()
        .map(|(n, r)| {
            let [key, day, scene] = [0, 1, 2].map(|i| r.cells[i].clone());
            Ok(Row {
                line: n + 1,
                key,
                day: read_day(&day).ok_or_else(|| {
                    let short: String = day.chars().take(30).collect();
                    format!(
                        "Row {} has {short:?} for its day. Use a number: 1, 2, 3.",
                        r.line
                    )
                })?,
                scene: Some(scene).filter(|t| !t.is_empty()),
            })
        })
        .collect()
}

/// A day cell: a number (`3`, `Day 3`, `3.0`), or nothing for a scene not scheduled.
fn read_day(text: &str) -> Option<Option<u32>> {
    let t = text.trim().to_ascii_lowercase();
    if matches!(
        t.as_str(),
        "" | "-" | "none" | "unscheduled" | "not scheduled"
    ) {
        return Some(None);
    }
    let t = t.strip_prefix("day").unwrap_or(&t).trim();
    let t = t.strip_suffix(".0").unwrap_or(t);
    if t.is_empty() || t.len() > 9 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::{MAX_BYTES, MAX_ROWS};
    use method_schedule_core::sample::field_station;

    fn fs() -> (Schedule, BoardId, SubBoardId) {
        let s = field_station();
        let (b, sb) = (s.boards[0].id, s.boards[0].sub_boards[0].id);
        (s, b, sb)
    }

    fn got(text: &str) -> Vec<(String, Option<u32>)> {
        parse(text.as_bytes())
            .unwrap()
            .into_iter()
            .map(|r| (r.key, r.day))
            .collect()
    }

    fn want(rows: &[(&str, Option<u32>)]) -> Vec<(String, Option<u32>)> {
        rows.iter().map(|(k, d)| (k.to_string(), *d)).collect()
    }

    /// Every way an answer is likely to come back reads the same.
    #[test]
    fn answers_read_however_they_come() {
        let rows = want(&[("S9", Some(1)), ("S4", Some(2)), ("S7", None)]);
        for text in [
            "Strip ID,Day\nS9,1\nS4,2\nS7,\n",
            "Strip ID;Day\r\nS9;1\r\nS4;2\r\nS7;\r\n",
            "Strip ID\tDay\nS9\t1\nS4\tDay 2\nS7\tnot scheduled",
            "\u{feff}\"Strip ID\",\"Day\"\n\"S9\",\"1\"\n\"S4\",\"2.0\"\n\"S7\",\"\"",
            "Here you go!\n\n```csv\nStrip ID,Day\nS9,1\n\nS4,2\nS7,-\n```\nHope that helps, good luck.",
            "Sure:\n\n| Strip ID | Day |\n|:---|---:|\n| S9 | 1 |\n| S4 | 2 |\n| S7 | |\n\nLet me know, and break a leg.",
            "scene,strip_id,location,shoot day\n1,S9,\"Ridge, north\",1\n2,S4,Hut,2\n3,S7,Hut,\n",
            // A first try, then the one meant.
            "Strip ID,Day\nS1,9\n\nBetter:\nStrip ID,Day\nS9,1\nS4,2\nS7,",
        ] {
            assert_eq!(got(text), rows, "{text}");
        }
        // The scene column is kept, to be checked.
        let r = parse(b"Scene,Strip ID,Day\n12A,S9,1").unwrap();
        assert_eq!(r[0].scene.as_deref(), Some("12A"));
    }

    #[test]
    fn answers_that_are_not_one_are_refused_in_words() {
        let no = |b: &[u8]| parse(b).unwrap_err();
        assert!(no(b"").contains("no table"));
        assert!(no(b"I can't do that.").contains("no table"));
        assert!(no(b"Strip ID,Scene\nS1,2").contains("no table"));
        assert!(no(b"Strip ID,Day\n").contains("no strips"));
        assert!(no(b"Strip ID,Day\nhello,1").contains("no strips"));
        assert!(no(b"PK\x03\x04zip").contains("CSV"));
        assert!(no(&vec![b'x'; MAX_BYTES + 1]).contains("4 MB"));
        for day in [
            "soon",
            "-1",
            "1.5",
            "2027-05-03",
            "1e3",
            "99999999999",
            "\u{0661}",
        ] {
            let e = no(format!("Strip ID,Day\nS1,{day}").as_bytes());
            assert!(e.contains("Use a number"), "{day}: {e}");
        }
        let long = format!("Strip ID,Day\n{}", "S1,1\n".repeat(MAX_ROWS + 2));
        assert!(no(long.as_bytes()).contains("rows"));
        // A row of nonsense between good ones is kept, for the engine to refuse by name.
        assert_eq!(got("Strip ID,Day\nS1,1\nkitchen,1\nS2,1").len(), 3);
    }

    /// The list comes back unanswered, or any bytes at all: refused or read, never a panic.
    #[test]
    fn its_own_list_and_any_bytes_are_safe() {
        let (s, b, sb) = fs();
        let t = text(&s, b, sb, true).unwrap();
        assert!(parse(t.as_bytes())
            .unwrap_err()
            .contains("Method Schedule made"));
        let mut seed = 7u64;
        for _ in 0..400 {
            let mut v = t.as_bytes()[..900].to_vec();
            for _ in 0..40 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let at = (seed >> 33) as usize % v.len();
                v[at] = (seed >> 24) as u8;
            }
            let _ = parse(&v);
        }
    }

    #[test]
    fn the_list_has_what_a_scheduler_needs_and_nothing_private() {
        let (mut s, b, sb) = fs();
        let h = s.sheets[0].id;
        s.sheets[0].synopsis = "SECRET ENDING".into();
        s.sheets[0].comments = "SECRET COMMENT".into();
        s.elements[0].notes = "SECRET NOTE".into();
        let wb = workbook(&s, b, sb, false).unwrap();
        let names: Vec<_> = wb.sheets.iter().map(|x| x.name).collect();
        assert_eq!(names, ["Read me", "Scenes", "Unavailable", "Shoot dates"]);
        let scenes = wb.sheet("Scenes").unwrap();
        assert_eq!(scenes.rows.len(), 90);
        let line = order::scenes(&s, b, sb, false).unwrap();
        assert!(line.iter().any(|l| l.sheet == h));
        // RANGER's flag, without its note; the first shoot date.
        assert!(wb.sheet("Unavailable").unwrap().rows.iter().any(|r| r[..4]
            == [
                Cell::text("RANGER"),
                Cell::text("Cast"),
                Cell::text("2027-05-24"),
                Cell::text("2027-05-24")
            ]));
        let dates = wb.sheet("Shoot dates").unwrap();
        assert_eq!(dates.rows.len(), 18 + MORE_DATES as usize);
        assert_eq!(dates.rows[0][1], Cell::Date("2027-05-03".parse().unwrap()));
        let t = text(&s, b, sb, false).unwrap();
        let bytes = crate::export::xlsx::write(&wb).unwrap();
        assert_eq!(crate::export::xlsx::read_cells(&bytes).unwrap().len(), 4);
        let flat = String::from_utf8_lossy(&bytes).into_owned();
        for private in ["SECRET", "Would rather not"] {
            assert!(!t.contains(private) && !flat.contains(private), "{private}");
        }
        assert!(t.contains("Strip ID,Day\nS") && t.contains("\nSCENES\n"));
    }

    /// The order on the board, sent out and sent back, changes nothing.
    #[test]
    fn the_board_sent_back_as_it_is_changes_nothing() {
        let (s, b, sb) = fs();
        let mut answer = format!("{KEY},{DAY}\n");
        for l in order::scenes(&s, b, sb, false).unwrap() {
            answer.push_str(&format!(
                "{},{}\n",
                order::key(l.strip),
                l.day.map_or(String::new(), |d| d.to_string())
            ));
        }
        let rows = parse(answer.as_bytes()).unwrap();
        let new = order::plan(&s, b, sb, &rows).unwrap().unwrap();
        assert_eq!((new.moved, new.days.len()), (0, 18));
        assert_eq!(new.before, new.after);
        assert!(new.warnings.is_empty(), "{:?}", new.warnings);
        let mut after = s.clone();
        order::apply(&mut after, &new).unwrap();
        assert_eq!(after, s);
    }
}
