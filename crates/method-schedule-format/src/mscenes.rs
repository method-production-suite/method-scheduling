//! Script scenes from Storyteller (decision 229, EXCHANGE.md "Script scenes from
//! Storyteller"): a `.mscenes` file, `method-script-scenes`, read into the same imported
//! script a Fountain or `.fdx` file gives, with Storyteller's own pages and lengths.
//!
//! Unlike our `.mtsc` reader this one ignores keys it doesn't know and reads every version
//! number (the agreed rule: the writer only adds fields after version 1).

use serde::Deserialize;

use method_schedule_core::fountain::{scene_from_heading, ImportedScript, ImportedTag, IntExt};
use method_schedule_core::Eighths;

/// The file's `format`.
pub const FORMAT: &str = "method-script-scenes";
/// Its extension.
pub const EXTENSION: &str = "mscenes";
/// The most scenes a file may hold, against a file built to fill memory.
const MAX_SCENES: usize = 20_000;

#[derive(Deserialize)]
struct File {
    format: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    episode: Option<String>,
    #[serde(default)]
    scenes: Vec<Scene>,
}

#[derive(Deserialize)]
struct Scene {
    #[serde(default)]
    index: u32,
    #[serde(default)]
    number: Option<String>,
    #[serde(default)]
    heading: String,
    #[serde(default)]
    int_ext: Option<String>,
    #[serde(default)]
    set: Option<String>,
    #[serde(default)]
    time: Option<String>,
    #[serde(default)]
    story_day: Option<String>,
    #[serde(default)]
    page: String,
    eighths: u32,
    #[serde(default)]
    cast: Vec<String>,
    #[serde(default)]
    nonspeaking: Vec<String>,
    #[serde(default)]
    omitted: bool,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    act: Option<String>,
    /// Breakdown tags (decision 253): read leniently, one at a time, so one bad tag never
    /// refuses the file.
    #[serde(default)]
    tags: Vec<serde_json::Value>,
}

/// The most tags one scene may carry.
const MAX_TAGS: usize = 2_000;
/// The longest category or name a tag may have, in characters.
const MAX_TAG_TEXT: usize = 100;

/// One breakdown tag as agreed with Storyteller (decision 253):
/// `{"id", "category", "name", "quantity"?}`. `None` for a malformed id, category or name,
/// or a cast tag (cast comes from `cast` and `nonspeaking`); a bad quantity is ignored.
fn read_tag(v: &serde_json::Value) -> Option<ImportedTag> {
    let text = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|t| {
                !t.is_empty() && t.chars().count() <= MAX_TAG_TEXT && !t.contains(['\n', '\r'])
            })
    };
    let id = v
        .get("id")
        .and_then(|x| x.as_str())
        .filter(|i| method_schedule_core::model::story_id_ok(i))?;
    let category = text("category")?;
    let name = text("name")?;
    if method_schedule_core::revise::is_cast_name(category) {
        return None;
    }
    // A quantity out of range or not a whole number is ignored, the tag kept (MReview).
    let quantity = v
        .get("quantity")
        .and_then(|q| q.as_u64())
        .filter(|q| (2..=9999).contains(q))
        .map(|q| q as u32);
    Some(ImportedTag {
        category: category.to_string(),
        name: name.to_string(),
        id: Some(id.to_string()),
        quantity,
    })
}

fn clean(s: Option<String>) -> String {
    s.map(|x| x.trim().to_string()).unwrap_or_default()
}

