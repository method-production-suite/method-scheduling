//! The Plan menu: the features beyond the reference app (decisions.md, IMP-04 and BYD-01
//! to BYD-09). The engine does the work (`method_schedule_core::{plan, revise, timeline,
//! solar, rest, drift, optimize, callsheet}`); this reads what the page typed, turns the
//! results into what ui/js/plan.js draws, and makes every change one undo step through
//! `Session::edit`.
//!
//! Security: script and save paths come only from native dialogs shown here. A picked
//! revision is kept here by token until it is applied or replaced; the page never names
//! a file. Typed values (times, degrees, offsets, hours) are read strictly in Rust.

use crate::app::{finish, CmdResult};
use crate::docs::Doc;
use crate::export::ExportOutcome;
use crate::session;
use crate::view::View;
use method_schedule_core::fountain::ImportedScript;
use method_schedule_core::revise::{revise, revision_text};
use std::sync::Mutex;
use tauri::{Manager, Runtime, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

pub use method_schedule_session::plan::*;

// ---------------------------------------------------------------------------
// Scripts: tags and revisions

/// A revision picked and previewed, waiting for Apply.
struct Pending {
    token: u64,
    script: ImportedScript,
    tags: bool,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

static NEXT_TOKEN: Mutex<u64> = Mutex::new(1);

/// A script, with tags (`.fdx` only) or without; a Fountain one at `lines` a page.
fn read_script(path: &std::path::Path, tags: bool, lines: u32) -> Result<ImportedScript, String> {
    if !tags {
        return session::read_script_with(path, lines);
    }
    let bytes = crate::safety::read_limited(path).map_err(|e| e.to_string())?;
    method_schedule_session::commands::files::tagged_script(&session::file_name(path), &bytes)
}

/// The user's Fountain lines per page (Settings, decision 195).
fn fountain_lines<R: Runtime>(window: &WebviewWindow<R>) -> u32 {
    window
        .app_handle()
        .state::<crate::safety_app::Safety>()
        .prefs()
        .fountain_lines
}

fn pick_script<R: Runtime>(
    window: &WebviewWindow<R>,
    tags: bool,
    title: &str,
) -> Option<std::path::PathBuf> {
    let exts: &[&str] = if tags {
        &["fdx", "mscenes"]
    } else {
        &["fountain", "fdx", "mscenes"]
    };
    window
        .dialog()
        .file()
        .set_title(title)
        .add_filter(
            if tags {
                "Tagged script (.fdx, .mscenes)"
            } else {
                "Screenplay"
            },
            exts,
        )
        .set_parent(window)
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
}

/// Import Script with Tags: an `.fdx` file's scenes, speaking characters and production
/// tags, into the Boneyard as one undo step. `None` when cancelled.
#[tauri::command]
pub async fn import_script_tags<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
) -> CmdResult<Option<View>> {
    let Some(path) = pick_script(&window, true, "Import script with tags") else {
        return Ok(None);
    };
    let bytes = crate::safety::read_limited(&path).map_err(|e| e.to_string())?;
    let name = session::file_name(&path);
    let script = method_schedule_session::commands::files::tagged_script(&name, &bytes)?;
    let mut s = state.lock();
    let notice = method_schedule_session::commands::files::import_tagged(&mut s, &script)?;
    finish(&window, &s, Some(notice)).map(Some)
}

/// Import Script Revision: the Open dialog, then the preview. `None` when cancelled.
#[tauri::command]
pub async fn revise_pick<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    tags: bool,
) -> CmdResult<Option<RevisionDto>> {
    let Some(path) = pick_script(&window, tags, "Import script revision") else {
        return Ok(None);
    };
    let script = read_script(&path, tags, fountain_lines(&window))?;
    let (matched, changed, added, omitted, lines) =
        revision_preview(state.lock().schedule(), &script, tags)?;
    let token = {
        let mut n = NEXT_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
        *n += 1;
        *n
    };
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending {
        token,
        script,
        tags,
    });
    Ok(Some(RevisionDto {
        token,
        file: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        matched,
        changed,
        added,
        omitted,
        lines,
    }))
}

