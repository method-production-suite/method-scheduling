//! A breakdown worked out somewhere else (decision 257): the scenes go out as a list
//! ([`scenes`], written by `method_schedule_format::breakdown_file`) to a tool or a person who
//! has the script, and rows come back: a scene's key, a category, an element and how many.
//!
//! The answer isn't trusted, and it only ever adds. [`plan`] refuses it, with a list in plain
//! words, when a row names no scene here, or has no category or element; else it tries the
//! rows on a copy and says everything that would be new. Nothing is taken off, renamed or
//! merged: a new name close to one already there is pointed out, for the person to judge.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::fountain::ImportedTag;
use crate::model::{same_name, CategoryId, ElementId, Error, Schedule, SheetId};
use crate::revise::apply_tags;

/// The most new categories and new elements one answer may make.
pub const MAX_NEW_CATEGORIES: usize = 40;
pub const MAX_NEW_ELEMENTS: usize = 5_000;
/// The longest category or element name an answer may give, in characters.
pub const MAX_NAME: usize = 100;
/// How much comparing of names is done: pairs, by one's words times the other's.
const MAX_WORK: usize = 20_000_000;
/// How many names sharing a word are looked at for each.
const MAX_SHARED: usize = 400;
/// The most close names pointed out.
const MAX_CLOSE: usize = 50;
/// How many of each kind of problem a refusal lists before it says how many more.
const LISTED: usize = 12;

/// The key a scene has in the file: `C118`.
pub fn key(id: SheetId) -> String {
    format!("C{}", id.0)
}

/// The scene a key names: `C118`, in any case.
pub fn parse_key(text: &str) -> Option<SheetId> {
    let digits = text.trim().strip_prefix(['C', 'c'])?;
    if digits.is_empty() || digits.len() > 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().map(SheetId)
}

/// The scenes a breakdown covers, in the schedule's own order: not ones a script revision
/// left out (decision 91).
pub fn scenes(s: &Schedule) -> impl Iterator<Item = &crate::model::Sheet> {
    s.sheets.iter().filter(|h| !s.plan.is_omitted(h.id))
}

/// One row of the answer, as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Which row of the answer, for messages.
    pub line: usize,
    pub key: String,
    /// The scene number the answer gives, if it has one: checked, never used.
    pub scene: Option<String>,
    pub category: String,
    pub element: String,
    /// More than one.
    pub quantity: Option<u32>,
}

/// What one scene would gain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gain {
    pub sheet: SheetId,
    /// `4`, or the heading of a scene with no number.
    pub scene: String,
    /// `Hand props: RADIO, MAP x2`, a line for each category.
    pub lines: Vec<String>,
}

/// An answer that can be added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Additions {
    /// Each scene's new elements, in the schedule's order.
    pub gains: Vec<Gain>,
    /// Elements put on scenes, in all.
    pub tags: usize,
    pub new_categories: Vec<String>,
    /// New elements by category.
    pub new_elements: Vec<(String, Vec<String>)>,
    /// New names close to another: `Radio (Hand props) is close to HAND RADIO (Hand props)`.
    pub close: Vec<String>,
    /// Scene numbers that aren't their keys', when there are a few.
    pub warnings: Vec<String>,
    /// Rows whose element was on its scene already.
    pub already: usize,
}

/// `a, b and 3 more`, at most [`LISTED`] of them.
fn listed(v: &[String]) -> String {
    let more = v.len().saturating_sub(LISTED);
    let shown = v[..v.len() - more].join(", ");
    match more {
        0 => shown,
        n => format!("{shown}, and {n} more"),
    }
}

/// Text from the answer, safe in a message: one line, short.
fn shown(t: &str) -> String {
    let one: String = t
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one = one.trim();
    let cut: String = one.chars().take(40).collect();
    if cut.len() < one.len() {
        format!("\u{201c}{cut}\u{2026}\u{201d}")
    } else {
        format!("\u{201c}{cut}\u{201d}")
    }
}

