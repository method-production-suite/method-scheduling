//! The desktop commands that show an Open or Save dialog, for a host with no file system:
//! a file the person picked comes in as [`FileIn`] (its name and its bytes as base64) where
//! the desktop shows an Open dialog, and a file to keep goes back in [`Downloads`] where
//! the desktop shows a Save dialog and writes it. Pictures (an element's or a sheet's) are
//! kept by the host in its picture store ([`Host::put_image`]), by the name the schedule
//! stores. Method Budget's host has the same shapes.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use method_schedule_core::fountain;

use super::{args, finish, reply, DocState, Error, Host, W};
use crate::changes::{
    compare, conflict_dto, groups, merge_into, merge_notice, read_picks, ConflictDto, GroupDto,
};
use crate::commands::files;
use crate::export::ExportOutcome;
use crate::plan::{revision_preview, upper, RevisionDto};
use crate::session::{self, Session};
use crate::{elements, split, templates};
use method_schedule_core::diff::diff;
use method_schedule_core::merge::{merge_with, Side};
use method_schedule_core::revise::{revise, revision_text};
use method_schedule_core::Schedule;

/// The commands here, each taking a file (`file`) or giving files back (`downloads`).
pub(super) const COMMANDS: &[&str] = &[
    "new_schedule",
    "open_schedule",
    "open_sample",
    "new_from_template",
    "save_schedule",
    "save_template",
    "import_script",
    "import_script_tags",
    "import_layouts",
    "export_layouts",
    "export_report",
    "export_budget",
    "export_calendar",
    "export_order",
    "export_breakdown",
    "pick_order",
    "export_call_sheet",
    "export_drift",
    "revise_pick",
    "revise_apply",
    "what_changed",
    "merge_preview",
    "merge_apply",
    "add_element_image",
    "add_sheet_image",
    "add_location_map",
    "element_image",
    "sheet_image",
    "location_map",
];

/// The ones that change no open schedule: allowed while the host is read-only. Opening a
/// file opens a new schedule beside the others, which is read-only too.
pub(super) const READS: &[&str] = &[
    "new_schedule",
    "open_schedule",
    "open_sample",
    "new_from_template",
    "save_schedule",
    "save_template",
    "export_layouts",
    "export_report",
    "export_budget",
    "export_calendar",
    "export_order",
    "export_breakdown",
    "pick_order",
    "export_call_sheet",
    "export_drift",
    "element_image",
    "sheet_image",
    "location_map",
    "revise_pick",
    "what_changed",
    "merge_preview",
];

/// A file the person picked, as a host hands it in where the desktop shows an Open
/// dialog. The name is only shown and read for its extension (no path); the bytes are one
/// base64 string in the JSON ([`super::b64_encode`]).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct FileIn {
    pub name: String,
    #[serde(with = "super::b64")]
    pub bytes: Vec<u8>,
}

/// A file for the person to keep, where the desktop shows a Save dialog and writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FileOut {
    pub name: String,
    #[serde(with = "super::b64")]
    pub bytes: Vec<u8>,
}

/// The reply of a command that saves a file on the desktop: the desktop's reply as after
/// the save (a file's name where the desktop names the file it wrote), and beside it
/// `downloads`, the files themselves, for the host to offer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Downloads<T> {
    #[serde(flatten)]
    pub reply: T,
    pub downloads: Vec<FileOut>,
}

impl Downloads<ExportOutcome> {
    /// One file, reported as the desktop reports a finished export.
    pub fn one(name: String, bytes: Vec<u8>) -> Downloads<ExportOutcome> {
        Downloads {
            reply: ExportOutcome {
                done: true,
                file: Some(name.clone()),
            },
            downloads: vec![FileOut { name, bytes }],
        }
    }
}

/// A revision picked and previewed by `revise_pick`, applied by `revise_apply` with its
/// token: the script is read once, so the merge is the one the preview showed.
pub(super) struct Revision {
    token: u64,
    doc: Option<u32>,
    script: fountain::ImportedScript,
    tags: bool,
}

/// A file in the most a schedule file may be (the desktop's `read_limited`).
const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Deserialize)]
struct FileArg {
    file: FileIn,
    #[serde(default)]
    lines_per_page: Option<u32>,
    /// `open_schedule`: the schedule's pictures, picked with it ([`stored_pictures`]).
    #[serde(default)]
    pictures: Vec<FileIn>,
}