/// Applies the previewed revision as one undo step.
#[tauri::command]
pub fn revise_apply<R: Runtime>(window: WebviewWindow<R>, state: Doc, token: u64) -> CmdResult {
    let pending = PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .filter(|x| x.token == token)
        .ok_or("That revision is no longer waiting; pick the script again.")?;
    let mut s = state.lock();
    let first = s.edit(|x| {
        let cast = x.cast_or_add();
        let r = revise(
            x,
            &pending.script,
            cast,
            pending.tags,
            method_schedule_session::clock::today(),
        )
        .map_err(upper)?;
        Ok(revision_text(x, &r)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string())
    })?;
    finish(
        &window,
        &s,
        Some(format!("Revision merged: {first} Undo takes it back.")),
    )
}

#[tauri::command(rename_all = "snake_case")]
pub fn timeline_data(state: Doc, sub_board: u32, strip: Option<u32>) -> CmdResult<TimelineDto> {
    method_schedule_session::commands::plan::timeline_data(&*state, sub_board, strip)
}

#[tauri::command(rename_all = "snake_case")]
pub fn push_past_wrap<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    sub_board: u32,
    day: u32,
    strips: Vec<u32>,
) -> CmdResult {
    method_schedule_session::commands::plan::push_past_wrap(
        &crate::app::Win(&window),
        &*state,
        sub_board,
        day,
        strips,
    )
}

#[tauri::command]
pub fn set_call_time<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    day: u32,
    call: String,
) -> CmdResult {
    method_schedule_session::commands::plan::set_call_time(
        &crate::app::Win(&window),
        &*state,
        day,
        call,
    )
}

/// One person's own call and wrap on a shoot day (decision 231).
#[tauri::command]
pub fn set_person_call<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    day: u32,
    element: u32,
    call: String,
    wrap: String,
) -> CmdResult {
    method_schedule_session::commands::plan::set_person_call(
        &crate::app::Win(&window),
        &*state,
        day,
        element,
        call,
        wrap,
    )
}

#[tauri::command]
pub fn set_day_crew_call<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    day: u32,
    department: String,
    value: String,
) -> CmdResult {
    method_schedule_session::commands::plan::set_day_crew_call(
        &crate::app::Win(&window),
        &*state,
        day,
        department,
        value,
    )
}

/// Marks merge conflicts done (decision 238): those with `keys`, or every one.
#[tauri::command]
pub fn settle_conflicts<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    keys: Option<Vec<String>>,
) -> CmdResult {
    method_schedule_session::commands::plan::settle_conflicts(
        &crate::app::Win(&window),
        &*state,
        keys,
    )
}

/// Records what was shot of a scene on a shoot day (M5): its eighths, and whether that day
/// finished it.
#[tauri::command]
pub fn set_shot<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    sheet: u32,
    day: u32,
    eighths: String,
    complete: bool,
) -> CmdResult {
    method_schedule_session::commands::plan::set_shot(
        &crate::app::Win(&window),
        &*state,
        sheet,
        day,
        eighths,
        complete,
    )
}

#[tauri::command]
pub fn set_long_day<R: Runtime>(window: WebviewWindow<R>, state: Doc, value: String) -> CmdResult {
    method_schedule_session::commands::plan::set_long_day(&crate::app::Win(&window), &*state, value)
}

#[tauri::command]
pub fn drafts_data(state: Doc) -> CmdResult<Vec<DraftDto>> {
    method_schedule_session::commands::plan::drafts_data(&*state)
}

/// The merge conflicts kept for review (decision 238).
#[tauri::command]
pub fn conflicts_data(state: Doc) -> CmdResult<Vec<method_schedule_session::changes::ReviewDto>> {
    method_schedule_session::commands::plan::conflicts_data(&*state)
}

/// Renames a script draft's color (decision 247).
#[tauri::command]
pub fn rename_draft<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    color: String,
    name: String,
) -> CmdResult {
    method_schedule_session::commands::plan::rename_draft(
        &crate::app::Win(&window),
        &*state,
        color,
        name,
    )
}

/// What each count costs when suggesting a strip order (decision 246).
#[tauri::command]
pub fn set_order_weights<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    values: Vec<u32>,
) -> CmdResult {
    method_schedule_session::commands::plan::set_order_weights(
        &crate::app::Win(&window),
        &*state,
        values,
    )
}