/// A scene number to compare: `4A` from `Scene 4a`, `Sc. 4A` or `#4A`. `None` for anything that
/// doesn't look like one: no digit, or more than three letters.
fn scene_number(text: &str) -> Option<String> {
    let t = text.trim().to_uppercase();
    let t = ["SCENES", "SCENE", "SCS", "SC"]
        .iter()
        .find_map(|w| {
            t.strip_prefix(w)
                .filter(|rest| !rest.starts_with(char::is_alphabetic))
        })
        .unwrap_or(&t);
    let t: String = t
        .trim_matches(|c: char| !c.is_alphanumeric())
        .split_whitespace()
        .collect();
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    (letters <= 3 && t.chars().any(|c| c.is_ascii_digit())).then_some(t)
}

/// Where the answer gives scene numbers, they should be these scenes': a warning for a few that
/// aren't, or `Err` when most aren't, since keys are small and any two schedules share some.
fn check_numbers(s: &Schedule, rows: &[Row]) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let (mut checked, mut wrong) = (0, Vec::new());
    for r in rows {
        let Some(h) = parse_key(&r.key).and_then(|id| s.sheet(id)) else {
            continue;
        };
        // Headings and words in the column say nothing either way.
        let said = scene_number(r.scene.as_deref().unwrap_or_default());
        let (Some(said), Some(is)) = (said, scene_number(&h.scenes)) else {
            continue;
        };
        if !seen.insert((h.id, said.clone())) {
            continue;
        }
        checked += 1;
        if said != is {
            wrong.push(format!("{} (scene {is}) says {}", key(h.id), shown(&said)));
        }
    }
    if checked >= 2 && wrong.len() * 2 > checked {
        return Err("Most of its scene numbers are other scenes' here, so it looks like another schedule's breakdown. If it's this one's, leave out the Scene column.".into());
    }
    Ok(if wrong.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "Some scene numbers don't match their keys, and the keys were used: {}",
            listed(&wrong)
        )]
    })
}

/// The rows as tags for each scene, each element once a scene, or why not, a line each.
fn read(s: &Schedule, rows: &[Row]) -> Result<Vec<(SheetId, Vec<ImportedTag>)>, Vec<String>> {
    let here: HashSet<SheetId> = scenes(s).map(|h| h.id).collect();
    let (mut unknown, mut blank, mut long) = (Vec::new(), Vec::new(), Vec::new());
    let mut by: BTreeMap<SheetId, Vec<ImportedTag>> = BTreeMap::new();
    let mut seen: HashSet<(SheetId, String, String)> = HashSet::new();
    for r in rows {
        let Some(sheet) = parse_key(&r.key).filter(|id| here.contains(id)) else {
            unknown.push(format!("row {}, {}", r.line, shown(&r.key)));
            continue;
        };
        let tidy = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let (category, name) = (tidy(&r.category), tidy(&r.element));
        // A scene listed with nothing in it has nothing to add.
        if category.is_empty() && name.is_empty() {
            continue;
        }
        if category.is_empty() || name.is_empty() {
            blank.push(format!("row {}", r.line));
            continue;
        }
        let bad = |t: &str| t.chars().count() > MAX_NAME || t.chars().any(char::is_control);
        if bad(&category) || bad(&name) {
            long.push(format!("row {}", r.line));
            continue;
        }
        if seen.insert((sheet, category.to_lowercase(), name.to_lowercase())) {
            by.entry(sheet).or_default().push(ImportedTag {
                category,
                name,
                id: None,
                quantity: r.quantity,
            });
        }
    }
    let mut no = Vec::new();
    for (what, v) in [
        ("Not a scene of this schedule", &unknown),
        ("No category, or no element", &blank),
        ("A name longer than 100 characters", &long),
    ] {
        if !v.is_empty() {
            no.push(format!("{what} ({}): {}.", v.len(), listed(v)));
        }
    }
    if no.is_empty() && by.is_empty() {
        no.push("There's nothing in it to add.".into());
    }
    if no.is_empty() {
        Ok(scenes(s)
            .filter_map(|h| by.remove(&h.id).map(|t| (h.id, t)))
            .collect())
    } else {
        Err(no)
    }
}

