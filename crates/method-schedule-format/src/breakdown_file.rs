//! The scene list a person hands to a tool or a colleague, with the script, to break down; and
//! the answer read back (decision 257; `method_schedule_core::breakdown`).
//!
//! Out: a workbook or one plain text file, with a note saying what to send back, the scenes
//! and the categories to use. The schedule doesn't keep the script's text, so the note says to
//! send the script too. Back: a table of `Scene ID`, `Scene`, `Category`, `Element` and `Quantity`
//! (`crate::answer` finds it).

use method_schedule_core::breakdown::{self, Row};
use method_schedule_core::Schedule;

use crate::answer::{self, Column};
use crate::export::csv::{self, Delimiter};
use crate::export::{Cell, Sheet, Workbook};

pub const KEY: &str = "Scene ID";

fn note(s: &Schedule) -> Vec<String> {
    let first = breakdown::scenes(s)
        .next()
        .map_or("C118,4".to_string(), |h| {
            // A number with a comma in it (4,5) would need quotes: leave it out of the example.
            let number = Some(h.scenes.trim()).filter(|n| !n.contains([',', '"']));
            format!("{},{}", breakdown::key(h.id), number.unwrap_or_default())
        });
    [
        &format!("A breakdown, please, for {}.", s.title.trim()),
        "",
        "Read the script that came with this, and list what each scene needs: props, wardrobe, vehicles, background and so on. The script itself isn't in this file.",
        "",
        "WHAT TO SEND BACK",
        "A CSV table with five columns, one row for each thing in each scene:",
        "",
        "Scene ID,Scene,Category,Element,Quantity",
        &format!("{first},Hand props,Lantern,"),
        &format!("{first},Background,Villagers,12"),
        "",
        "RULES",
        "- Use the Scene IDs and scene numbers in the Scenes table, and the categories in the Categories table.",
        "- Give a thing the same name every time. If the Elements column already has it, use that name.",
        "- Quantity is a number, only when there's more than one.",
        "- Put a comma inside quotes: \"Hat, red\".",
        "- List what the scene needs. Leave out what it doesn't say.",
    ]
    .iter()
    .map(|l| l.to_string())
    .collect()
}

const AFTER: &str = "When you have the answer, open Method Schedule and choose Plan > Import Breakdown. It shows everything it would add before it adds anything.";

fn scenes_sheet(s: &Schedule) -> Sheet {
    Sheet {
        name: "Scenes",
        columns: [
            KEY,
            "Scene",
            "I/E",
            "Set",
            "Time of day",
            "Location",
            "Pages",
            "Elements",
        ]
        .map(String::from)
        .to_vec(),
        rows: breakdown::scenes(s)
            .map(|h| {
                let on: Vec<String> = s
                    .categories
                    .iter()
                    .filter_map(|c| {
                        let names: Vec<&str> = h
                            .elements
                            .iter()
                            .filter_map(|e| s.element(*e))
                            .filter(|e| e.category == c.id)
                            .map(|e| e.name.as_str())
                            .collect();
                        (!names.is_empty()).then(|| format!("{}: {}", c.name, names.join(", ")))
                    })
                    .collect();
                vec![
                    Cell::text(breakdown::key(h.id)),
                    Cell::text(h.scenes.trim()),
                    Cell::text(h.int_ext.as_str()),
                    Cell::text(h.set.as_str()),
                    Cell::text(h.time_of_day.as_str()),
                    Cell::text(h.location.as_str()),
                    Cell::text(h.pages.to_string()),
                    Cell::text(on.join("; ")),
                ]
            })
            .collect(),
    }
}

fn categories_sheet(s: &Schedule) -> Sheet {
    Sheet {
        name: "Categories",
        columns: vec!["Category".into()],
        rows: s
            .categories
            .iter()
            .map(|c| vec![Cell::text(c.name.as_str())])
            .collect(),
    }
}

/// The list as a workbook: the note, the scenes, the categories.
pub fn workbook(s: &Schedule) -> Workbook {
    Workbook {
        title: s.title.clone(),
        sheets: vec![
            Sheet {
                name: "Read me",
                columns: vec!["What this is".into()],
                rows: note(s)
                    .into_iter()
                    .chain([String::new(), AFTER.into()])
                    .map(|l| vec![Cell::text(l)])
                    .collect(),
            },
            scenes_sheet(s),
            categories_sheet(s),
        ],
    }
}