/// A location's address and directions (decision 245).
#[tauri::command]
pub fn set_location_guide<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    name: String,
    address: String,
    directions: String,
) -> CmdResult {
    method_schedule_session::commands::plan::set_location_guide(
        &crate::app::Win(&window),
        &*state,
        name,
        address,
        directions,
    )
}

/// Shows an Open dialog for a location's map picture, and stores its path as an element's
/// images are. `None` when cancelled.
#[tauri::command]
pub async fn add_location_map<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    safety: tauri::State<'_, crate::safety_app::Safety>,
    name: String,
) -> CmdResult<Option<View>> {
    let doc = state.lock().path().map(std::path::PathBuf::from);
    let Some(path) = crate::elements::pick_image(&window, "Choose a map picture", doc.as_deref())?
    else {
        return Ok(None);
    };
    let stored = crate::elements::stored_image_path(doc.as_deref(), &path);
    let mut s = state.lock();
    s.edit(|x| method_schedule_session::plan::set_guide_map(x, &name, Some(stored.clone())))?;
    safety.pictures.remember(doc.as_deref(), &stored);
    finish(&window, &s, None).map(Some)
}

/// Takes a location's map picture off; the file stays where it is.
#[tauri::command]
pub fn remove_location_map<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    name: String,
) -> CmdResult {
    method_schedule_session::commands::plan::remove_location_map(
        &crate::app::Win(&window),
        &*state,
        name,
    )
}

/// A location's map picture as a `data:` URL, or `None` with no map or when the file is
/// missing or unreadable (an error when it has to be chosen again). Async, and the file is read with the lock let go.
#[tauri::command]
pub async fn location_map(
    state: Doc,
    safety: tauri::State<'_, crate::safety_app::Safety>,
    name: String,
) -> CmdResult<Option<String>> {
    let (stored, doc) = {
        let s = state.lock();
        let stored = s
            .schedule()
            .plan
            .location_guide(&name)
            .and_then(|g| g.map.clone());
        (stored, s.path().map(std::path::PathBuf::from))
    };
    match stored {
        Some(m) => crate::elements::read_image(&safety.pictures, doc.as_deref(), &m),
        None => Ok(None),
    }
}

#[tauri::command]
pub fn locations_data(state: Doc) -> CmdResult<Vec<LocationDto>> {
    method_schedule_session::commands::plan::locations_data(&*state)
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub fn set_location<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    name: String,
    latitude: String,
    longitude: String,
    utc_offset: String,
    daylight_saving: String,
    offsets: Option<String>,
) -> CmdResult {
    method_schedule_session::commands::plan::set_location(
        &crate::app::Win(&window),
        &*state,
        name,
        latitude,
        longitude,
        utc_offset,
        daylight_saving,
        offsets,
    )
}

#[tauri::command]
pub fn rest_data(state: Doc, board: u32) -> CmdResult<RestDto> {
    method_schedule_session::commands::plan::rest_data(&*state, board)
}

#[tauri::command]
pub fn crew_data(state: Doc) -> CmdResult<Vec<CrewDto>> {
    method_schedule_session::commands::plan::crew_data(&*state)
}

#[tauri::command]
pub fn set_crew_call<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    department: String,
    value: String,
) -> CmdResult {
    method_schedule_session::commands::plan::set_crew_call(
        &crate::app::Win(&window),
        &*state,
        department,
        value,
    )
}

#[tauri::command]
pub fn set_turnaround<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    category: u32,
    value: String,
) -> CmdResult {
    method_schedule_session::commands::plan::set_turnaround(
        &crate::app::Win(&window),
        &*state,
        category,
        value,
    )
}

#[tauri::command]
pub fn locks_data(state: Doc, board: u32) -> CmdResult<Vec<LockDto>> {
    method_schedule_session::commands::plan::locks_data(&*state, board)
}

#[tauri::command]
pub fn lock_schedule<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    board: u32,
    name: String,
) -> CmdResult {
    method_schedule_session::commands::plan::lock_schedule(
        &crate::app::Win(&window),
        &*state,
        board,
        name,
    )
}

#[tauri::command]
pub fn delete_lock<R: Runtime>(window: WebviewWindow<R>, state: Doc, name: String) -> CmdResult {
    method_schedule_session::commands::plan::delete_lock(&crate::app::Win(&window), &*state, name)
}