/// Reads an answer against the schedule: everything it would add, or why it can't, a line
/// each.
pub fn plan(s: &Schedule, rows: &[Row]) -> Result<Result<Additions, Vec<String>>, Error> {
    let tags = match read(s, rows) {
        Ok(t) => t,
        Err(no) => return Ok(Err(no)),
    };
    let warnings = match check_numbers(s, rows) {
        Ok(w) => w,
        Err(no) => return Ok(Err(vec![no])),
    };
    // Tried on a copy, so what it says is what it does: linked elements come too.
    let mut x = s.clone();
    for (sheet, t) in &tags {
        apply_tags(&mut x, *sheet, t)?;
    }
    x.check()?;
    let old_categories: HashSet<CategoryId> = s.categories.iter().map(|c| c.id).collect();
    let old_elements: HashSet<ElementId> = s.elements.iter().map(|e| e.id).collect();
    let new: Vec<_> = x
        .elements
        .iter()
        .filter(|e| !old_elements.contains(&e.id))
        .collect();
    let mut out = Additions {
        warnings,
        new_categories: x
            .categories
            .iter()
            .filter(|c| !old_categories.contains(&c.id))
            .map(|c| c.name.clone())
            .collect(),
        ..Additions::default()
    };
    if out.new_categories.len() > MAX_NEW_CATEGORIES {
        return Ok(Err(vec![format!(
            "It would make {} new categories ({MAX_NEW_CATEGORIES} at most): {}.",
            out.new_categories.len(),
            listed(
                &out.new_categories
                    .iter()
                    .map(|c| shown(c))
                    .collect::<Vec<_>>()
            )
        )]));
    }
    if new.len() > MAX_NEW_ELEMENTS {
        return Ok(Err(vec![format!(
            "It would make {} new elements ({MAX_NEW_ELEMENTS} at most).",
            new.len()
        )]));
    }
    let category = |id: CategoryId| x.category(id).map_or("", |c| c.name.as_str());
    for c in &x.categories {
        let names: Vec<String> = new
            .iter()
            .filter(|e| e.category == c.id)
            .map(|e| e.name.clone())
            .collect();
        if !names.is_empty() {
            out.new_elements.push((c.name.clone(), names));
        }
    }
    let mut asked = 0;
    for (sheet, t) in &tags {
        asked += t.len();
        let (Some(a), Some(z)) = (s.sheet(*sheet), x.sheet(*sheet)) else {
            continue;
        };
        let mut lines = Vec::new();
        for c in &x.categories {
            let names: Vec<String> = z
                .elements
                .iter()
                .filter_map(|e| x.element(*e))
                .filter(|e| e.category == c.id)
                .filter(|e| !a.elements.contains(&e.id) || a.quantity(e.id).0 != z.quantity(e.id).0)
                .map(|e| match z.quantity(e.id).0 {
                    1 => e.name.clone(),
                    n => format!("{} x{n}", e.name),
                })
                .collect();
            if !names.is_empty() {
                lines.push(format!("{}: {}", c.name, names.join(", ")));
            }
        }
        let added = z
            .elements
            .iter()
            .filter(|e| !a.elements.contains(e))
            .count();
        out.tags += added;
        asked -= added.min(t.len());
        if !lines.is_empty() {
            out.gains.push(Gain {
                sheet: *sheet,
                scene: if a.scenes.trim().is_empty() {
                    a.title()
                } else {
                    a.scenes.trim().to_string()
                },
                lines,
            });
        }
    }
    out.already = asked;
    out.close = close_names(&new, &x, &category);
    Ok(Ok(out))
}

