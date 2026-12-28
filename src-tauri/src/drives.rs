//! Keeps captures on the right drive.
//!
//! When a drive is disconnected, the path of a folder on it can suddenly mean something else: an
//! empty mount point, or another drive that got the same name or letter. Captures saved there would
//! be out of reach once the drive is back, or in someone else's hands. So a folder that the user
//! chooses on another drive gets a small hidden file, and Greenroom only saves there while that
//! file is present.

use crate::xbox::storage::Store;
use crate::xbox::{log, Error, Result};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

/// Not part of config.json, because older builds drop settings they don't know.
const DRIVES_FILE: &str = "drives.json";
const MARK: &str = ".greenroom";

/// By folder.
type Marks = BTreeMap<String, Uuid>;

pub struct Drives {
    store: Store,
    /// The marks of folders that the user chose on other drives than the app data.
    marks: Mutex<Marks>,
    /// Tests have no other drive.
    drive_of: fn(&Path, &Path) -> Drive,
}

impl Drives {
    pub fn load(store: Store) -> Self {
        let marks = store.load(DRIVES_FILE).unwrap_or_else(|error| {
            log::write(format!("drives: {error}"));
            None
        });
        Self {
            // Without its mark, a folder on another drive has to be chosen again.
            marks: Mutex::new(marks.unwrap_or_default()),
            drive_of,
            store,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Marks> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether this folder has a mark, so it can be recognized.
    pub fn knows(&self, folder: &Path) -> bool {
        self.lock().contains_key(&name(folder))
    }

    /// Whether captures can be saved in this folder now. Its drive may take a while to answer.
    /// Without a mark, another drive will only do if `any_drive` is fine.
    pub fn available(&self, folder: &Path, any_drive: bool) -> bool {
        let mark = self.lock().get(&name(folder)).copied();
        if mark.is_some() {
            return read_mark(folder) == mark;
        }
        match (self.drive_of)(folder, self.store.dir()) {
            Drive::Own => folder_available(folder),
            Drive::Other => any_drive && folder_available(folder),
            Drive::Missing => false,
        }
    }

    /// The user chose this folder, so the drive that is there now is the right one. Nothing changes
    /// if the folder couldn't be recognized later.
    pub fn accept(&self, folder: &Path) -> Result<()> {
        let unusable = |error| {
            log::write(format!("drives: could not mark a folder ({error})"));
            Error::msg("Greenroom can't save captures in this folder. Choose another one.")
        };
        let mark = match (self.drive_of)(folder, self.store.dir()) {
            Drive::Own => None,
            Drive::Other => Some(find_mark(folder).map_err(unusable)?),
            Drive::Missing => {
                return Err(Error::msg(
                    "No drive is connected in this place. Choose another folder.",
                ))
            }
        };
        let mut slot = self.lock();
        let mut marks = slot.clone();
        match mark {
            Some(mark) => marks.insert(name(folder), mark),
            None => marks.remove(&name(folder)),
        };
        if *slot != marks {
            self.store.save(DRIVES_FILE, &marks).map_err(unusable)?;
            *slot = marks;
        }
        Ok(())
    }

    /// Every folder counts as one on another drive than the app data.
    #[cfg(test)]
    pub(crate) fn elsewhere(store: Store) -> Self {
        Self {
            drive_of: |_, _| Drive::Other,
            ..Self::load(store)
        }
    }
}

fn name(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}

/// The mark of this folder, which gets one if needed.
fn find_mark(folder: &Path) -> std::io::Result<Uuid> {
    read_mark(folder).map_or_else(|| write_mark(folder), Ok)
}

fn read_mark(folder: &Path) -> Option<Uuid> {
    let text = std::fs::read_to_string(folder.join(MARK)).ok()?;
    text.trim().parse().ok()
}

fn write_mark(folder: &Path) -> std::io::Result<Uuid> {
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

    fn load(dir: &tempfile::TempDir) -> Drives {
        Drives::load(Store::new(dir.path().join("data")))
    }

    fn on_other_drives(dir: &tempfile::TempDir) -> Drives {
        Drives::elsewhere(Store::new(dir.path().join("data")))
    }

    #[test]
    fn recognizes_the_drive_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let [drive, unplugged] = ["drive", "unplugged"].map(|name| dir.path().join(name));
        let folder = drive.join("clips");
        std::fs::create_dir_all(&folder).unwrap();
        let drives = on_other_drives(&dir);
        drives.accept(&folder).unwrap();
        for drives in [drives, on_other_drives(&dir)] {
            let available = || drives.available(&folder, false);
            assert!(available());
            std::fs::rename(&drive, &unplugged).unwrap();
            assert!(!available());
            std::fs::create_dir(&drive).unwrap();
            assert!(!available(), "an empty mount point");
            std::fs::create_dir(&folder).unwrap();
            assert!(!available(), "another drive");
            write_mark(&folder).unwrap();
            assert!(!available(), "another drive that was used, too");
            std::fs::remove_dir_all(&drive).unwrap();
            std::fs::rename(&unplugged, &drive).unwrap();
            assert!(available());
        }
    }

    #[test]
    fn only_the_user_can_tell_which_drive_is_the_right_one() {
        let dir = tempfile::tempdir().unwrap();
        let [folder, other] = ["clips", "other"].map(|name| dir.path().join(name));
        for folder in [&folder, &other] {
            std::fs::create_dir(folder).unwrap();
        }
        let available = |folder: &Path| on_other_drives(&dir).available(folder, false);
        assert!(!available(&folder), "older versions didn't mark it");
        let file = load(&dir).store.path(DRIVES_FILE);
        let lose: [fn(&Path) -> std::io::Result<()>; 2] = [
            |file| std::fs::remove_file(file),
            |file| std::fs::write(file, "{broken"),
        ];
        for lose in lose {
            on_other_drives(&dir).accept(&folder).unwrap();
            assert!(available(&folder) && !available(&other));
            lose(&file).unwrap();
            assert!(!available(&folder));
        }
        assert!(on_other_drives(&dir).available(&other, true), "any drive will do");
        assert!(read_mark(&other).is_none());
    }

    #[test]
    fn a_folder_on_the_same_drive_needs_no_mark() {
        let dir = tempfile::tempdir().unwrap();
        let (drives, folder) = (load(&dir), dir.path().join("clips"));
        assert!(
            drives.available(&folder, false) && !folder.exists(),
            "it can be created"
        );
        std::fs::create_dir(&folder).unwrap();
        on_other_drives(&dir).accept(&folder).unwrap();
        // The files were copied from the other drive since then.
        std::fs::remove_file(folder.join(MARK)).unwrap();
        let drives = load(&dir);
        assert!(!drives.available(&folder, false));
        drives.accept(&folder).unwrap();
        assert!(drives.available(&folder, false) && load(&dir).available(&folder, false));
        assert!(read_mark(&folder).is_none());
    }

    #[test]
    fn a_folder_that_cannot_be_recognized_later_is_not_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let drives = on_other_drives(&dir);
        let folder = dir.path().join("clips");
        assert!(drives.accept(&folder).is_err(), "its drive just disappeared");
        assert!(!folder.exists());
        std::fs::create_dir(&folder).unwrap();
        let empty_place = Drives {
            drive_of: |_, _| Drive::Missing,
            ..load(&dir)
        };
        assert!(empty_place.accept(&folder).is_err() && read_mark(&folder).is_none());
        // A mark that can't be remembered would be unknown after a restart.
        std::fs::create_dir_all(drives.store.path(DRIVES_FILE)).unwrap();
        assert!(drives.accept(&folder).is_err() && !drives.available(&folder, false));
        std::fs::remove_dir(drives.store.path(DRIVES_FILE)).unwrap();
        drives.accept(&folder).unwrap();
        assert!(drives.available(&folder, false));
        // Another drive is in its place now, and another program uses a file with that name there.
        std::fs::write(folder.join(MARK), "someone else's").unwrap();
        assert!(drives.accept(&folder).is_err() && !drives.available(&folder, false));
        // Whatever comes next, it isn't what the user chose.
        std::fs::remove_file(folder.join(MARK)).unwrap();
        assert!(!drives.available(&folder, false) && read_mark(&folder).is_none());
    }

    #[test]
    fn a_file_of_another_program_is_never_replaced() {
        for (left, replaced) in [("", true), ("\0\0\0", true), ("someone else's", false)] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join(MARK);
            std::fs::write(&path, left).unwrap();
            let mark = find_mark(folder.path()).ok();
            assert_eq!(mark.is_some(), replaced, "{left:?}");
            assert_eq!(read_mark(folder.path()), mark);
            // Someone else's file stays, and so does a good mark.
            assert!(replaced || std::fs::read_to_string(&path).unwrap() == left);
            assert_eq!(find_mark(folder.path()).ok(), mark);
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