#[tauri::command]
pub fn drift_data(state: Doc, name: String) -> CmdResult<DriftDto> {
    method_schedule_session::commands::plan::drift_data(&*state, name)
}

/// Schedule Locks > Export: each actor's drift since lock `name` as an Excel workbook or a
/// CSV file (`format`: `xlsx` or `csv`), where a Save dialog says.
#[tauri::command(rename_all = "snake_case")]
pub async fn export_drift<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    name: String,
    format: String,
) -> CmdResult<ExportOutcome> {
    let (d, format, dir, open) = {
        let s = state.lock();
        let (d, format) =
            method_schedule_session::commands::files::drift_download(&s, &name, &format)?;
        let (dir, _, open) = crate::export::place(&s);
        (d, format, dir, open)
    };
    let (title, filter) = format.dialog_text();
    crate::export::save_dialog(
        &window,
        title,
        filter,
        format.extension(),
        d.name,
        dir,
        open.as_deref(),
        &d.bytes,
    )
}

// ---------------------------------------------------------------------------
// Pins and the order suggestion

#[tauri::command]
pub fn pin_strips<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    strips: Vec<u32>,
    pinned: bool,
) -> CmdResult {
    method_schedule_session::commands::plan::pin_strips(
        &crate::app::Win(&window),
        &*state,
        strips,
        pinned,
    )
}

#[tauri::command(rename_all = "snake_case")]
pub fn suggest_order(state: Doc, sub_board: u32) -> CmdResult<SuggestionDto> {
    method_schedule_session::commands::plan::suggest_order(&*state, sub_board)
}

#[tauri::command(rename_all = "snake_case")]
pub fn apply_suggested_order<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    sub_board: u32,
    order: Vec<u32>,
) -> CmdResult {
    method_schedule_session::commands::plan::apply_suggested_order(
        &crate::app::Win(&window),
        &*state,
        sub_board,
        order,
    )
}

/// Export for a Scheduling Tool (decision 254): the Save dialog, then the file. `format`:
/// `xlsx` or `txt`.
#[tauri::command(rename_all = "snake_case")]
pub async fn export_order<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    sub_board: u32,
    format: String,
    boneyard: bool,
) -> CmdResult<ExportOutcome> {
    let (d, dir, open) = {
        let s = state.lock();
        let d = method_schedule_session::commands::files::order_download(
            &s, sub_board, &format, boneyard,
        )?;
        let (dir, _, open) = crate::export::place(&s);
        (d, dir, open)
    };
    let (what, ext) = if format == "xlsx" {
        ("Spreadsheet", "xlsx")
    } else {
        ("Text file", "txt")
    };
    crate::export::save_dialog(
        &window,
        "Export for a scheduling tool",
        what,
        ext,
        d.name,
        dir,
        open.as_deref(),
        &d.bytes,
    )
}

/// Export for a Breakdown Tool (decision 257): the Save dialog, then the file. `format`:
/// `xlsx` or `txt`.
#[tauri::command(rename_all = "snake_case")]
pub async fn export_breakdown<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    format: String,
) -> CmdResult<ExportOutcome> {
    let (d, dir, open) = {
        let s = state.lock();
        let d = method_schedule_session::commands::files::breakdown_download(&s, &format)?;
        let (dir, _, open) = crate::export::place(&s);
        (d, dir, open)
    };
    let (what, ext) = if format == "xlsx" {
        ("Spreadsheet", "xlsx")
    } else {
        ("Text file", "txt")
    };
    crate::export::save_dialog(
        &window,
        "Export for a breakdown tool",
        what,
        ext,
        d.name,
        dir,
        open.as_deref(),
        &d.bytes,
    )
}

#[tauri::command(rename_all = "snake_case")]
pub fn preview_breakdown(state: Doc, text: String) -> CmdResult<AdditionsDto> {
    method_schedule_session::commands::plan::preview_breakdown(&*state, text)
}

#[tauri::command(rename_all = "snake_case")]
pub fn import_breakdown<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    text: String,
) -> CmdResult {
    method_schedule_session::commands::plan::import_breakdown(
        &crate::app::Win(&window),
        &*state,
        text,
    )
}