/// Every picture path a schedule stores, on its elements and sheets and as locations' maps.
fn stored_pictures(s: &method_schedule_core::Schedule) -> Vec<String> {
    let mut out: Vec<String> = s
        .elements
        .iter()
        .flat_map(|e| e.images.iter())
        .chain(s.sheets.iter().flat_map(|h| h.images.iter()))
        .chain(s.plan.location_guides.iter().filter_map(|g| g.map.as_ref()))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The last part of a stored picture path, which a download is named and a picked file is
/// matched by.
fn picture_file_name(stored: &str) -> &str {
    stored.rsplit(['/', '\\']).next().unwrap_or(stored)
}

#[derive(Deserialize)]
struct ReviseArgs {
    file: FileIn,
    #[serde(default)]
    tags: bool,
    #[serde(default)]
    lines_per_page: Option<u32>,
}

#[derive(Deserialize)]
struct TokenArg {
    token: u64,
    #[serde(default)]
    doc: Option<u32>,
}

#[derive(Deserialize)]
struct AgainstArgs {
    against: String,
    #[serde(default)]
    file: Option<FileIn>,
    #[serde(default)]
    doc: Option<u32>,
}

#[derive(Deserialize)]
struct FormatArg {
    format: String,
}

#[derive(Deserialize)]
struct OrderArgs {
    sub_board: u32,
    format: String,
    #[serde(default)]
    boneyard: bool,
}

#[derive(Deserialize)]
struct SubArg {
    sub_board: u32,
}

#[derive(Deserialize)]
struct ReportArgs {
    sub_board: u32,
    report: String,
    format: String,
}

/// Export Calendar's arguments: the sub-board, and a person for their own calendar.
#[derive(Deserialize)]
struct CalendarArgs {
    sub_board: u32,
    #[serde(default)]
    person: Option<u32>,
}

#[derive(Deserialize)]
struct CallSheetArgs {
    sub_board: u32,
    day: u32,
    format: String,
}

#[derive(Deserialize)]
struct DriftArgs {
    name: String,
    format: String,
}

#[derive(Deserialize)]
struct IdsArg {
    #[serde(default)]
    ids: Vec<u32>,
}

#[derive(Deserialize)]
struct ImageArgs {
    #[serde(alias = "sheet")]
    element: u32,
    file: FileIn,
}

#[derive(Deserialize)]
struct MapArgs {
    name: String,
    file: FileIn,
}

#[derive(Deserialize)]
struct MapOfArgs {
    name: String,
}

#[derive(Deserialize)]
struct ImageAtArgs {
    #[serde(alias = "sheet")]
    element: u32,
    at: usize,
}

/// `merge_preview` and `merge_apply` (decision 239): theirs in `file`, the version both
/// copies started from in `base_file` (`base: "file"`, the default) or the schedule as last
/// opened or saved here (`base: "saved"`), and the picks for the conflicts by key.
#[derive(Deserialize)]
struct MergeArgs {
    file: FileIn,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    base_file: Option<FileIn>,
    #[serde(default)]
    picks: BTreeMap<String, String>,
    /// `merge_apply`: theirs' pictures, picked with it, as `open_schedule` takes them.
    #[serde(default)]
    pictures: Vec<FileIn>,
}

/// What a merge would do to the schedule in front, nothing changed yet: the desktop's
/// merge preview without its list of backups to pick the base from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HostMergeDto {
    /// Theirs' file name, and the schedule in front's.
    pub theirs: String,
    pub ours: String,
    /// The base: its file name, or "NAME as last saved".
    pub base: String,
    pub conflicts: Vec<ConflictDto>,
    /// What the merge changes in the schedule in front, grouped.
    pub count: usize,
    pub changes: Vec<GroupDto>,
    /// Things of theirs given new ids.
    pub renumbered: usize,
    /// Where the merge fell back to ours so the result hangs together.
    pub fallbacks: Vec<String>,
}

fn too_large(f: &FileIn) -> Result<(), Error> {
    if f.bytes.len() > MAX_FILE_BYTES {
        return Err(Error::Refused(format!("{} is too large to open.", f.name)));
    }
    Ok(())
}

fn file_arg(command: &str, a: &Value) -> Result<FileArg, Error> {
    let f: FileArg = args(command, a)?;
    if f.file.bytes.len() > MAX_FILE_BYTES {
        return Err(Error::Refused(format!(
            "{} is too large to open.",
            f.file.name
        )));
    }
    Ok(f)
}

/// The schedule's file name stem, as the desktop's exports start their names.
fn stem(s: &Session) -> String {
    s.path()
        .and_then(Path::file_stem)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| crate::export::safe_file_stem(&s.schedule().title))
}

/// A picture's name in the picture store: `images/` and the picked file's name, made safe
/// and kept apart from a different picture of the same name.
fn image_name(host: &Host, file: &FileIn) -> String {
    let base = Path::new(&file.name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base = crate::export::safe_file_stem(&base);
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (base.clone(), String::new()),
    };
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("images/{stem}{ext}")
        } else {
            format!("images/{stem} ({n}){ext}")
        };
        match host.images.get(&name) {
            Some(b) if *b != file.bytes => n += 1,
            _ => return name,
        }
    }
}

impl Host {
    /// Keeps a picture's bytes under the name a schedule stores for it (`images/...`), as
    /// a host restores its picture store when it opens a schedule it kept.
    pub fn put_image(&mut self, name: &str, bytes: Vec<u8>) {
        self.images.insert(name.to_string(), bytes);
    }

    /// The bytes kept under a picture's name.
    pub fn image(&self, name: &str) -> Option<&[u8]> {
        self.images.get(name).map(Vec::as_slice)
    }