/// Adds an answer's rows: the same reading as [`plan`]'s. Returns how many elements went on
/// scenes.
pub fn apply(s: &mut Schedule, rows: &[Row]) -> Result<Result<usize, Vec<String>>, Error> {
    let what = match plan(s, rows)? {
        Ok(a) => a,
        Err(no) => return Ok(Err(no)),
    };
    if let Ok(tags) = read(s, rows) {
        for (sheet, t) in &tags {
            apply_tags(s, *sheet, t)?;
        }
    }
    Ok(Ok(what.tags))
}

/// A name's words, upper case, without `s` at the end or anything but letters and digits.
fn words(name: &str) -> Vec<String> {
    name.to_uppercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(*w, "THE" | "A" | "AN" | "OF"))
        .map(|w| match w.strip_suffix('S') {
            Some(x) if w.chars().count() > 3 => x.to_string(),
            _ => w.to_string(),
        })
        .collect()
}

/// A name, ready to compare.
struct Name {
    words: Vec<String>,
    /// The words run together, and that without its digits.
    joined: String,
    letters: String,
    long: bool,
}

impl Name {
    fn new(name: &str) -> Name {
        let words = words(name);
        let joined = words.concat();
        Name {
            letters: joined.chars().filter(|c| !c.is_numeric()).collect(),
            long: joined.chars().count() >= 5,
            words,
            joined,
        }
    }
}

/// Whether two names may well be one thing: the same words, one's words all in the other, or
/// one letter apart. RADIO 1 and RADIO 2 are two things on purpose.
fn close(a: &Name, b: &Name) -> bool {
    if a.words.is_empty() || b.words.is_empty() {
        return false;
    }
    let within = |x: &Name, y: &Name| x.words.iter().all(|w| y.words.contains(w));
    within(a, b)
        || within(b, a)
        || (a.long && b.long && a.letters != b.letters && one_apart(&a.joined, &b.joined))
}