/// Import Strip Order's or Import Breakdown's file: the Open dialog, then its text. Null when cancelled.
#[tauri::command]
pub async fn pick_order<R: Runtime>(
    window: WebviewWindow<R>,
) -> CmdResult<Option<method_schedule_session::commands::files::OrderTextDto>> {
    let Some(path) = window
        .dialog()
        .file()
        .set_title("Choose the answer")
        .add_filter("CSV or text", &["csv", "txt", "tsv", "md"])
        .set_parent(&window)
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(None);
    };
    let bytes = crate::safety::read_limited(&path).map_err(|e| e.to_string())?;
    method_schedule_session::commands::files::order_text(&session::file_name(&path), &bytes)
        .map(Some)
}

#[tauri::command(rename_all = "snake_case")]
pub fn preview_order(state: Doc, sub_board: u32, text: String) -> CmdResult<OrderPreviewDto> {
    method_schedule_session::commands::plan::preview_order(&*state, sub_board, text)
}

#[tauri::command(rename_all = "snake_case")]
pub fn import_order<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    sub_board: u32,
    text: String,
) -> CmdResult {
    method_schedule_session::commands::plan::import_order(
        &crate::app::Win(&window),
        &*state,
        sub_board,
        text,
    )
}

/// Export Call Sheet Data: the Save dialog, then the file. `format`: `json` or `csv`.
#[tauri::command(rename_all = "snake_case")]
pub async fn export_call_sheet<R: Runtime>(
    window: WebviewWindow<R>,
    state: Doc,
    sub_board: u32,
    day: u32,
    format: String,
) -> CmdResult<ExportOutcome> {
    // The Save dialog opens in the schedule's folder, as every export's (decision 171).
    let (d, dir, open) = {
        let s = state.lock();
        let d = method_schedule_session::commands::files::call_sheet_download(
            &s, sub_board, day, &format,
        )?;
        let (dir, _, open) = crate::export::place(&s);
        (d, dir, open)
    };
    let csv = format == "csv";
    crate::export::save_dialog(
        &window,
        "Export call sheet data",
        if csv { "CSV file" } else { "JSON file" },
        if csv { "csv" } else { "json" },
        d.name,
        dir,
        open.as_deref(),
        &d.bytes,
    )
}

/// Print Call Sheet: the same data as the JSON export (docs/CALLSHEET.md), for the page to
/// lay out as a printed sheet (decision 207).
#[tauri::command(rename_all = "snake_case")]
pub fn call_sheet_data(state: Doc, sub_board: u32, day: u32) -> CmdResult<serde_json::Value> {
    method_schedule_session::commands::plan::call_sheet_data(&*state, sub_board, day)
}