/// The list as one plain text file, to attach or paste.
pub fn text(s: &Schedule) -> String {
    let mut out = note(s).join("\n");
    out.push_str("\n\n");
    for sheet in [categories_sheet(s), scenes_sheet(s)] {
        let table = String::from_utf8(csv::write(&sheet, Delimiter::Comma, false))
            .unwrap_or_default()
            .replace("\r\n", "\n");
        out.push_str(&format!("{}\n{table}\n", sheet.name.to_uppercase()));
    }
    out
}

/// Reads an answer: the last table in it with Scene ID, Category and Element columns. A
/// quantity that isn't a whole number from 2 to 9999 is ignored, and its row kept.
pub fn parse(bytes: &[u8]) -> Result<Vec<Row>, String> {
    let rows = answer::read(
        bytes,
        &[
            Column {
                names: &["scene id", "scene_id", "sceneid"],
                needed: true,
            },
            Column {
                names: &["category"],
                needed: true,
            },
            Column {
                names: &["element", "name", "item"],
                needed: true,
            },
            Column {
                names: &["quantity", "qty", "count"],
                needed: false,
            },
            Column {
                names: &["scene", "scenes"],
                needed: false,
            },
        ],
        |c| breakdown::parse_key(c).is_some(),
        "There's no table with Scene ID, Category and Element columns in that.",
    )?;
    if rows.is_empty() {
        return Err(format!(
            "The {KEY} column has no scenes in it (they look like C118)."
        ));
    }
    Ok(rows
        .into_iter()
        .map(|r| {
            let [key, category, element, quantity, scene] =
                [0, 1, 2, 3, 4].map(|i| r.cells[i].clone());
            Row {
                line: r.line,
                key,
                scene: Some(scene).filter(|t| !t.is_empty()),
                category,
                element,
                quantity: quantity
                    .strip_suffix(".0")
                    .unwrap_or(&quantity)
                    .parse()
                    .ok()
                    .filter(|n| (2..=9_999).contains(n)),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use method_schedule_core::sample::field_station;

    #[test]
    fn answers_read_however_they_come() {
        for text in [
            "Scene ID,Category,Element,Quantity\nC9,Hand props,\"Hat, red\",\nC4,Background,Hikers,12\n",
            "Done!\n```csv\nScene ID,Category,Element,Quantity\nC9,Hand props,\"Hat, red\",1\nC4,Background,Hikers,12\n```\nAnything else?",
            "| Scene ID | Category | Element | Qty |\n|---|---|---|---|\n| C9 | Hand props | Hat, red | lots |\n| C4 | Background | Hikers | 12.0 |\n\nThat's all, enjoy.",
            "quantity\tname\tcategory\tscene_id\n\tHat, red\tHand props\tC9\n12\tHikers\tBackground\tC4",
        ] {
            let r: Vec<_> = parse(text.as_bytes())
                .unwrap()
                .into_iter()
                .map(|r| (r.key, r.category, r.element, r.quantity))
                .collect();
            let want = [
                ("C9", "Hand props", "Hat, red", None),
                ("C4", "Background", "Hikers", Some(12)),
            ]
            .map(|(a, b, c, d)| (a.to_string(), b.to_string(), c.to_string(), d));
            assert_eq!(r, want, "{text}");
        }
        // No quantities at all is fine.
        assert_eq!(
            parse(b"Scene ID,Category,Element\nC1,Props,Cup").unwrap()[0].quantity,
            None
        );
        for (bad, why) in [
            ("", "no table"),
            ("Scene,Category,Element\n1,Props,Cup", "no table"),
            ("Scene ID,Category,Element\nfour,Props,Cup", "no scenes"),
        ] {
            assert!(parse(bad.as_bytes()).unwrap_err().contains(why), "{bad}");
        }
    }

    #[test]
    fn the_list_says_what_to_send_back_and_nothing_private() {
        let mut s = field_station();
        s.sheets[0].synopsis = "SECRET".into();
        s.sheets[0].comments = "SECRET".into();
        s.elements[0].notes = "SECRET".into();
        let t = text(&s);
        assert!(t.contains("\nSCENES\nScene ID,Scene,") && t.contains("\nCATEGORIES\n"));
        assert!(!t.contains("SECRET"));
        assert!(parse(t.as_bytes())
            .unwrap_err()
            .contains("Method Schedule made"));
        let wb = workbook(&s);
        assert_eq!(wb.sheet("Scenes").unwrap().rows.len(), 90);
        let bytes = crate::export::xlsx::write(&wb).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("SECRET"));
        // The note's own example is an answer that reads.
        let example: String = note(&s)
            .iter()
            .skip_while(|l| !l.starts_with("Scene ID"))
            .take(3)
            .map(|l| format!("{l}\n"))
            .collect();
        let p = breakdown::plan(&s, &parse(example.as_bytes()).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(p.tags, 2);
    }
}