/// One letter changed, added or left out.
fn one_apart(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if b.len() - a.len() > 1 {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let skip = usize::from(a.len() == b.len());
    a.get(same + skip..).unwrap_or(&[]) == b.get(same + 1..).unwrap_or(&[])
}

/// Each new element whose name is close to another's, new or old: found by shared words, or
/// by a first or last pair of letters, so a long list isn't compared pair by pair.
fn close_names<'a>(
    new: &[&crate::model::Element],
    x: &'a Schedule,
    category: &dyn Fn(CategoryId) -> &'a str,
) -> Vec<String> {
    let fresh: HashSet<ElementId> = new.iter().map(|e| e.id).collect();
    let all: Vec<_> = x.elements.iter().map(|e| (e, Name::new(&e.name))).collect();
    let hints = |n: &Name| -> HashSet<String> {
        let c: Vec<char> = n.joined.chars().collect();
        let ends = n.long.then(|| {
            [
                format!("<{}", c[..2].iter().collect::<String>()),
                format!(">{}", c[c.len() - 2..].iter().collect::<String>()),
            ]
        });
        n.words
            .iter()
            .cloned()
            .chain(ends.into_iter().flatten())
            .collect()
    };
    let mut near: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, (_, n)) in all.iter().enumerate() {
        for h in hints(n) {
            near.entry(h).or_default().push(i);
        }
    }
    let cast = x.cast();
    let mut out = Vec::new();
    let mut left = MAX_WORK;
    let mut unfinished = false;
    'names: for (i, (e, n)) in all.iter().enumerate() {
        if !fresh.contains(&e.id) {
            continue;
        }
        let found = hints(n);
        // A hint this many names share isn't followed to the end.
        unfinished |= found
            .iter()
            .any(|h| near.get(h).is_some_and(|v| v.len() > MAX_SHARED));
        // Each name once, however many hints they share; two new names once.
        let others: BTreeSet<usize> = found
            .iter()
            .filter_map(|h| near.get(h))
            .flat_map(|v| v.iter().take(MAX_SHARED).copied())
            .filter(|j| *j != i && (*j > i || !fresh.contains(&all[*j].0.id)))
            .collect();
        for j in others {
            let (o, on) = &all[j];
            let work = n.words.len() * on.words.len();
            if work > left {
                unfinished = true;
                break 'names;
            }
            left -= work;
            // A cast member's own wardrobe or car isn't the person.
            let people = (Some(e.category) == cast) != (Some(o.category) == cast);
            if people || !close(n, on) {
                continue;
            }
            if same_name(&e.name, &o.name) {
                out.push(format!(
                    "{} is in both {} and {}",
                    e.name,
                    category(e.category),
                    category(o.category)
                ));
            } else {
                out.push(format!(
                    "{} ({}) is close to {} ({})",
                    e.name,
                    category(e.category),
                    o.name,
                    category(o.category)
                ));
            }
        }
    }
    let more = out.len().saturating_sub(MAX_CLOSE);
    if more > 0 {
        out.truncate(MAX_CLOSE);
        out.push(format!("And {more} more"));
    }
    if unfinished {
        out.push("There are too many names to compare them all".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::field_station;

    fn row(line: usize, sheet: SheetId, category: &str, element: &str, q: Option<u32>) -> Row {
        Row {
            line,
            key: key(sheet),
            scene: None,
            category: category.into(),
            element: element.into(),
            quantity: q,
        }
    }

    #[test]
    fn an_answer_only_adds_and_says_everything_first() {
        let mut s = field_station();
        let before = s.clone();
        let (a, b) = (s.sheets[0].id, s.sheets[1].id);
        let had = s.sheets[0].elements[0];
        let el = s.element(had).unwrap().clone();
        let cat = s.category(el.category).unwrap().name.clone();
        let rows = [
            row(1, a, "props", "ZTEST lamp", None),
            row(2, a, "Background", "ZTEST hikers", Some(12)),
            row(3, b, "Hand Props", "ztest LAMP", None),
            row(4, b, "Drones", "ZTEST drone", None),
            // There already, and the same row twice.
            row(5, a, &cat, &el.name.to_lowercase(), None),
            row(6, a, "props", " ZTEST  lamp ", None),
            // A scene with nothing.
            row(7, s.sheets[2].id, "", "", None),
        ];
        let p = plan(&s, &rows).unwrap().unwrap();
        assert_eq!(s, before, "a look changes nothing");
        assert_eq!((p.tags, p.already), (4, 1));
        assert_eq!(p.new_categories, ["Drones"]);
        assert_eq!(
            p.new_elements.iter().map(|(_, v)| v.len()).sum::<usize>(),
            3
        );
        assert_eq!(p.gains.len(), 2);
        assert!(
            p.gains[0]
                .lines
                .iter()
                .any(|l| l == "Background: ZTEST hikers x12"),
            "{:?}",
            p.gains
        );
        assert_eq!(apply(&mut s, &rows).unwrap(), Ok(4));
        s.check().unwrap();
        // Only added: every element and tag there before still is, as it was.
        for e in &before.elements {
            assert_eq!(s.element(e.id), Some(e));
        }
        for h in &before.sheets {
            let now = s.sheet(h.id).unwrap();
            assert!(h.elements.iter().all(|e| now.elements.contains(e)));
            assert_eq!(
                (&now.set, &now.scenes, now.pages),
                (&h.set, &h.scenes, h.pages)
            );
        }
        assert_eq!(s.boards, before.boards);
        // Again: nothing new.
        let p = plan(&s, &rows).unwrap().unwrap();
        assert_eq!((p.tags, p.gains.len(), p.new_elements.len()), (0, 0, 0));
        // A count set by hand stays.
        let bg = s.category_named("Background").unwrap();
        let hikers = s.element_named(bg, "ZTEST hikers").unwrap();
        s.set_quantity(a, hikers, 30, true).unwrap();
        apply(&mut s, &rows).unwrap().unwrap();
        assert_eq!(s.sheet(a).unwrap().quantity(hikers).0, 30);
    }

    #[test]
    fn what_it_cannot_use_is_refused_by_row() {
        let mut s = field_station();
        let a = s.sheets[0].id;
        let no = |s: &Schedule, r: &[Row]| plan(s, r).unwrap().unwrap_err().join(" ");
        let mut bad = row(3, a, "Hand props", "LAMP", None);
        bad.key = "scene four,\nthe hut, where it all began and everyone is waiting".into();
        let rows = [
            row(1, a, "Hand props", "LAMP", None),
            row(2, SheetId(999_999), "Hand props", "LAMP", None),
            bad,
            row(4, a, "", "LAMP", None),
            row(5, a, "Hand props", " ", None),
            row(6, a, "Hand props", &"x".repeat(101), None),
        ];
        let why = no(&s, &rows);
        assert!(
            why.contains("Not a scene of this schedule (2): row 2, \u{201c}C999999\u{201d}"),
            "{why}"
        );
        assert!(
            why.contains("No category, or no element (2): row 4, row 5."),
            "{why}"
        );
        assert!(
            why.contains("longer than 100 characters (1): row 6"),
            "{why}"
        );
        assert!(!why.contains('\n') && why.contains('\u{2026}'));
        assert!(apply(&mut s, &rows).unwrap().is_err());
        assert_eq!(s, field_station());
        assert!(no(&s, &[]).contains("nothing in it"));
        assert!(no(&s, &[row(1, a, "", "", None)]).contains("nothing in it"));
        // An omitted scene isn't asked for, and isn't taken.
        s.plan.omitted.push(a);
        assert!(no(&s, &rows[..1]).contains("Not a scene"));
        let s = field_station();
        let many: Vec<Row> = (0..60)
            .map(|n| row(n, a, &format!("Cat {n}"), "x", None))
            .collect();
        assert!(no(&s, &many).contains("60 new categories"));
    }

    #[test]
    fn close_names_are_pointed_out_and_never_merged() {
        let pairs = |a: &str, b: &str| close(&Name::new(a), &Name::new(b));
        for (a, b) in [
            ("RADIO", "Hand radio"),
            ("Radios", "radio"),
            ("The map", "MAP"),
            ("Lantern", "Lanterm"),
            ("Walkie-talkie", "walkie talkie"),
            ("Quad bike", "bike, quad"),
        ] {
            assert!(pairs(a, b) && pairs(b, a), "{a} / {b}");
        }
        for (a, b) in [
            ("RADIO", "RATIO BOOK"),
            ("MAP", "CAP"),
            ("LAMP", "LAMA"),
            ("CAR", "CART"),
            ("", "x"),
            ("ROPE", "TORCH"),
            ("Radio 1", "Radio 2"),
            ("Guard 1", "Guard 12"),
        ] {
            assert!(!pairs(a, b), "{a} / {b}");
        }
        let mut s = field_station();
        let props = s.category_named("Hand props").unwrap();
        let had = s.add_element(props, "ZTEST LANTERN").unwrap();
        let (a, b) = (s.sheets[0].id, s.sheets[1].id);
        let rows = [
            row(1, a, "Hand props", "Old ztest lanterns", None),
            row(2, b, "Set dressing", "ZTEST lantern", None),
            row(3, b, "Hand props", "Ztest Lantern", None),
        ];
        let p = plan(&s, &rows).unwrap().unwrap();
        let said = p.close.join("; ");
        assert!(
            said.contains("Old ztest lanterns (Hand props) is close to ZTEST LANTERN (Hand props)"),
            "{said}"
        );
        assert!(said.contains("is in both"), "{said}");
        apply(&mut s, &rows).unwrap().unwrap();
        assert!(
            s.sheet(b).unwrap().elements.contains(&had),
            "the very same name is the same thing"
        );
        assert_eq!(
            s.elements
                .iter()
                .filter(|e| e.name.to_uppercase().contains("ZTEST LANTERN"))
                .count(),
            3
        );
    }

    /// Another schedule's answer has keys of this one's, but not its scene numbers.
    #[test]
    fn scene_numbers_are_checked_against_their_keys() {
        let s = field_station();
        let numbered: Vec<_> = s
            .sheets
            .iter()
            .filter(|h| !h.scenes.trim().is_empty())
            .take(4)
            .collect();
        let rows = |wrong: usize| -> Vec<Row> {
            numbered
                .iter()
                .enumerate()
                .map(|(i, h)| Row {
                    scene: Some(if i < wrong {
                        "999Z".into()
                    } else {
                        format!("Scene {}", h.scenes.to_lowercase())
                    }),
                    ..row(i + 1, h.id, "Hand props", "ZTEST LAMP", None)
                })
                .collect()
        };
        assert!(plan(&s, &rows(0)).unwrap().unwrap().warnings.is_empty());
        let a = plan(&s, &rows(1)).unwrap().unwrap();
        assert!(a.warnings[0].contains("999Z"), "{:?}", a.warnings);
        assert_eq!(a.tags, 4);
        let no = plan(&s, &rows(3)).unwrap().unwrap_err();
        assert!(no[0].contains("another schedule's"), "{no:?}");
        let mut x = s.clone();
        assert!(apply(&mut x, &rows(3)).unwrap().is_err());
        assert_eq!(x, s);
    }

    #[test]
    fn scene_numbers_read_however_they_are_written() {
        for t in [
            "4a",
            "Scene 4A",
            "SC. 4A",
            "sc4a",
            "#4A",
            " scene #4 a. ",
            "Scenes: 4A",
        ] {
            assert_eq!(scene_number(t).as_deref(), Some("4A"), "{t}");
        }
        assert_eq!(scene_number("4, 5").as_deref(), Some("4,5"));
        for t in ["", "Scene", "INT. HUT 2 - DAY", "the hut", "n/a", "#"] {
            assert_eq!(scene_number(t), None, "{t}");
        }
        // A column of headings refuses nothing.
        let s = field_station();
        let rows: Vec<Row> = s.sheets[..4]
            .iter()
            .enumerate()
            .map(|(i, h)| Row {
                scene: Some(format!("INT. {} {i} - DAY", h.set)),
                ..row(i + 1, h.id, "Hand props", "ZTEST LAMP", None)
            })
            .collect();
        let a = plan(&s, &rows).unwrap().unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    }

    /// Names made of many short words are as quick as any, and it says when it stopped short.
    #[test]
    fn many_wordy_names_are_read_in_good_time() {
        let s = field_station();
        let a = s.sheets[0].id;
        let rows: Vec<Row> = (0..3_000)
            .map(|n| {
                let name: Vec<String> = (0..24)
                    .map(|k| format!("{}", (n * 7 + k * k * 13) % 97 + 100))
                    .collect();
                row(n, a, "Hand props", &format!("{n} {}", name.join(" ")), None)
            })
            .collect();
        let t = std::time::Instant::now();
        let p = plan(&s, &rows).unwrap().unwrap();
        assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
        assert!(
            p.close.iter().any(|l| l.contains("too many names")),
            "{:?}",
            p.close
        );
    }

    /// Thousands of new names are looked at quickly.
    #[test]
    fn a_long_answer_is_read_in_good_time() {
        let s = field_station();
        let a = s.sheets[0].id;
        let rows: Vec<Row> = (0..4_000)
            .map(|n| row(n, a, "Hand props", &format!("Prop number {n}"), None))
            .collect();
        let t = std::time::Instant::now();
        let p = plan(&s, &rows).unwrap().unwrap();
        assert_eq!(p.tags, 4_000);
        assert!(p.close.len() <= MAX_CLOSE + 2);
        assert!(p.close.iter().any(|l| l.contains("too many names")));
        assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    }
}