/// How many shoot days a sub-board has, for the export's day picker.
#[tauri::command(rename_all = "snake_case")]
pub fn shoot_day_count(state: Doc, sub_board: u32) -> CmdResult<u32> {
    method_schedule_session::commands::plan::shoot_day_count(&*state, sub_board)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use method_schedule_core::drift::lock;
    use method_schedule_core::model::BoardId;
    use method_schedule_core::model::{Place, StripKind};

    fn harbor() -> Session {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/scripts/harbor-light.fountain");
        let script = session::read_script(&path).unwrap();
        let mut s = Session::new();
        s.import_script(&script).unwrap();
        s.edit(|x| {
            let b = x.boards[0].id;
            let sb = x.boards[0].sub_boards[0].id;
            let ids: Vec<_> = x.boards[0].boneyard.iter().map(|st| st.id).collect();
            let at = Place {
                sub_board: Some(sb),
                index: 0,
            };
            x.move_strips(b, &ids, at).map_err(|e| e.to_string())?;
            x.set_start(b, sb, "2027-03-01".parse().ok())
                .map_err(|e| e.to_string())?;
            for i in [3, 7] {
                x.insert_strip(
                    b,
                    StripKind::DayBreak,
                    Place {
                        sub_board: Some(sb),
                        index: i,
                    },
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .unwrap();
        s
    }

    #[test]
    fn call_times_locations_and_the_timeline() {
        let mut s = harbor();
        let sub = s.schedule().boards[0].sub_boards[0].id.0;
        let t = timeline_view(s.schedule(), sub, None).unwrap();
        assert_eq!(t.days.len(), 2);
        assert_eq!(t.long_day, "12:00");
        let day = t.days[0].day;
        s.edit(|x| set_call(x, day, "6:30")).unwrap();
        assert!(s
            .edit(|x| set_call(x, day, "25:00"))
            .unwrap_err()
            .starts_with("\"25:00\" is not a time"));
        let t = timeline_view(s.schedule(), sub, Some(day)).unwrap();
        assert_eq!(t.days[0].call, "06:30");
        assert_eq!(t.focus, 0);
        s.edit(|x| set_call(x, day, "")).unwrap();
        assert!(s.schedule().plan.call_times.is_empty());
        s.edit(|x| set_long(x, "10:30")).unwrap();
        assert_eq!(
            timeline_view(s.schedule(), sub, None).unwrap().long_day,
            "10:30"
        );
        // Locations: placed, read back, refused half typed, taken off.
        s.edit(|x| place_location(x, "Harbor", "41.5", "-70.6", "", ""))
            .unwrap();
        let l = locations_view(s.schedule());
        let h = l.iter().find(|x| x.name == "Harbor").unwrap();
        assert_eq!(
            (h.latitude.as_str(), h.utc_offset.as_str()),
            ("41.5", "-04:00")
        );
        assert_eq!(h.daylight_saving, "");
        // A daylight saving rule (decision 193): the standard offset, an hour more in summer.
        s.edit(|x| place_location(x, "Harbor", "41.5", "-70.6", "-5", "us_canada"))
            .unwrap();
        let l = locations_view(s.schedule());
        let h = l.iter().find(|x| x.name == "Harbor").unwrap();
        assert_eq!(
            (h.utc_offset.as_str(), h.daylight_saving.as_str()),
            ("-05:00", "us_canada")
        );
        let g = s.schedule().plan.location("harbor").unwrap();
        assert_eq!(g.offset_on("2027-07-01".parse().unwrap()), -240);
        assert_eq!(g.offset_on("2027-01-01".parse().unwrap()), -300);
        assert!(s
            .edit(|x| place_location(x, "Harbor", "41.5", "-70.6", "-5", "mars"))
            .is_err());
        assert!(s
            .edit(|x| place_location(x, "Harbor", "41.5", "", "", ""))
            .is_err());
        s.edit(|x| place_location(x, "Harbor", "", "", "", ""))
            .unwrap();
        assert!(s.schedule().plan.locations.is_empty());
    }

    /// Decision 192: the timeline lists what runs past wrap, and the push is one undo step.
    #[test]
    fn what_runs_past_wrap_moves_as_one_undo_step() {
        let mut s = harbor();
        let sub = s.schedule().boards[0].sub_boards[0].id.0;
        s.edit(|x| {
            for h in &mut x.sheets {
                h.shoot_time = Some(method_schedule_core::model::Minutes(300));
            }
            Ok(())
        })
        .unwrap();
        // Day 1 has three five-hour scenes: the third ends 15:00 after the call.
        let t = timeline_view(s.schedule(), sub, None).unwrap();
        let d = &t.days[0];
        assert_eq!((d.next, d.push.len()), (Some(2), 1));
        assert!(
            d.past_wrap
                .ends_with("They would move to the start of day 2."),
            "{}",
            d.past_wrap
        );
        // The last day has nowhere to go: said, but nothing to push.
        let last = t.days.last().unwrap();
        assert_eq!(last.next, None);
        assert!(last.push.is_empty());
        let before = s.schedule().clone();
        let err = s.edit(|x| push_past(x, sub, 1, &[])).unwrap_err();
        assert!(
            err.starts_with("The day changed since the preview"),
            "{err}"
        );
        assert_eq!(s.edit(|x| push_past(x, sub, 1, &d.push)).unwrap(), 1);
        let t = timeline_view(s.schedule(), sub, None).unwrap();
        assert!(t.days[0].past_wrap.is_empty());
        assert_eq!(t.days[1].entries[0].strip, d.push[0]);
        assert!(s.undo());
        assert_eq!(*s.schedule(), before);
    }

    #[test]
    fn rest_locks_order_and_call_sheet() {
        let mut s = harbor();
        let board = s.schedule().boards[0].id.0;
        let sub = s.schedule().boards[0].sub_boards[0].id.0;
        let cast = s.schedule().cast().unwrap().0;
        s.edit(|x| set_minimum(x, cast, "12")).unwrap();
        let r = rest_view(s.schedule(), board).unwrap();
        assert_eq!(r.turnarounds[0].minimum, "12:00");
        assert!(r.unchecked > 0);
        // Lock, move a strip, drift.
        s.edit(|x| lock(x, BoardId(board), "White", None).map_err(upper))
            .unwrap();
        let d = drift_view(s.schedule(), "white").unwrap();
        assert!(d.actors.is_empty());
        let sug = suggestion_view(s.schedule(), sub).unwrap();
        assert_eq!(sug.rows[0].before, sug.rows[0].after);
        let order = sug.order.clone();
        s.edit(|x| apply_order(x, sub, &order)).unwrap();
        assert!(s.edit(|x| apply_order(x, sub, &[1, 2])).is_err());
        let bytes = call_sheet_bytes(s.schedule(), sub, 1, false).unwrap();
        assert!(String::from_utf8(bytes)
            .unwrap()
            .contains("method-schedule-callsheet"));
        assert!(call_sheet_bytes(s.schedule(), sub, 9, true).is_err());
        let v: serde_json::Value =
            serde_json::from_slice(&call_sheet_bytes(s.schedule(), sub, 1, false).unwrap())
                .unwrap();
        assert_eq!(v["format"], "method-schedule-callsheet");
        assert!(v["scenes"].is_array() && v["cast"].is_array() && v["notes"].is_array());
    }

    /// The harness's fake (harness/fake-plan.js) refuses with Rust's words: each message,
    /// less the value typed at its start and its full stop, is in the fake's source.
    #[test]
    fn the_harness_fake_refuses_in_the_same_words() {
        let fake = include_str!("../harness/fake-plan.js");
        let mut s = harbor();
        let sub = s.schedule().boards[0].sub_boards[0].id.0;
        let cast = s.schedule().cast().unwrap().0;
        let mut said = Vec::new();
        for (lat, lon, off) in [
            ("41.5", "", ""),
            ("4x", "1", ""),
            ("91", "1", ""),
            ("1.1234567", "1", ""),
            ("1", "1", "+15"),
        ] {
            said.push(
                s.edit(|x| place_location(x, "Harbor", lat, lon, off, ""))
                    .unwrap_err(),
            );
        }
        said.push(
            s.edit(|x| place_location(x, "Harbor", "1", "1", "", "mars"))
                .unwrap_err(),
        );
        for v in ["25", "x"] {
            said.push(s.edit(|x| set_long(x, v)).unwrap_err());
        }
        said.push(s.edit(|x| set_minimum(x, cast, "49")).unwrap_err());
        said.push(s.edit(|x| apply_order(x, sub, &[1, 2])).unwrap_err());
        said.push(s.edit(|x| push_past(x, sub, 1, &[1, 2])).unwrap_err());
        for m in &said {
            let rest = match m.strip_prefix('"') {
                Some(r) => &r[r.find('"').unwrap() + 1..],
                None => m.as_str(),
            };
            let rest = rest.trim_end_matches('.');
            assert!(fake.contains(rest), "the fake never says {m:?}");
        }
        assert!(fake.contains("That revision is no longer waiting; pick the script again."));
        assert!(fake.contains("Only scene strips can be pinned."));
        assert!(fake.contains("into the suggested order. Undo puts them back."));
        assert!(fake.contains("to the start of day ${day + 1}. Undo puts them back."));
        assert!(fake.contains("They would move to the start of day"));
        assert!(fake.contains("the last shoot day: add a day break after it first."));
    }

    #[test]
    fn a_revision_preview_changes_nothing() {
        let s = harbor();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/scripts/harbor-light.fountain");
        let script = session::read_script(&path).unwrap();
        let before = s.schedule().clone();
        let (matched, changed, added, omitted, lines) =
            revision_preview(s.schedule(), &script, false).unwrap();
        assert_eq!(*s.schedule(), before);
        assert_eq!((added, omitted), (0, 0));
        assert_eq!(matched, script.scenes.len());
        assert_eq!(changed, 0);
        assert!(lines[0].contains("scenes matched"));
        assert!(read_script(&path, true, 56).is_err());
    }
}