    /// Every picture's name, for a host saving its picture store beside a schedule.
    pub fn image_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.images.keys().cloned().collect();
        v.sort();
        v
    }

    /// A picked picture into the store, or why it can't be one.
    fn take_image(&mut self, file: &FileIn) -> Result<String, Error> {
        if elements::image_type(Path::new(&file.name)).is_none()
            || elements::image_data_url(&file.bytes).is_none()
        {
            return Err(Error::Refused(format!(
                "{} isn't a picture Method Schedule can show (PNG, JPEG, GIF or WebP, up to 8 MB).",
                file.name
            )));
        }
        let name = image_name(self, file);
        self.images.insert(name.clone(), file.bytes.clone());
        Ok(name)
    }

    /// A schedule's pictures, picked with it, go in the store under the paths it stores,
    /// matched by file name; a picked file it doesn't use is left out.
    fn take_pictures(&mut self, schedule: &Schedule, pictures: &[FileIn]) {
        for stored in stored_pictures(schedule) {
            let name = picture_file_name(&stored);
            if let Some(p) = pictures
                .iter()
                .find(|p| Path::new(&p.name).file_name().and_then(|n| n.to_str()) == Some(name))
            {
                if elements::image_data_url(&p.bytes).is_some() {
                    self.images.insert(stored.clone(), p.bytes.clone());
                }
            }
        }
    }

    /// The base and theirs of a merge, read from the files handed in, with the base's label.
    fn merge_inputs(
        &self,
        m: &MergeArgs,
        doc: Option<u32>,
        name: &str,
    ) -> Result<(Schedule, String, Schedule, BTreeMap<String, Side>), Error> {
        too_large(&m.file)?;
        let picks = read_picks(&m.picks)?;
        let theirs = session::parse_schedule(&m.file.bytes, Path::new(&m.file.name))?;
        let (base, label) = match m.base.as_deref().unwrap_or("file") {
            "file" => {
                let f = m.base_file.as_ref().ok_or(
                    "Pick the version both copies started from: a merge needs it to tell \
                     who changed what.",
                )?;
                too_large(f)?;
                (
                    session::parse_schedule(&f.bytes, Path::new(&f.name))?,
                    f.name.clone(),
                )
            }
            "saved" => {
                let id = doc.or(self.front).unwrap_or(0);
                let base = self
                    .saved
                    .get(&id)
                    .cloned()
                    .ok_or("This schedule hasn't been opened from or saved to a file yet.")?;
                (base, format!("{name} as last saved"))
            }
            _ => return Err("Unknown base.".into()),
        };
        Ok((base, label, theirs, picks))
    }

    /// Runs one of [`COMMANDS`] on `state` (the schedule in front, or `doc`), or `None`
    /// for any other command.
    pub(super) fn run_file(
        &mut self,
        command: &str,
        a: &Value,
        state: Option<DocState>,
    ) -> Option<Result<Value, Error>> {
        if !COMMANDS.contains(&command) {
            return None;
        }
        let open = |host: &mut Host, s: Session, notice: Option<String>| -> Result<Value, Error> {
            reply(Ok(host.add_doc(s, notice)?))
        };
        let need = || {
            state
                .clone()
                .ok_or_else(|| Error::Refused("No schedule is open.".into()))
        };
        Some((|| -> Result<Value, Error> {
            match command {
                "new_schedule" => open(self, Session::new(), None),
                "open_sample" => {
                    for (name, bytes) in session::SAMPLE_IMAGES {
                        self.images.insert((*name).to_string(), bytes.to_vec());
                    }
                    open(
                        self,
                        session::sample_session()?,
                        Some(session::SAMPLE_NOTICE.into()),
                    )
                }
                "open_schedule" => {
                    let f = file_arg(command, a)?;
                    let schedule = session::parse_schedule(&f.file.bytes, Path::new(&f.file.name))?;
                    self.take_pictures(&schedule, &f.pictures);
                    let s = Session::with_schedule(schedule, Some(f.file.name.clone().into()));
                    reply(Ok(self.add_saved_doc(s)?))
                }
                "new_from_template" => {
                    let f = file_arg(command, a)?;
                    let schedule = session::parse_schedule(&f.file.bytes, Path::new(&f.file.name))?;
                    let notice = format!("A new schedule from the template {}.", f.file.name);
                    open(self, templates::session_from(&schedule), Some(notice))
                }
                "save_schedule" => {
                    let state = need()?;
                    let mut s = state.lock();
                    // A download is the same schedule kept again: an id if it has none
                    // (decision 251).
                    s.id_for_save(false);
                    let name = format!("{}.{}", stem(&s), session::EXTENSION);
                    let view = finish(&W, &s, None)?;
                    let doc = args::<super::DocArg>(command, a)?.doc.or(self.front);
                    if let Some(id) = doc {
                        self.saved.insert(id, s.schedule().clone());
                    }
                    // Its pictures from the store beside it, each under its own file name, so
                    // opening them together brings them back.
                    let mut downloads = vec![FileOut {
                        name,
                        bytes: s.file_text().into_bytes(),
                    }];
                    for stored in stored_pictures(s.schedule()) {
                        if let Some(bytes) = self.images.get(&stored) {
                            downloads.push(FileOut {
                                name: picture_file_name(&stored).to_string(),
                                bytes: bytes.clone(),
                            });
                        }
                    }
                    reply(Ok(Downloads {
                        reply: view,
                        downloads,
                    }))
                }
                "save_template" => {
                    let state = need()?;
                    let d = files::template_download(&state.lock());
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "import_script" | "import_script_tags" => {
                    let f = file_arg(command, a)?;
                    let state = need()?;
                    let lines = f.lines_per_page.unwrap_or(self.prefs.fountain_lines);
                    let mut s = state.lock();
                    let notice = if command == "import_script_tags" {
                        let script = files::tagged_script(&f.file.name, &f.file.bytes)?;
                        files::import_tagged(&mut s, &script)?
                    } else {
                        let script =
                            session::parse_script(f.file.bytes, Path::new(&f.file.name), lines)?;
                        files::import_script(&mut s, &script)?
                    };
                    reply(finish(&W, &s, Some(notice)))
                }
                "import_layouts" => {
                    let f = file_arg(command, a)?;
                    let state = need()?;
                    let mut s = state.lock();
                    let notice = files::load_layouts_bytes(&mut s, &f.file.bytes)?;
                    reply(finish(&W, &s, Some(notice)))
                }
                "export_layouts" => {
                    let i: IdsArg = args(command, a)?;
                    let state = need()?;
                    let d = files::layouts_download(&state.lock(), &i.ids)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "export_report" => {
                    let r: ReportArgs = args(command, a)?;
                    let state = need()?;
                    let (d, _) =
                        files::report_download(&state.lock(), r.sub_board, &r.report, &r.format)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "export_budget" => {
                    let r: SubArg = args(command, a)?;
                    let state = need()?;
                    let d = files::budget_download(&state.lock(), r.sub_board)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "export_calendar" => {
                    let r: CalendarArgs = args(command, a)?;
                    let state = need()?;
                    let d = files::calendar_download(&state.lock(), r.sub_board, r.person, None)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "export_order" => {
                    let r: OrderArgs = args(command, a)?;
                    let state = need()?;
                    let d =
                        files::order_download(&state.lock(), r.sub_board, &r.format, r.boneyard)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "export_breakdown" => {
                    let r: FormatArg = args(command, a)?;
                    let state = need()?;
                    let d = files::breakdown_download(&state.lock(), &r.format)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "pick_order" => {
                    let f = file_arg(command, a)?;
                    reply(files::order_text(&f.file.name, &f.file.bytes))
                }
                "export_call_sheet" => {
                    let r: CallSheetArgs = args(command, a)?;
                    let state = need()?;
                    let d =
                        files::call_sheet_download(&state.lock(), r.sub_board, r.day, &r.format)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "revise_pick" => {
                    let r: ReviseArgs = args(command, a)?;
                    if r.file.bytes.len() > MAX_FILE_BYTES {
                        return Err(format!("{} is too large to open.", r.file.name).into());
                    }
                    let state = need()?;
                    let lines = r.lines_per_page.unwrap_or(self.prefs.fountain_lines);
                    let script = if r.tags {
                        files::tagged_script(&r.file.name, &r.file.bytes)?
                    } else {
                        session::parse_script(r.file.bytes.clone(), Path::new(&r.file.name), lines)?
                    };
                    let (matched, changed, added, omitted, lines) =
                        revision_preview(state.lock().schedule(), &script, r.tags)?;
                    self.tokens += 1;
                    let token = self.tokens;
                    let doc = args::<super::DocArg>(command, a)?.doc.or(self.front);
                    self.revision = Some(Revision {
                        token,
                        doc,
                        script,
                        tags: r.tags,
                    });
                    reply(Ok(RevisionDto {
                        token,
                        file: r.file.name,
                        matched,
                        changed,
                        added,
                        omitted,
                        lines,
                    }))
                }
                "revise_apply" => {
                    let t: TokenArg = args(command, a)?;
                    let doc = t.doc.or(self.front);
                    let pending = self
                        .revision
                        .take()
                        .filter(|x| x.token == t.token && x.doc == doc)
                        .ok_or("That revision is no longer waiting; pick the script again.")?;
                    let state = need()?;
                    let mut s = state.lock();
                    let first = s.edit(|x| {
                        let cast = x.cast_or_add();
                        let r = revise(
                            x,
                            &pending.script,
                            cast,
                            pending.tags,
                            crate::clock::today(),
                        )
                        .map_err(upper)?;
                        Ok(revision_text(x, &r)
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .to_string())
                    })?;
                    let notice = format!("Revision merged: {first} Undo takes it back.");
                    reply(finish(&W, &s, Some(notice)))
                }
                "what_changed" => {
                    let w: AgainstArgs = args(command, a)?;
                    let state = need()?;
                    let name = state.lock().display_name();
                    let (older, from) = match w.against.as_str() {
                        "file" => {
                            let f = w.file.ok_or("Pick a schedule to compare with.")?;
                            let older = session::parse_schedule(&f.bytes, Path::new(&f.name))?;
                            (older, f.name)
                        }
                        "saved" => {
                            let id = w.doc.or(self.front).unwrap_or(0);
                            let older = self
                                .saved
                                .get(&id)
                                .cloned()
                                .ok_or("This schedule hasn't been saved to a file yet.")?;
                            (older, format!("{name} as last saved"))
                        }
                        "backup" => {
                            return Err(
                                "Backups are kept by the Method Schedule app, not in the browser."
                                    .into(),
                            );
                        }
                        _ => return Err("Unknown comparison.".into()),
                    };
                    let newer = state.lock().schedule().clone();
                    reply(Ok(compare(
                        &older,
                        &newer,
                        from,
                        format!("{name} as it is now"),
                    )))
                }
                "merge_preview" => {
                    let m: MergeArgs = args(command, a)?;
                    let doc = args::<super::DocArg>(command, a)?.doc;
                    let state = need()?;
                    let (ours, name) = {
                        let s = state.lock();
                        (s.schedule().clone(), s.display_name())
                    };
                    let (base, label, theirs, picks) = self.merge_inputs(&m, doc, &name)?;
                    let merged = merge_with(&base, &ours, &theirs, Side::Ours, &picks);
                    let d = diff(&ours, &merged.schedule);
                    reply(Ok(HostMergeDto {
                        theirs: m.file.name,
                        ours: name,
                        base: label,
                        conflicts: merged.conflicts.iter().map(conflict_dto).collect(),
                        count: d.changes.len(),
                        changes: groups(&d),
                        renumbered: merged.renumbered,
                        fallbacks: merged.fallbacks,
                    }))
                }
                "merge_apply" => {
                    let m: MergeArgs = args(command, a)?;
                    let doc = args::<super::DocArg>(command, a)?.doc;
                    let state = need()?;
                    let name = state.lock().display_name();
                    let (base, _, theirs, picks) = self.merge_inputs(&m, doc, &name)?;
                    self.take_pictures(&theirs, &m.pictures);
                    let mut s = state.lock();
                    let before = s.schedule().clone();
                    let merged = s.edit(|x| Ok(merge_into(&base, x, &theirs, &picks)))?;
                    let notice = merge_notice(&m.file.name, &merged, before == merged.schedule);
                    reply(finish(&W, &s, Some(notice)))
                }
                "export_drift" => {
                    let r: DriftArgs = args(command, a)?;
                    let state = need()?;
                    let (d, _) = files::drift_download(&state.lock(), &r.name, &r.format)?;
                    reply(Ok(Downloads::one(d.name, d.bytes)))
                }
                "add_element_image" | "add_sheet_image" => {
                    let i: ImageArgs = args(command, a)?;
                    let state = need()?;
                    let stored = self.take_image(&i.file)?;
                    let mut s = state.lock();
                    if command == "add_element_image" {
                        s.edit(|x| elements::add_image(x, i.element, stored))?;
                    } else {
                        s.edit(|x| split::add_image(x, i.element, stored))?;
                    }
                    reply(finish(&W, &s, None))
                }
                "add_location_map" => {
                    let i: MapArgs = args(command, a)?;
                    let state = need()?;
                    let stored = self.take_image(&i.file)?;
                    let mut s = state.lock();
                    s.edit(|x| crate::plan::set_guide_map(x, &i.name, Some(stored)))?;
                    reply(finish(&W, &s, None))
                }
                "location_map" => {
                    let i: MapOfArgs = args(command, a)?;
                    let state = need()?;
                    let s = state.lock();
                    let url = s
                        .schedule()
                        .plan
                        .location_guide(&i.name)
                        .and_then(|g| g.map.as_deref())
                        .and_then(|stored| self.image(stored))
                        .and_then(elements::image_data_url);
                    reply(Ok(url))
                }
                "element_image" | "sheet_image" => {
                    let i: ImageAtArgs = args(command, a)?;
                    let state = need()?;
                    let s = state.lock();
                    let stored = if command == "element_image" {
                        elements::image_of(s.schedule(), i.element, i.at)?
                    } else {
                        split::image_of(s.schedule(), i.element, i.at)?
                    };
                    let url = self.image(&stored).and_then(elements::image_data_url);
                    reply(Ok(url))
                }
                _ => Err(Error::UnknownCommand(command.to_string())),
            }
        })())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{b64_encode, Host};
    use serde_json::{json, Value};

    fn file(name: &str, bytes: &[u8]) -> Value {
        json!({ "name": name, "bytes": b64_encode(bytes) })
    }

    /// A 1 by 1 PNG, the smallest picture the sniffer takes.
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
        0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0,
    ];

    fn sample() -> (Host, Value) {
        let mut h = Host::new();
        let v = h.dispatch("open_sample", &Value::Null).unwrap();
        (h, v)
    }

    #[test]
    fn the_file_commands_are_their_own() {
        for c in super::COMMANDS {
            assert!(
                !super::super::COMMANDS.contains(c),
                "{c} is in the dispatch too"
            );
        }
        for c in super::READS {
            assert!(super::COMMANDS.contains(c), "{c}");
        }
        assert!(super::super::commands().contains(&"export_report"));
    }

    #[test]
    fn schedules_open_from_files_and_save_as_downloads() {
        let (mut h, opened) = sample();
        assert_eq!(opened["doc"], 1);
        assert!(opened["view"]["notice"]
            .as_str()
            .unwrap()
            .contains("Field Station"));
        let saved = h.dispatch("save_schedule", &json!({})).unwrap();
        let d = &saved["downloads"][0];
        assert!(d["name"].as_str().unwrap().ends_with(".mtsc"), "{d}");
        let bytes = super::super::b64_decode(d["bytes"].as_str().unwrap()).unwrap();
        assert!(
            saved["title"].is_string(),
            "the reply is the view, as the desktop's"
        );
        // The download opens again as a second schedule, the same schedule.
        let again = h
            .dispatch(
                "open_schedule",
                &json!({ "file": file("again.mtsc", &bytes) }),
            )
            .unwrap();
        assert_eq!(again["doc"], 2);
        assert_eq!(again["view"]["title"], opened["view"]["title"]);
        let t = h.dispatch("save_template", &json!({ "doc": 2 })).unwrap();
        let tb = super::super::b64_decode(t["downloads"][0]["bytes"].as_str().unwrap()).unwrap();
        assert_eq!(t["done"], true);
        let from = h
            .dispatch("new_from_template", &json!({ "file": file("t.mtst", &tb) }))
            .unwrap();
        assert_eq!(from["view"]["title"], "Untitled");
        let bad = h.dispatch("open_schedule", &json!({ "file": file("x.mtsc", b"{}") }));
        assert!(bad.unwrap_err().message().starts_with("x.mtsc"));
        let not_b64 = h.dispatch(
            "open_schedule",
            &json!({ "file": { "name": "x", "bytes": "*" } }),
        );
        assert!(matches!(not_b64, Err(super::Error::BadArguments { .. })));
    }

    #[test]
    fn a_script_imports_from_its_bytes() {
        let mut h = Host::new();
        h.dispatch("new_schedule", &Value::Null).unwrap();
        let script = b"Title: Dry Creek\n\nINT. RANGER STATION - DAY\n\nA radio crackles.\n\nEXT. RIDGE - NIGHT\n\nWind.\n";
        let v = h
            .dispatch(
                "import_script",
                &json!({ "file": file("dry-creek.fountain", script) }),
            )
            .unwrap();
        assert_eq!(v["title"], "Dry Creek");
        assert!(
            v["notice"].as_str().unwrap().contains('2'),
            "{}",
            v["notice"]
        );
        let tags = h.dispatch(
            "import_script_tags",
            &json!({ "file": file("dry-creek.fountain", script) }),
        );
        assert!(tags.unwrap_err().message().contains(".fdx"));
    }

    #[test]
    fn exports_come_back_as_downloads_named_as_the_desktop_names_them() {
        let (mut h, v) = sample();
        let sub = v["view"]["board"]["sub_boards"][0]["id"].as_u64().unwrap();
        let r = h
            .dispatch(
                "export_report",
                &json!({ "sub_board": sub, "report": "dood", "format": "csv" }),
            )
            .unwrap();
        assert_eq!(r["done"], true);
        let name = r["downloads"][0]["name"].as_str().unwrap();
        assert!(name.ends_with(" - Day Out of Days.csv"), "{name}");
        assert_eq!(r["file"], name);
        let x = h
            .dispatch(
                "export_report",
                &json!({ "sub_board": sub, "report": "one_line", "format": "xlsx" }),
            )
            .unwrap();
        let bytes = super::super::b64_decode(x["downloads"][0]["bytes"].as_str().unwrap()).unwrap();
        assert_eq!(&bytes[..2], b"PK", "a workbook is a zip");
        let budget = h.dispatch("export_budget", &json!({ "sub_board": sub }));
        assert!(budget.is_ok() || budget.unwrap_err().message().contains("start date"));
        let cal = h.dispatch("export_calendar", &json!({ "sub_board": sub }));
        match cal {
            Ok(x) => assert!(x["downloads"][0]["name"]
                .as_str()
                .unwrap()
                .ends_with("Shoot Days.ics")),
            Err(e) => assert!(e.message().contains("start date")),
        }
        // Decision 254: the scenes out, an order back as a file, previewed, applied, undone.
        let list = h
            .dispatch(
                "export_order",
                &json!({ "sub_board": sub, "format": "txt", "boneyard": false }),
            )
            .unwrap();
        let name = list["downloads"][0]["name"].as_str().unwrap();
        assert!(name.ends_with("Scenes to Schedule.txt"), "{name}");
        let list =
            super::super::b64_decode(list["downloads"][0]["bytes"].as_str().unwrap()).unwrap();
        let list = String::from_utf8(list).unwrap();
        let answer: String = list
            .split("\nSCENES\n")
            .nth(1)
            .unwrap()
            .lines()
            .map_while(|l| l.split(',').next().filter(|k| !k.is_empty()))
            .skip(1)
            .map(|k| format!("{k},1\n"))
            .collect();
        let answer = format!("Strip ID,Day\n{answer}");
        let picked = h
            .dispatch(
                "pick_order",
                &json!({ "file": { "name": "a.csv", "bytes": super::super::b64_encode(answer.as_bytes()) } }),
            )
            .unwrap();
        assert_eq!(picked["text"], answer);
        let was = h.dispatch("get_view", &json!({})).unwrap()["board"].clone();
        let look = h
            .dispatch(
                "preview_order",
                &json!({ "sub_board": sub, "text": answer }),
            )
            .unwrap();
        assert_eq!(
            (
                look["days"].as_u64(),
                look["refused"].as_array().unwrap().len()
            ),
            (Some(1), 0)
        );
        assert_eq!(
            h.dispatch("get_view", &json!({})).unwrap()["board"],
            was,
            "only a look"
        );
        let bad = h
            .dispatch(
                "preview_order",
                &json!({ "sub_board": sub, "text": "Strip ID,Day\nS1,1" }),
            )
            .unwrap();
        assert!(!bad["refused"].as_array().unwrap().is_empty());
        assert!(h
            .dispatch(
                "import_order",
                &json!({ "sub_board": sub, "text": "Strip ID,Day\nS1,1" })
            )
            .is_err());
        h.dispatch("import_order", &json!({ "sub_board": sub, "text": answer }))
            .unwrap();
        assert_ne!(h.dispatch("get_view", &json!({})).unwrap()["board"], was);
        h.dispatch("undo", &json!({})).unwrap();
        assert_eq!(
            h.dispatch("get_view", &json!({})).unwrap()["board"],
            was,
            "one undo step"
        );
        // Decision 257: the scenes out, a breakdown back, previewed, added, undone.
        let list = h
            .dispatch("export_breakdown", &json!({ "format": "txt" }))
            .unwrap();
        let name = list["downloads"][0]["name"].as_str().unwrap();
        assert!(name.ends_with("Scenes to Break Down.txt"), "{name}");
        let list =
            super::super::b64_decode(list["downloads"][0]["bytes"].as_str().unwrap()).unwrap();
        let list = String::from_utf8(list).unwrap();
        let row = list
            .split("\nSCENES\n")
            .nth(1)
            .unwrap()
            .lines()
            .nth(1)
            .unwrap();
        let key = row.split(',').next().unwrap();
        let answer = format!(
            "Scene ID,Category,Element,Quantity\n{key},Props,ZTEST lamp,2\n{key},ZTEST,Thing,"
        );
        let all = |h: &mut Host| h.dispatch("get_view", &json!({})).unwrap();
        let was = all(&mut h);
        let look = h
            .dispatch("preview_breakdown", &json!({ "text": answer }))
            .unwrap();
        assert_eq!(look["tags"], 2, "{look}");
        assert_eq!(look["new_categories"], json!(["ZTEST"]));
        assert_eq!(all(&mut h), was, "only a look");
        let bad = "Scene ID,Category,Element\nC999999,Props,Lamp";
        let no = h
            .dispatch("preview_breakdown", &json!({ "text": bad }))
            .unwrap();
        assert!(no["refused"][0].as_str().unwrap().contains("C999999"));
        assert!(h
            .dispatch("import_breakdown", &json!({ "text": bad }))
            .is_err());
        h.dispatch("import_breakdown", &json!({ "text": answer }))
            .unwrap();
        let again = h
            .dispatch("preview_breakdown", &json!({ "text": answer }))
            .unwrap();
        assert_eq!((&again["tags"], &again["already"]), (&json!(0), &json!(2)));
        h.dispatch("undo", &json!({})).unwrap();
        let back = h
            .dispatch("preview_breakdown", &json!({ "text": answer }))
            .unwrap();
        assert_eq!(back, look, "one undo step");
        let cs = h
            .dispatch(
                "export_call_sheet",
                &json!({ "sub_board": sub, "day": 1, "format": "json" }),
            )
            .unwrap();
        assert!(cs["downloads"][0]["name"]
            .as_str()
            .unwrap()
            .ends_with("Call Sheet Day 1.json"));
        // The sample has no named layouts: refused as the desktop refuses it.
        let lay = h.dispatch("export_layouts", &json!({}));
        assert!(lay.unwrap_err().message().contains("no layouts"));
        let bad = h.dispatch(
            "import_layouts",
            &json!({ "file": file("l.mtlayouts", b"[]") }),
        );
        assert!(bad.is_err());
        assert!(h
            .dispatch(
                "export_report",
                &json!({ "sub_board": sub, "report": "x", "format": "csv" })
            )
            .is_err());
    }

    #[test]
    fn a_locations_map_goes_in_the_store_and_comes_back() {
        let (mut h, _) = sample();
        h.dispatch(
            "add_location_map",
            &json!({ "name": "Pier", "file": file("Pier map.png", PNG) }),
        )
        .unwrap();
        assert!(h.image_names().contains(&"images/Pier map.png".to_string()));
        let url = h
            .dispatch("location_map", &json!({ "name": "PIER" }))
            .unwrap();
        assert!(url.as_str().unwrap().starts_with("data:image/png;base64,"));
        // None for a location with no map; not a picture is refused.
        let none = h
            .dispatch("location_map", &json!({ "name": "Mill" }))
            .unwrap();
        assert!(none.is_null());
        assert!(h
            .dispatch(
                "add_location_map",
                &json!({ "name": "Pier", "file": file("notes.txt", b"hello") }),
            )
            .is_err());
        // Text and picture stay through each other's changes; the file stays in the store.
        h.dispatch(
            "set_location_guide",
            &json!({ "name": "Pier", "address": "1 Harbor Road", "directions": "" }),
        )
        .unwrap();
        let list = h.dispatch("locations_data", &json!({})).unwrap();
        let pier = list
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == "Pier")
            .unwrap();
        assert_eq!(pier["address"], "1 Harbor Road");
        assert_eq!(pier["map"], "images/Pier map.png");
        h.dispatch("remove_location_map", &json!({ "name": "Pier" }))
            .unwrap();
        let list = h.dispatch("locations_data", &json!({})).unwrap();
        let pier = list
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == "Pier")
            .unwrap();
        assert_eq!(pier["address"], "1 Harbor Road");
        assert_eq!(pier["map"], "");
        // Read-only: a map shows, but none is added.
        h.set_read_only(true);
        assert!(h
            .dispatch("location_map", &json!({ "name": "Pier" }))
            .is_ok());
        let refused = h.dispatch(
            "add_location_map",
            &json!({ "name": "Pier", "file": file("b.png", PNG) }),
        );
        assert_eq!(refused.unwrap_err().message(), super::super::READ_ONLY);
    }

    #[test]
    fn pictures_go_in_the_store_and_come_back_as_thumbnails() {
        let (mut h, v) = sample();
        let _ = v;
        let element = method_schedule_core::sample::field_station().elements[0]
            .id
            .0;
        h.dispatch(
            "add_element_image",
            &json!({ "element": element, "file": file("Ranger Truck.png", PNG) }),
        )
        .unwrap();
        assert!(h
            .image_names()
            .contains(&"images/Ranger Truck.png".to_string()));
        // The sample's own pictures came with it (M2c).
        let truck = method_schedule_core::sample::field_station()
            .elements
            .iter()
            .find(|e| e.name == "PARK TRUCK")
            .unwrap()
            .id
            .0;
        let shown = h
            .dispatch("element_image", &json!({ "element": truck, "at": 0 }))
            .unwrap();
        assert!(shown
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        let url = h
            .dispatch("element_image", &json!({ "element": element, "at": 0 }))
            .unwrap();
        assert!(url.as_str().unwrap().starts_with("data:image/png;base64,"));
        // Another picture of the same name is kept apart; not a picture is refused.
        let mut other = PNG.to_vec();
        other.push(0);
        h.dispatch(
            "add_element_image",
            &json!({ "element": element, "file": file("Ranger Truck.png", &other) }),
        )
        .unwrap();
        assert!(h.image("images/Ranger Truck (2).png").is_some());
        assert!(h
            .dispatch(
                "add_element_image",
                &json!({ "element": element, "file": file("notes.txt", b"hello") }),
            )
            .is_err());
        // Read-only: pictures show, but none is added.
        h.set_read_only(true);
        assert!(h
            .dispatch("element_image", &json!({ "element": element, "at": 0 }))
            .is_ok());
        let refused = h.dispatch(
            "add_element_image",
            &json!({ "element": element, "file": file("b.png", PNG) }),
        );
        assert_eq!(refused.unwrap_err().message(), super::super::READ_ONLY);
    }

    #[test]
    fn a_revision_previews_then_merges_with_its_token() {
        let mut h = Host::new();
        h.dispatch("new_schedule", &Value::Null).unwrap();
        let first =
            b"INT. RANGER STATION - DAY\n\nA radio crackles.\n\nEXT. RIDGE - NIGHT\n\nWind.\n";
        h.dispatch(
            "import_script",
            &json!({ "file": file("v1.fountain", first) }),
        )
        .unwrap();
        let second = b"INT. RANGER STATION - DAY\n\nA radio crackles.\n\nEXT. RIDGE - NIGHT\n\nWind.\n\nINT. TRUCK - NIGHT\n\nHeadlights.\n";
        let p = h
            .dispatch(
                "revise_pick",
                &json!({ "file": file("v2.fountain", second) }),
            )
            .unwrap();
        assert_eq!(p["added"], 1, "{p}");
        assert_eq!(p["file"], "v2.fountain");
        let token = p["token"].as_u64().unwrap();
        assert!(h
            .dispatch("revise_apply", &json!({ "token": token + 1 }))
            .is_err());
        // A wrong token drops the waiting revision, as the desktop's does: pick again.
        let p = h
            .dispatch(
                "revise_pick",
                &json!({ "file": file("v2.fountain", second) }),
            )
            .unwrap();
        let v = h
            .dispatch("revise_apply", &json!({ "token": p["token"] }))
            .unwrap();
        assert!(v["notice"]
            .as_str()
            .unwrap()
            .starts_with("Revision merged:"));
        assert!(h
            .dispatch("revise_apply", &json!({ "token": p["token"] }))
            .is_err());
    }

    #[test]
    fn what_changed_compares_with_a_file_or_the_last_save() {
        let mut h = Host::new();
        let text =
            method_schedule_format::to_string(&method_schedule_core::sample::field_station());
        let board = h.open_mtsc(&text, Some("fs.mtsc")).unwrap().view.board.id;
        let none = h
            .dispatch("what_changed", &json!({ "against": "saved" }))
            .unwrap();
        assert_eq!(none["count"], 0);
        h.dispatch(
            "rename_board",
            &json!({ "board": board, "name": "Second unit" }),
        )
        .unwrap();
        let one = h
            .dispatch("what_changed", &json!({ "against": "saved" }))
            .unwrap();
        assert!(one["count"].as_u64().unwrap() >= 1, "{one}");
        assert_eq!(one["from"], "fs.mtsc as last saved");
        let vs = h
            .dispatch(
                "what_changed",
                &json!({ "against": "file", "file": file("old.mtsc", text.as_bytes()) }),
            )
            .unwrap();
        assert_eq!(vs["count"], one["count"]);
        h.dispatch("save_mtsc", &json!({})).unwrap();
        let after = h
            .dispatch("what_changed", &json!({ "against": "saved" }))
            .unwrap();
        assert_eq!(after["count"], 0, "saving moves the mark");
        h.dispatch("new_schedule", &Value::Null).unwrap();
        assert!(h
            .dispatch("what_changed", &json!({ "against": "saved" }))
            .is_err());
    }

    /// Decision 239: a merge in the browser takes theirs and the base as files, previews,
    /// and applies the picks as one undo step, keeping the conflicts for review.
    #[test]
    fn a_merge_takes_theirs_and_the_base_as_files() {
        let fs = method_schedule_core::sample::field_station();
        let base = method_schedule_format::to_string(&fs);
        let mut theirs = fs.clone();
        theirs.boards[0].name = "B unit".into();
        theirs.sheets[0].set = "NET LOFT".into();
        let theirs = method_schedule_format::to_string(&theirs);
        let mut h = Host::new();
        let board = h.open_mtsc(&base, Some("ours.mtsc")).unwrap().view.board.id;
        h.dispatch(
            "rename_board",
            &json!({ "board": board, "name": "Second unit" }),
        )
        .unwrap();
        let a = json!({
            "file": file("theirs.mtsc", theirs.as_bytes()),
            "base_file": file("base.mtsc", base.as_bytes()),
        });
        let p = h.dispatch("merge_preview", &a).unwrap();
        assert_eq!(p["theirs"], "theirs.mtsc");
        assert_eq!(p["base"], "base.mtsc");
        let conflicts = p["conflicts"].as_array().unwrap();
        assert_eq!(conflicts.len(), 1, "{p}");
        assert_eq!(conflicts[0]["taken"], "ours");
        assert!(p["count"].as_u64().unwrap() >= 1, "{p}");
        let key = conflicts[0]["key"].as_str().unwrap().to_string();

        // The schedule as opened is a base too, and the preview changed nothing.
        let saved = h
            .dispatch(
                "merge_preview",
                &json!({ "file": a["file"], "base": "saved" }),
            )
            .unwrap();
        assert_eq!(saved["base"], "ours.mtsc as last saved");
        assert_eq!(saved["conflicts"], p["conflicts"]);
        let unchanged = h.save_mtsc(None).unwrap().text;
        assert!(unchanged.contains("Second unit"));

        let mut take = a.clone();
        take["picks"] = json!({ key.clone(): "theirs" });
        let v = h.dispatch("merge_apply", &take).unwrap();
        let notice = v["notice"].as_str().unwrap();
        assert!(
            notice.starts_with("Merged the changes from theirs.mtsc."),
            "{notice}"
        );
        assert!(
            notice.contains("1 conflict: 0 kept yours, 1 took theirs"),
            "{notice}"
        );
        let text = h.save_mtsc(None).unwrap().text;
        assert!(text.contains("B unit") && text.contains("NET LOFT"));
        let kept = h.dispatch("conflicts_data", &json!({})).unwrap();
        assert_eq!(kept[0]["key"], key.as_str());
        assert_eq!(kept[0]["taken"], "theirs");
        h.dispatch("undo", &json!({})).unwrap();
        assert!(h.save_mtsc(None).unwrap().text.contains("Second unit"));

        // Refusals: no base, a pick that is neither side, and editing while read-only.
        assert!(h
            .dispatch("merge_preview", &json!({ "file": a["file"] }))
            .is_err());
        let mut bad = a.clone();
        bad["picks"] = json!({ key: "both" });
        assert!(h.dispatch("merge_apply", &bad).is_err());
        h.set_read_only(true);
        assert!(h.dispatch("merge_preview", &a).is_ok());
        assert!(h.dispatch("merge_apply", &a).is_err());
    }

    #[test]
    fn pictures_save_beside_the_schedule_and_open_with_it() {
        let (mut h, _) = sample();
        let saved = h.dispatch("save_schedule", &json!({})).unwrap();
        let downloads = saved["downloads"].as_array().unwrap();
        let names: Vec<&str> = downloads
            .iter()
            .map(|d| d["name"].as_str().unwrap())
            .collect();
        assert!(names[0].ends_with(".mtsc"));
        for p in [
            "park-truck.png",
            "quad-bike.png",
            "hand-radio.png",
            "paper-map.png",
        ] {
            assert!(names.contains(&p), "{p} in {names:?}");
        }
        // Opened again in another host with its pictures (and a stray file it doesn't use).
        let mut other = Host::new();
        let mut pictures: Vec<Value> = downloads[1..].to_vec();
        pictures.push(file("notes.png", b"not used"));
        other
            .dispatch(
                "open_schedule",
                &json!({ "file": downloads[0].clone(), "pictures": pictures }),
            )
            .unwrap();
        assert_eq!(other.image_names().len(), 4);
        let truck = method_schedule_core::sample::field_station()
            .elements
            .iter()
            .find(|e| e.name == "PARK TRUCK")
            .unwrap()
            .id
            .0;
        let shown = other
            .dispatch("element_image", &json!({ "element": truck, "at": 0 }))
            .unwrap();
        assert!(shown.as_str().unwrap().starts_with("data:image/png"));
    }

    #[test]
    fn a_script_scenes_file_imports_with_its_own_pages() {
        // Decision 229: Storyteller's .mscenes, through Import Script.
        let mut h = Host::new();
        h.dispatch("new_schedule", &Value::Null).unwrap();
        let text = include_str!("../../../../fixtures/scripts/field-station-sample.mscenes");
        let v = h
            .dispatch(
                "import_script",
                &json!({ "file": file("field-station.mscenes", text.as_bytes()) }),
            )
            .unwrap();
        let notice = v["notice"].as_str().unwrap();
        assert!(notice.starts_with("Added 4 scenes"), "{notice}");
        assert!(notice.contains("One scene had no number"), "{notice}");
        assert_eq!(v["title"], "Field Station");
        let bad = h.dispatch(
            "import_script",
            &json!({ "file": file("x.mscenes", b"{\"format\":\"other\"}") }),
        );
        assert!(bad
            .unwrap_err()
            .message()
            .contains("isn't a script scenes file"));
    }
}
