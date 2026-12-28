//! Keeps captures on the right drive.
//!
//! When a drive is disconnected, the path of a folder on it can suddenly mean something else: an
//! empty mount point, or another drive that got the same name or letter. Captures saved there would
//! be out of reach once the drive is back, or in someone else's hands. So Greenroom leaves a small
//! hidden file in such a folder and from then on only saves there while that file is present.

use crate::xbox::log;
use crate::xbox::storage::Store;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

/// Not part of config.json, because older builds drop settings they don't know.
const DRIVES_FILE: &str = "drives.json";
const MARK: &str = ".greenroom";

/// By folder. Without an ID, only the user can tell whether the right drive is there.
type Marks = BTreeMap<String, Option<Uuid>>;

pub struct Drives {
    store: Store,
    /// The marks of capture folders on other drives than the app data. None if they can't be read:
    /// then nobody knows which drive belongs where until the user chooses a folder.
    marks: Mutex<Option<Marks>>,
    /// Held while the marks change, so parallel downloads don't replace each other's.
    marking: Mutex<()>,
    /// Tests have no other drive.
    drive_of: fn(&Path, &Path) -> Drive,
}

impl Drives {
    pub fn load(store: Store) -> Self {
        let marks = match store.load(DRIVES_FILE) {
            Ok(marks) => Some(marks.unwrap_or_default()),
            Err(error) => {
                log::write(format!("drives: {error}"));
                None
            }
        };
        Self {
            marks: Mutex::new(marks),
            marking: Mutex::default(),
            drive_of,
            store,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Marks>> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn marking(&self) -> MutexGuard<'_, ()> {
        self.marking.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether captures can be saved in this folder now. Its drive may take a while to answer.
    pub fn available(&self, folder: &Path) -> bool {
        let Some(marks) = self.lock().clone() else {
            return false;
        };
        if let Some(mark) = marks.get(&name(folder)) {
            return is_marked(folder, *mark);
        }
        match (self.drive_of)(folder, self.store.dir()) {
            Drive::Own => folder_available(folder),
            Drive::Other => folder_available(folder) && self.mark(folder),
            Drive::Missing => false,
        }
    }

    /// The user chose this folder, so the drive that is there now is the right one. None stands for
    /// `default`, which stays the way it is as long as its mark is known. Returns false and changes
    /// nothing if the folder couldn't be recognized later.
    pub fn accept(&self, folder: Option<&Path>, default: &Path, in_use: &[PathBuf]) -> bool {
        let _marking = self.marking();
        let known = self.lock().clone();
        if folder.is_none() && known.is_some() {
            return true;
        }
        let folder = folder.unwrap_or(default);
        let elsewhere = |folder: &Path| (self.drive_of)(folder, self.store.dir()) != Drive::Own;
        // If the marks got lost, this choice says nothing about the other drives.
        let mut marks: Marks = known.unwrap_or_else(|| {
            let others = in_use.iter().filter(|folder| elsewhere(folder));
            others.map(|folder| (name(folder), None)).collect()
        });
        marks.remove(&name(folder));
        if elsewhere(folder) {
            let Some(mark) = folder.is_dir().then(|| find_mark(folder)).flatten() else {
                return false;
            };
            marks.insert(name(folder), Some(mark));
        }
        self.save(marks)
    }

    /// Makes sure that this folder can be recognized later, also after a restart.
    fn mark(&self, folder: &Path) -> bool {
        let _marking = self.marking();
        let Some(mut marks) = self.lock().clone() else {
            return false;
        };
        if let Some(mark) = marks.get(&name(folder)) {
            return is_marked(folder, *mark);
        }
        let Some(mark) = find_mark(folder) else {
            return false;
        };
        marks.insert(name(folder), Some(mark));
        self.save(marks)
    }

    /// Nothing changes unless it can be saved.
    fn save(&self, marks: Marks) -> bool {
        let mut slot = self.lock();
        if slot.as_ref() != Some(&marks) {
            if let Err(error) = self.store.save(DRIVES_FILE, &marks) {
                log::write(format!("drives: could not save ({error})"));
                return false;
            }
            *slot = Some(marks);
        }
        true
    }
}

fn name(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}

fn is_marked(folder: &Path, mark: Option<Uuid>) -> bool {
    mark.is_some() && read_mark(folder) == mark
}

/// The mark of this folder, which gets one if needed.
fn find_mark(folder: &Path) -> Option<Uuid> {
    let mark = read_mark(folder).map_or_else(|| write_mark(folder), Ok);
    mark.map_err(|error| log::write(format!("drives: could not mark a folder ({error})")))
        .ok()
}

fn read_mark(folder: &Path) -> Option<Uuid> {
    let text = std::fs::read_to_string(folder.join(MARK)).ok()?;
    text.trim().parse().ok()
}

fn write_mark(folder: &Path) -> std::io::Result<Uuid> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(MARK);
    if is_blank(&path) {
        std::fs::remove_file(&path)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 2;
        options.attributes(FILE_ATTRIBUTE_HIDDEN);
    }
    let mark = Uuid::new_v4();
    writeln!(options.open(path)?, "{mark}")?;
    Ok(mark)
}

/// A drive that was pulled out too early can leave a mark without content. Anything else in its
/// place belongs to another program.
fn is_blank(path: &Path) -> bool {
    let small = path
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() < 100);
    small && std::fs::read(path).is_ok_and(|bytes| bytes.iter().all(|byte| matches!(byte, 0 | b'\n')))
}

