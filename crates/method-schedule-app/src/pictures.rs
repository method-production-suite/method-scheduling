//! Which pictures the app may read (decisions.md, entry 261): those in the schedule's own
//! folder, and those a person chose on this computer. A schedule from elsewhere may name
//! any path, so any other picture shows as missing until it's chosen again.
//!
//! What was chosen is kept in `pictures.json` in the app's local data folder, never in a
//! schedule. Only an Open dialog's answer is ever added to it.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::elements::{image_type, resolve_image_path};
use crate::safety::{create_private_dir, write_atomically, Access};

/// What the page says beside a picture that has to be chosen again.
pub const CHOOSE_AGAIN: &str =
    "This picture is outside the schedule's folder. Choose it again to show it on this computer.";

/// The most pictures remembered; past it the ones chosen longest ago are let go.
const MAX_REMEMBERED: usize = 5000;

/// The most `pictures.json` may hold; a bigger one is read as missing.
const MAX_FILE: u64 = 16 * 1024 * 1024;

/// One picture chosen on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Chosen {
    /// The path a schedule names it by, whole.
    path: String,
    /// The file that was really chosen, with every link on the way followed, so a link
    /// changed later can't lead anywhere else.
    file: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    pictures: Vec<Chosen>,
}

/// The pictures chosen on this computer, newest first.
#[derive(Default)]
pub struct Pictures {
    file: Option<PathBuf>,
    list: Mutex<Vec<Chosen>>,
}