/// Reads a script scenes file. Refused, in words, when it isn't one, or when a scene is
/// longer than a sheet may be.
pub fn parse(text: &str) -> Result<ImportedScript, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let probe: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "This isn't a script scenes file.".to_string())?;
    if probe.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
        return Err("This isn't a script scenes file.".to_string());
    }
    let f: File = serde_json::from_value(probe)
        .map_err(|e| format!("This script scenes file can't be read: {e}."))?;
    debug_assert_eq!(f.format, FORMAT);
    if f.scenes.len() > MAX_SCENES {
        return Err(format!(
            "This script scenes file has more than {MAX_SCENES} scenes."
        ));
    }
    let episode = clean(f.episode);
    let mut out = ImportedScript {
        title: Some(f.title.trim().to_string()).filter(|t| !t.is_empty()),
        ..ImportedScript::default()
    };
    for (i, s) in f.scenes.into_iter().enumerate() {
        if s.eighths > method_schedule_core::model::MAX_SHEET_EIGHTHS {
            return Err(format!(
                "Scene {} is longer than a sheet may be (999 pages).",
                s.number.as_deref().unwrap_or(&s.heading)
            ));
        }
        // The heading split as the Fountain import splits it, then what the file sent
        // in its place (decision 229: taken as sent when present).
        let mut scene = scene_from_heading(s.heading.trim());
        if let Some(ie) = s.int_ext.as_deref().map(str::trim) {
            scene.int_ext = match ie.to_ascii_uppercase().as_str() {
                "INT" => IntExt::Int,
                "EXT" => IntExt::Ext,
                "INT/EXT" => IntExt::IntExt,
                "EXT/INT" => IntExt::ExtInt,
                _ => scene.int_ext,
            };
        }
        if let Some(set) = s.set {
            scene.set = set.trim().to_string();
        }
        if let Some(time) = s.time {
            scene.time_of_day = time.trim().to_string();
        }
        let place = if s.index > 0 { s.index } else { i as u32 + 1 };
        let number = clean(s.number);
        scene.extra.numbered_by_place = number.is_empty();
        scene.number = Some(if number.is_empty() {
            place.to_string()
        } else {
            number
        });
        scene.length = Eighths(s.eighths.max(1));
        scene.characters = if s.omitted { Vec::new() } else { s.cast };
        scene.extra.nonspeaking = if s.omitted { Vec::new() } else { s.nonspeaking };
        scene.extra.omitted = s.omitted;
        scene.extra.script_page = s.page.trim().to_string();
        scene.extra.story_day = clean(s.story_day);
        scene.extra.sequence = clean(s.act);
        scene.extra.episode = episode.clone();
        scene.extra.synopsis = match (clean(s.title), clean(s.summary)) {
            (t, s) if !t.is_empty() && !s.is_empty() => format!("{t}: {s}"),
            (t, s) if s.is_empty() => t,
            (_, s) => s,
        };
        scene.page = scene.extra.script_page.parse().unwrap_or(0);
        if !s.omitted {
            let mut seen = std::collections::HashSet::new();
            for v in s.tags.iter().take(MAX_TAGS) {
                match read_tag(v) {
                    Some(t) => {
                        // The same id twice in a scene: the first counts.
                        if seen.insert(t.id.clone()) {
                            scene.tags.push(t);
                        }
                    }
                    None => {
                        let cast = v
                            .get("category")
                            .and_then(|c| c.as_str())
                            .is_some_and(method_schedule_core::revise::is_cast_name);
                        if !cast {
                            out.skipped_tags += 1;
                        }
                    }
                }
            }
            out.skipped_tags += s.tags.len().saturating_sub(MAX_TAGS);
        }
        out.scenes.push(scene);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = include_str!("../../../fixtures/scripts/field-station-sample.mscenes");

    /// A file with one scene carrying `tags`, as `json!` values.
    fn tagged(tags: serde_json::Value, omitted: bool) -> String {
        serde_json::json!({
            "format": FORMAT,
            "version": 1,
            "title": "ZTEST",
            "scenes": [{
                "index": 1, "number": "1", "heading": "INT. HUT - DAY", "page": "1",
                "eighths": 8, "cast": ["MARA"], "omitted": omitted, "tags": tags,
            }],
        })
        .to_string()
    }

    /// Decision 253: breakdown tags as agreed with Storyteller; bad ones are skipped and
    /// counted, cast tags are skipped (cast comes from `cast`), the first of an id counts.
    #[test]
    fn reads_breakdown_tags_and_skips_bad_ones() {
        use serde_json::json;
        let text = tagged(
            json!([
                {"id": "t-1", "category": "Hand props", "name": "RADIO"},
                {"id": "t-2", "category": "Background", "name": "HIKERS", "quantity": 12},
                {"id": "t-1", "category": "Hand props", "name": "RADIO AGAIN"},
                {"id": "c-1", "category": "Cast", "name": "MARA"},
                {"id": "bad id", "category": "Hand props", "name": "X"},
                {"id": "t-3", "category": "", "name": "X"},
                {"id": "t-4", "category": "Wardrobe", "name": "COAT", "quantity": 1},
                {"id": "t-5", "category": "Wardrobe", "name": "LINE\nBREAK"},
                {"category": "Wardrobe", "name": "NO ID"},
                {"id": "t-6", "category": "Wardrobe", "name": "BOOTS", "quantity": "many"},
                "not an object",
            ]),
            false,
        );
        let s = parse(&text).unwrap();
        let tags = &s.scenes[0].tags;
        assert_eq!(
            tags.iter()
                .map(|t| (
                    t.id.as_deref().unwrap(),
                    t.category.as_str(),
                    t.name.as_str(),
                    t.quantity
                ))
                .collect::<Vec<_>>(),
            [
                ("t-1", "Hand props", "RADIO", None),
                ("t-2", "Background", "HIKERS", Some(12)),
                ("t-4", "Wardrobe", "COAT", None),
                ("t-6", "Wardrobe", "BOOTS", None),
            ]
        );
        // bad id, empty category, a line break, no id, not an object.
        assert_eq!(s.skipped_tags, 5);
        // An omitted scene carries none.
        let s = parse(&tagged(
            json!([{"id": "t-1", "category": "Props", "name": "R"}]),
            true,
        ))
        .unwrap();
        assert!(s.scenes[0].tags.is_empty());
        // A file without tags reads as before.
        assert!(parse(FILE)
            .unwrap()
            .scenes
            .iter()
            .all(|x| x.tags.is_empty()));
    }

    #[test]
    fn reads_storytellers_pages_and_the_rest() {
        let s = parse(FILE).unwrap();
        assert_eq!(s.title.as_deref(), Some("Field Station"));
        assert_eq!(s.scenes.len(), 4);
        let a = &s.scenes[0];
        assert_eq!(a.number.as_deref(), Some("1"));
        assert_eq!(a.int_ext, IntExt::Int);
        assert_eq!(a.set, "FIELD STATION - RADIO ROOM");
        assert_eq!(a.time_of_day, "NIGHT");
        assert_eq!(a.length, Eighths(6));
        assert_eq!(a.characters, vec!["MARA".to_string()]);
        assert_eq!(a.extra.nonspeaking, vec!["TEO".to_string()]);
        assert_eq!(a.extra.story_day, "DAY 1");
        assert_eq!(a.extra.synopsis, "The call: Mara tries the ridge base.");
        assert_eq!(a.extra.sequence, "ACT ONE");
        assert_eq!(a.extra.episode, "101");
        // A lettered scene on a locked page, its split taken from the heading.
        let b = &s.scenes[1];
        assert_eq!(b.number.as_deref(), Some("1A"));
        assert_eq!(b.extra.script_page, "1A");
        assert_eq!(
            (b.int_ext, b.set.as_str(), b.time_of_day.as_str()),
            (IntExt::Ext, "RIDGE ROAD", "NIGHT")
        );
        // Omitted: no cast, a length of one eighth.
        let c = &s.scenes[2];
        assert!(c.extra.omitted && c.characters.is_empty());
        assert_eq!(c.length, Eighths(1));
        // No number: its place in the script, and the import says so.
        let d = &s.scenes[3];
        assert_eq!(d.number.as_deref(), Some("4"));
        assert!(d.extra.numbered_by_place);
        assert!(!a.extra.numbered_by_place);
    }

    #[test]
    fn ignores_keys_it_does_not_know_and_refuses_other_files() {
        let mut v: serde_json::Value = serde_json::from_str(FILE).unwrap();
        v["version"] = serde_json::json!(7);
        v["something_new"] = serde_json::json!({"a": 1});
        v["scenes"][0]["also_new"] = serde_json::json!(true);
        assert_eq!(parse(&v.to_string()).unwrap().scenes.len(), 4);
        assert!(parse("{}").is_err());
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"format":"method-schedule-days","version":1}"#).is_err());
        let mut long = v.clone();
        long["scenes"][0]["eighths"] = serde_json::json!(8000);
        assert!(parse(&long.to_string()).unwrap_err().contains("longer"));
    }

    #[test]
    fn imports_into_a_schedule_with_every_field() {
        let script = parse(FILE).unwrap();
        let mut s = method_schedule_core::Schedule::with_default_categories("Field Station");
        let cast = s.cast_or_add();
        let sheets = s.import_script(&script, cast).unwrap();
        let h = s.sheet(sheets[0]).unwrap();
        assert_eq!(h.script_day, "DAY 1");
        assert_eq!(h.sequence, "ACT ONE");
        assert_eq!(h.episode, "101");
        assert_eq!(h.script_pages, "1");
        assert_eq!(h.elements.len(), 2, "MARA speaking, TEO not");
        assert!(s.plan.is_omitted(sheets[2]));
        assert!(!s.plan.is_omitted(sheets[0]));
        s.check().unwrap();
    }

    /// Decision 253: the shape Storyteller writes (its #202; MStory's sample, invented):
    /// each tag lands in our category of its name, with its quantity and Storyteller's id,
    /// one element for an id tagged in two scenes; a rename there renames it here.
    #[test]
    fn storytellers_tagged_sample_imports_with_ids_and_quantities() {
        let text = include_str!("../../../fixtures/scripts/storyteller-tags.mscenes");
        let script = parse(text).unwrap();
        assert_eq!(script.skipped_tags, 0);
        let mut s = method_schedule_core::Schedule::with_default_categories("Harbor Fog");
        let cast = s.cast_or_add();
        let sheets = method_schedule_core::revise::import_tagged(&mut s, &script, cast).unwrap();
        s.check().unwrap();
        let find = |s: &method_schedule_core::Schedule, cat: &str, name: &str| {
            let c = s.category_named(cat).unwrap();
            s.element_named(c, name).unwrap()
        };
        let fishermen = find(&s, "Background", "Fishermen");
        let nets = find(&s, "Hand props", "Nets");
        let fog = find(&s, "Practical effects", "Fog");
        for (el, id) in [(fishermen, "e1"), (nets, "e3"), (fog, "e2")] {
            assert_eq!(s.element(el).unwrap().story_id.as_deref(), Some(id));
        }
        let one = s.sheet(sheets[0]).unwrap();
        assert_eq!(one.quantity(fishermen).0, 12);
        assert!(one.elements.contains(&fog));
        let two = s.sheet(sheets[1]).unwrap();
        assert!(
            two.elements.contains(&nets),
            "one element for e3 in both scenes"
        );
        assert_eq!(s.elements.iter().filter(|e| e.name == "Nets").count(), 1);
        // Renamed in Storyteller, imported again: the same element, renamed.
        let renamed = parse(&text.replace("\"Nets\"", "\"Trawl nets\"")).unwrap();
        let h = sheets[1];
        method_schedule_core::revise::apply_tags(&mut s, h, &renamed.scenes[1].tags).unwrap();
        assert_eq!(s.element(nets).unwrap().name, "Trawl nets");
        s.check().unwrap();
    }

    /// Reads `text` and, when it reads, imports it into a fresh schedule: neither may
    /// panic, and an import that succeeds leaves a schedule that passes `check`.
    fn reads_and_imports_sanely(text: &str, why: &str) {
        let Ok(script) = parse(text) else {
            return;
        };
        let mut s = method_schedule_core::Schedule::with_default_categories("Fuzz");
        let cast = s.cast_or_add();
        if s.import_script(&script, cast).is_ok() {
            s.check().unwrap_or_else(|e| panic!("{why}: {e}"));
        }
    }

    #[test]
    fn mutated_files_never_panic() {
        use method_schedule_core::testgen::{fuzz_rng, mutate_bytes, rounds};
        const SNIPPETS: &[&[u8]] = &[
            b"{",
            b"}",
            b"[",
            b"]",
            b",",
            b":",
            b"\"",
            b"\\",
            b"null",
            b"-1",
            b"1e999",
            b"4294967296",
            b"\"\\ud800\"",
            b"\"\\u0000\"",
            b"\xEF\xBB\xBF",
            b"\0",
        ];
        // Values no writer sends: long, empty, control characters, wrong shapes.
        let odd = [
            serde_json::json!(""),
            serde_json::json!("   "),
            serde_json::json!("\u{0}\n\t\u{7f}"),
            serde_json::json!("x".repeat(70_000)),
            serde_json::json!(u32::MAX),
            serde_json::json!(0),
            serde_json::json!(-1),
            serde_json::json!(null),
            serde_json::json!([]),
            serde_json::json!(["MARA", "", "MARA", "\u{0}", "y".repeat(5_000)]),
            serde_json::json!({}),
        ];
        let keys = [
            "index",
            "number",
            "heading",
            "int_ext",
            "set",
            "time",
            "story_day",
            "page",
            "eighths",
            "cast",
            "nonspeaking",
            "omitted",
            "title",
            "summary",
            "act",
        ];
        let base: serde_json::Value = serde_json::from_str(FILE).unwrap();
        let n = base["scenes"].as_array().unwrap().len() as u64;
        let mut rng = fuzz_rng(0x5c_e2e5);
        for case in 0..rounds(1500) {
            let why = format!("mscenes mutation case {case}");
            if rng.below(2) == 0 {
                let mut bytes = FILE.as_bytes().to_vec();
                mutate_bytes(&mut rng, &mut bytes, SNIPPETS);
                reads_and_imports_sanely(&String::from_utf8_lossy(&bytes), &why);
            } else {
                let mut v = base.clone();
                for _ in 0..=rng.below(3) {
                    let at = rng.below(n) as usize;
                    let key = keys[rng.below(keys.len() as u64) as usize];
                    v["scenes"][at][key] = odd[rng.below(odd.len() as u64) as usize].clone();
                }
                if rng.below(4) == 0 {
                    v["episode"] = odd[rng.below(odd.len() as u64) as usize].clone();
                }
                reads_and_imports_sanely(&v.to_string(), &why);
            }
        }
    }
}