/// Whether a folder exists or can be created. Its parent has to be there already: without the
/// drive it is missing too or, like `/Volumes`, can't be changed.
pub fn folder_available(folder: &Path) -> bool {
    let creatable = |parent| tempfile::tempdir_in(parent).is_ok();
    folder.is_dir() || folder.parent().is_some_and(creatable)
}

#[derive(Debug, PartialEq)]
enum Drive {
    /// The one with the app data.
    Own,
    Other,
    /// This is a place for other drives, but there isn't one.
    Missing,
}

/// Where drives usually appear, and whose drive it is as long as none is there.
const PLACES: [(&str, &str); 4] = [
    ("/Volumes", "/Volumes"),
    ("/media", "/"),
    ("/mnt", "/"),
    ("/run/media", "/run"),
];

/// Which drive a folder is on, or would be created on.
fn drive_of(folder: &Path, app_data: &Path) -> Drive {
    let place = |path: &Path| PLACES.iter().find(|(place, _)| path.starts_with(place));
    let own = same_drive(folder, app_data);
    let missing = match place(folder) {
        // Someone may keep everything on such a drive.
        Some(_) if own => place(app_data).is_none(),
        Some((_, around)) => same_drive(folder, Path::new(around)),
        None => false,
    };
    match (missing, own) {
        (true, _) => Drive::Missing,
        (_, true) => Drive::Own,
        _ => Drive::Other,
    }
}