impl Pictures {
    /// Kept in `file`; without one, until the app quits.
    pub fn load(file: Option<PathBuf>) -> Pictures {
        let list = file.as_deref().and_then(read_kept).unwrap_or_default();
        Pictures {
            file,
            list: Mutex::new(list),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Chosen>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The file chosen for `path` here, if one was. Another copy of the app may have
    /// added it since this one started.
    fn chosen(&self, path: &Path) -> Option<PathBuf> {
        let key = path.to_str()?;
        let mut list = self.lock();
        let find = |l: &[Chosen]| l.iter().find(|c| c.path == key).map(|c| c.file.clone());
        if let Some(f) = find(&list) {
            return Some(f.into());
        }
        self.take_in(&mut list);
        find(&list).map(Into::into)
    }

    /// Adds what the file holds that `list` doesn't.
    fn take_in(&self, list: &mut Vec<Chosen>) {
        for c in self.file.as_deref().and_then(read_kept).unwrap_or_default() {
            if list.iter().all(|x| x.path != c.path) {
                list.push(c);
            }
        }
    }

    /// The person just chose, in an Open dialog, the picture `doc` stores as `stored`.
    /// One in the schedule's own folder needs no remembering.
    pub fn remember(&self, doc: Option<&Path>, stored: &str) {
        let doc = whole(doc);
        let doc = doc.as_deref();
        let Some(path) = resolve_image_path(doc, stored) else {
            return;
        };
        if in_folder(doc, &path) {
            return;
        }
        // A drive that stands for a network share stays the drive the person chose.
        let real = std::fs::canonicalize(&path)
            .ok()
            .filter(|r| {
                r.to_str()
                    .is_some_and(|r| resolve_image_path(None, r).is_some())
            })
            .unwrap_or_else(|| path.clone());
        let (Some(path), Some(real)) = (path.to_str(), real.to_str()) else {
            return;
        };
        let new = Chosen {
            path: path.to_string(),
            file: real.to_string(),
        };
        let mut list = self.lock();
        self.take_in(&mut list);
        list.retain(|c| c.path != new.path);
        list.insert(0, new);
        list.truncate(MAX_REMEMBERED);
        if let Some(file) = &self.file {
            if let Some(dir) = file.parent() {
                let _ = create_private_dir(dir);
            }
            let kept = Kept {
                pictures: list.clone(),
            };
            // A failed write still shows the picture until the app quits.
            if let Ok(bytes) = serde_json::to_vec(&kept) {
                let _ = write_atomically(file, &bytes, Access::Private);
            }
        }
    }

    /// The file to read for a stored picture: `Ok(None)` when the path can't be one (no
    /// image name, a network share, a relative path in a schedule never saved), and
    /// [`CHOOSE_AGAIN`] when it's outside the schedule's folder and wasn't chosen here.
    /// A path that wasn't chosen is never looked at outside the folder.
    pub fn file_for(&self, doc: Option<&Path>, stored: &str) -> Result<Option<PathBuf>, String> {
        let named = Path::new(stored);
        if image_type(named).is_none() {
            return Ok(None);
        }
        if named.components().any(|c| c == Component::ParentDir) {
            return Err(CHOOSE_AGAIN.into());
        }
        let doc = whole(doc);
        let doc = doc.as_deref();
        let Some(path) = resolve_image_path(doc, stored) else {
            return Ok(None);
        };
        if in_folder(doc, &path) {
            return Ok(Some(path));
        }
        match self.chosen(&path) {
            Some(file) if file.ancestors().all(|p| !is_link(p)) => Ok(Some(file)),
            _ => Err(CHOOSE_AGAIN.into()),
        }
    }
}

fn read_kept(file: &Path) -> Option<Vec<Chosen>> {
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_FILE {
        return None;
    }
    let kept: Kept = serde_json::from_slice(&bytes).ok()?;
    Some(kept.pictures)
}

/// The schedule's path from the root (one named on a command line may not be).
fn whole(doc: Option<&Path>) -> Option<PathBuf> {
    doc.map(|d| std::path::absolute(d).unwrap_or_else(|_| d.to_path_buf()))
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Whether `path` is in the schedule's folder or one under it, with no link on the way
/// (a link in the folder can lead out of it).
fn in_folder(doc: Option<&Path>, path: &Path) -> bool {
    let Some(dir) = doc.and_then(Path::parent).filter(|d| d.is_absolute()) else {
        return false;
    };
    // The whole disk is nobody's schedule folder (a Windows drive can be).
    if cfg!(unix) && dir.parent().is_none() {
        return false;
    }
    // The folder by the name it was opened by, or by its real one.
    [Some(dir.to_path_buf()), std::fs::canonicalize(dir).ok()]
        .into_iter()
        .flatten()
        .any(|dir| {
            let Ok(rest) = path.strip_prefix(&dir) else {
                return false;
            };
            let mut at = dir;
            let mut any = false;
            for c in rest.components() {
                if !matches!(c, Component::Normal(_)) {
                    return false;
                }
                any = true;
                at.push(c);
                if is_link(&at) {
                    return false;
                }
            }
            any
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{read_image, stored_image_path};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    /// A fresh folder, by its real name (the Mac's temporary folder is behind a link).
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ms-pictures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap()
    }

    fn put(path: &Path) -> String {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, PNG).unwrap();
        path.to_str().unwrap().to_string()
    }

    fn again(p: &Pictures, doc: Option<&Path>, stored: &str) -> bool {
        read_image(p, doc, stored) == Err(CHOOSE_AGAIN.to_string())
    }

    fn shown(p: &Pictures, doc: Option<&Path>, stored: &str) -> bool {
        matches!(read_image(p, doc, stored), Ok(Some(_)))
    }

    #[test]
    fn outside_the_folder_waits_to_be_chosen_once_per_computer() {
        let dir = temp("once");
        let doc = dir.join("show/film.mtsc");
        put(&dir.join("show/images/in.png"));
        let absolute_in = dir.join("show/images/in.png");
        let out = put(&dir.join("library/out.png"));
        let other = put(&dir.join("library/other.png"));
        // A folder whose name only starts the same is another folder.
        let near = put(&dir.join("show-2/near.png"));
        let file = dir.join("data/pictures.json");
        let p = Pictures::load(Some(file.clone()));
        assert!(shown(&p, Some(&doc), "images/in.png"));
        assert!(shown(&p, Some(&doc), absolute_in.to_str().unwrap()));
        assert_eq!(read_image(&p, Some(&doc), "images/gone.png"), Ok(None));
        for x in [&out, &other, &near] {
            assert!(again(&p, Some(&doc), x), "{x}");
        }
        // One that isn't there says the same: nothing outside is looked at.
        let gone = dir.join("library/gone.png");
        assert!(again(&p, Some(&doc), gone.to_str().unwrap()));
        for up in ["../library/out.png", "images/../../library/out.png"] {
            assert!(again(&p, Some(&doc), up), "{up}");
        }
        p.remember(Some(&doc), "images/in.png");
        assert!(!file.exists(), "in the folder: nothing to remember");
        p.remember(Some(&doc), &out);
        assert!(shown(&p, Some(&doc), &out));
        assert!(again(&p, Some(&doc), &other), "only the one chosen");
        // The next start on this computer remembers; another computer doesn't.
        assert!(shown(&Pictures::load(Some(file.clone())), Some(&doc), &out));
        assert!(again(&Pictures::load(None), Some(&doc), &out));
        // A second copy of the app running at once: neither loses the other's.
        let second = Pictures::load(Some(file.clone()));
        p.remember(Some(&doc), &other);
        assert!(shown(&second, Some(&doc), &other));
        second.remember(Some(&doc), &near);
        assert!(shown(&p, Some(&doc), &near) && shown(&p, Some(&doc), &out));
        // A damaged file is an empty list.
        std::fs::write(&file, b"{").unwrap();
        assert!(again(&Pictures::load(Some(file)), Some(&doc), &out));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsaved_save_as_and_moved_folders() {
        let dir = temp("moves");
        let pic = put(&dir.join("a/images/kit.png"));
        let p = Pictures::load(None);
        // Never saved: everything waits, until it's chosen.
        assert!(again(&p, None, &pic));
        assert_eq!(read_image(&p, None, "images/kit.png"), Ok(None));
        let stored = stored_image_path(None, Path::new(&pic));
        p.remember(None, &stored);
        assert!(shown(&p, None, &stored));
        // Saved beside it, saved as elsewhere: the one chosen keeps showing.
        let a = dir.join("a/film.mtsc");
        let b = dir.join("b/film.mtsc");
        assert!(shown(&p, Some(&a), &stored));
        assert!(shown(&p, Some(&b), &stored));
        // One never chosen shows beside its schedule, and not from a copy elsewhere.
        let fresh = Pictures::load(None);
        assert!(shown(&fresh, Some(&a), &stored));
        assert!(again(&fresh, Some(&b), &stored));
        // The whole folder moved: relative paths follow it.
        std::fs::rename(dir.join("a"), dir.join("c")).unwrap();
        assert!(shown(
            &fresh,
            Some(&dir.join("c/film.mtsc")),
            "images/kit.png"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_isnt_one_lets_nothing_in() {
        assert!(!in_folder(
            Some(Path::new("film.mtsc")),
            Path::new("/a/b.png")
        ));
        assert!(!in_folder(None, Path::new("/a/b.png")));
        #[cfg(unix)]
        assert!(!in_folder(
            Some(Path::new("/film.mtsc")),
            Path::new("/a/b.png")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_folder_wait_too() {
        use std::os::unix::fs::symlink;
        let dir = temp("links");
        let doc = dir.join("show/film.mtsc");
        put(&dir.join("show/real.png"));
        put(&dir.join("library/kit.png"));
        put(&dir.join("private/kit.png"));
        symlink(dir.join("library"), dir.join("show/images")).unwrap();
        symlink(dir.join("library/kit.png"), dir.join("show/link.png")).unwrap();
        let p = Pictures::load(None);
        assert!(shown(&p, Some(&doc), "real.png"));
        for x in ["images/kit.png", "link.png"] {
            assert!(again(&p, Some(&doc), x), "{x}");
            p.remember(Some(&doc), x);
            assert!(shown(&p, Some(&doc), x), "{x}, chosen");
        }
        // The link leads somewhere else now: still the file that was chosen.
        std::fs::remove_file(dir.join("show/images")).unwrap();
        symlink(dir.join("private"), dir.join("show/images")).unwrap();
        assert_eq!(
            p.file_for(Some(&doc), "images/kit.png"),
            Ok(Some(dir.join("library/kit.png")))
        );
        // The chosen file's own folder became a link: choose again.
        std::fs::rename(dir.join("library"), dir.join("library-2")).unwrap();
        symlink(dir.join("private"), dir.join("library")).unwrap();
        assert!(again(&p, Some(&doc), "images/kit.png"));
        // A schedule opened through a linked folder: its own folder, either name.
        symlink(dir.join("show"), dir.join("alias")).unwrap();
        let alias = dir.join("alias/film.mtsc");
        assert!(shown(&p, Some(&alias), "real.png"));
        assert!(shown(
            &p,
            Some(&alias),
            dir.join("show/real.png").to_str().unwrap()
        ));
        // A network folder is never shown, chosen or not.
        p.remember(Some(&doc), "/net/host/kit.png");
        assert_eq!(read_image(&p, Some(&doc), "/net/host/kit.png"), Ok(None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every picture the desktop shows or prints goes through [`read_image`].
    #[test]
    fn no_command_reads_a_picture_another_way() {
        for (name, text) in [
            ("app.rs", include_str!("app.rs")),
            ("plan.rs", include_str!("plan.rs")),
            ("split.rs", include_str!("split.rs")),
        ] {
            assert!(!text.contains("image_data_url"), "{name}");
            assert!(!text.contains("resolve_image_path"), "{name}");
        }
    }
}