/// Compares where the folders are, or would be created.
fn same_drive(one: &Path, other: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let drive = |path: &Path| {
            path.ancestors()
                .find_map(|path| Some(path.metadata().ok()?.dev()))
        };
        drive(one) == drive(other)
    }
    // On Windows, a path begins with the drive's letter or the name of the network share.
    #[cfg(not(unix))]
    {
        one.components().next() == other.components().next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_is_created_but_a_missing_drive_is_not() {
        let dir = tempfile::tempdir().unwrap();
        assert!(folder_available(dir.path()));
        assert!(folder_available(&dir.path().join("new")));
        assert!(!folder_available(&dir.path().join("drive/captures")));
    }

    #[test]
    fn recognizes_the_drive_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let load = || Drives::load(Store::new(dir.path().join("data")));
        let (drive, unplugged) = (dir.path().join("drive"), dir.path().join("unplugged"));
        let folder = drive.join("clips");
        std::fs::create_dir(&drive).unwrap();
        let drives = load();
        assert!(drives.available(&folder), "it can be created");
        assert_eq!(*drives.lock(), Some(Marks::new()));
        assert!(!folder.exists());

        // From now on it counts as a folder on another drive.
        assert!(drives.mark(&folder));
        assert!(drives.available(&folder) && load().available(&folder));
        std::fs::rename(&drive, &unplugged).unwrap();
        assert!(!drives.available(&folder));
        std::fs::create_dir(&drive).unwrap();
        assert!(!drives.available(&folder), "an empty mount point");
        std::fs::create_dir(&folder).unwrap();
        assert!(!drives.available(&folder), "another drive");
        write_mark(&folder).unwrap();
        assert!(!drives.available(&folder), "another drive that was used, too");
        std::fs::remove_dir_all(&drive).unwrap();
        std::fs::rename(&unplugged, &drive).unwrap();
        assert!(drives.available(&folder));

        // Without its mark, only the user can tell that it is the right folder.
        std::fs::write(folder.join(MARK), "").unwrap();
        assert!(!drives.available(&folder));
        let drives = on_other_drives(&dir);
        assert!(!drives.available(&folder));
        assert!(accept(&drives, &folder) && drives.available(&folder));
        let mark = read_mark(&folder);
        assert!(mark.is_some(), "a blank mark is replaced");
        assert!(
            accept(&drives, &folder) && read_mark(&folder) == mark,
            "a good one stays"
        );
    }

    /// Every folder counts as one on another drive than the app data.
    fn on_other_drives(dir: &tempfile::TempDir) -> Drives {
        Drives {
            drive_of: |_, _| Drive::Other,
            ..Drives::load(Store::new(dir.path().join("data")))
        }
    }

    fn accept(drives: &Drives, folder: &Path) -> bool {
        drives.accept(Some(folder), Path::new("unused"), &[])
    }

    #[test]
    fn a_folder_that_cannot_be_recognized_later_is_not_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let drives = on_other_drives(&dir);
        let folder = dir.path().join("clips");
        assert!(!accept(&drives, &folder), "its drive just disappeared");
        assert!(!folder.exists());
        std::fs::create_dir(&folder).unwrap();
        assert!(accept(&drives, &folder) && drives.available(&folder));
        // Another drive is in its place now, and another program uses a file with that name there.
        std::fs::write(folder.join(MARK), "someone else's").unwrap();
        assert!(!accept(&drives, &folder) && !drives.available(&folder));
        // Whatever comes next, it isn't what the user chose.
        std::fs::remove_file(folder.join(MARK)).unwrap();
        assert!(!drives.available(&folder) && read_mark(&folder).is_none());
    }

    #[test]
    fn lost_marks_come_back_only_for_the_folder_that_was_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let [backup, downloads, new] = ["backup", "downloads", "new"].map(|name| dir.path().join(name));
        let in_use = [backup.clone(), downloads.clone()];
        in_use
            .iter()
            .chain([&new])
            .for_each(|folder| std::fs::create_dir(folder).unwrap());
        for chosen in [Some(new.as_path()), None] {
            let drives = on_other_drives(&dir);
            drives.store.ensure_dir().unwrap();
            std::fs::write(drives.store.path(DRIVES_FILE), "{broken").unwrap();
            let drives = on_other_drives(&dir);
            assert!(drives.accept(chosen, &downloads, &in_use));
            for drives in [drives, on_other_drives(&dir)] {
                assert!(drives.available(chosen.unwrap_or(&downloads)));
                assert!(!drives.available(&backup), "nobody said which drive that is");
                assert!(read_mark(&backup).is_none());
            }
            assert!(accept(&on_other_drives(&dir), &backup));
            assert!(on_other_drives(&dir).available(&backup));
            std::fs::remove_file(backup.join(MARK)).unwrap();
        }
    }

    #[test]
    fn parallel_downloads_agree_on_one_mark() {
        let dir = tempfile::tempdir().unwrap();
        for round in 0..20 {
            let drives = Drives::load(Store::new(dir.path().join("data")));
            let folder = dir.path().join(round.to_string());
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| assert!(drives.mark(&folder)));
                }
            });
            let marks = drives.lock().clone().unwrap();
            assert_eq!(marks.get(&name(&folder)), Some(&read_mark(&folder)));
        }
    }

    #[test]
    fn a_file_of_another_program_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let drives = Drives::load(Store::new(dir.path().join("data")));
        for (left, replaced) in [("", true), ("\0\0\0", true), ("someone else's", false)] {
            let folder = tempfile::tempdir_in(dir.path()).unwrap();
            let path = folder.path().join(MARK);
            std::fs::write(&path, left).unwrap();
            assert_eq!(drives.mark(folder.path()), replaced, "{left:?}");
            assert_eq!(read_mark(folder.path()).is_some(), replaced);
            assert!(replaced || std::fs::read_to_string(&path).unwrap() == left);
        }
    }

    #[test]
    fn nothing_is_saved_while_nobody_knows_which_drive_belongs_where() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, store) = (dir.path().join("clips"), Store::new(dir.path().join("data")));
        store.ensure_dir().unwrap();
        // A mark that can't be remembered would be unknown after a restart.
        std::fs::create_dir(store.path(DRIVES_FILE)).unwrap();
        let drives = Drives::load(store.clone());
        assert!(!drives.available(&folder) && !drives.mark(&folder));
        assert!(!accept(&drives, &folder) && !drives.available(&folder));
        std::fs::remove_dir(store.path(DRIVES_FILE)).unwrap();
        std::fs::write(store.path(DRIVES_FILE), "{broken").unwrap();
        let load = || Drives::load(store.clone());
        assert!(!load().available(&folder));
        // Going back to the default is a choice, too.
        for chosen in [Some(folder.as_path()), None] {
            std::fs::write(store.path(DRIVES_FILE), "{broken").unwrap();
            let drives = load();
            assert!(drives.accept(chosen, &folder, std::slice::from_ref(&folder)));
            assert!(drives.available(&folder) && load().available(&folder));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_place_for_drives_is_not_used_without_one() {
        let drive = |folder: &str, app_data: &str| drive_of(Path::new(folder), Path::new(app_data));
        assert_eq!(drive("/media/not/there/clips", "/"), Drive::Missing);
        // Someone keeps everything on such a drive.
        assert_eq!(drive("/media/not/there/clips", "/media/not"), Drive::Own);
        assert_eq!(drive("/not/there/clips", "/"), Drive::Own);
        assert_eq!(drive("/dev/not/there", "/"), Drive::Other);
        // Home folders can be on a partition of their own.
        for place in ["/Volumes", "/media", "/run/media"] {
            let folder = format!("{place}/not/there/clips");
            assert_eq!(drive(&folder, "/dev"), Drive::Missing, "{place}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn knows_other_drives() {
        let dir = tempfile::tempdir().unwrap();
        assert!(same_drive(&dir.path().join("not/created/yet"), dir.path()));
        assert!(!same_drive(Path::new("/dev/not/created/yet"), dir.path()));
    }

    #[cfg(windows)]
    #[test]
    fn knows_other_drives() {
        let same = |one, other| same_drive(Path::new(one), Path::new(other));
        assert!(same(r"C:\Users\me\Videos", r"c:\Users\me\AppData"));
        assert!(!same(r"E:\Clips", r"C:\Users\me\AppData"));
        assert!(!same(r"\\server\share\clips", r"C:\Users\me\AppData"));
    }
}
