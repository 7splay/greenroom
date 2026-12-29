//! Saving captures to disk with readable, unique file names.

use crate::pictures;
use crate::xbox::captures::{Capture, CaptureKind};
use crate::xbox::storage::Store;
use crate::xbox::{log, Error, Result};
use chrono::{DateTime, Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Everything an account ever saved, so a deleted file isn't mistaken for a new capture.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Archive {
    pub files: BTreeMap<String, PathBuf>,
    identities: BTreeMap<String, SavedFile>,
    /// The backup or download folder that each file was saved in, which may have subfolders.
    folders: BTreeMap<String, PathBuf>,
    /// What Xbox said about each capture, which it may have deleted since.
    captures: BTreeMap<String, Capture>,
    pub preferences: Option<Preferences>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    /// Back up captures uploaded from this time on (Unix milliseconds); None turns backup off.
    pub since: Option<i64>,
    pub kind: Option<CaptureKind>,
    pub minutes: u16,
    pub parallel: u8,
    pub folders: Folders,
    pub date_first: bool,
    pub notify: bool,
    /// Save a capture again when its file was deleted or moved.
    pub restore_deleted: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            since: None,
            kind: None,
            minutes: 5,
            parallel: 2,
            folders: Folders::Flat,
            date_first: false,
            notify: true,
            restore_deleted: false,
        }
    }
}

impl Preferences {
    /// Values the UI offers; anything else is brought into range.
    pub fn sanitize(mut self) -> Self {
        self.minutes = self.minutes.clamp(1, 60);
        self.parallel = self.parallel.clamp(1, 4);
        self
    }

    /// Whether capture backup includes this capture.
    pub fn covers(&self, capture: &Capture) -> bool {
        let uploaded = capture
            .uploaded_at
            .as_ref()
            .or(capture.date.as_ref())
            .and_then(|date| DateTime::parse_from_rfc3339(date).ok())
            .map(|date| date.timestamp_millis());
        // A state means Xbox is still processing the upload.
        capture.state.is_none()
            && self.kind.is_none_or(|kind| kind == capture.kind)
            && self
                .since
                .zip(uploaded)
                .is_some_and(|(since, uploaded)| uploaded >= since)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Folders {
    #[default]
    Flat,
    Game,
    Month,
    GameMonth,
}

// Detect replacement without reading every video on each periodic scan.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct SavedFile {
    bytes: u64,
    modified: std::time::SystemTime,
    // Older builds need these two to read the archive. They aren't compared, because they can
    // change whenever a drive is mounted again.
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
}

impl SavedFile {
    /// Times may differ a little, because FAT32 only keeps every other second.
    fn matches(&self, other: &Self) -> bool {
        let apart = self
            .modified
            .duration_since(other.modified)
            .unwrap_or_else(|later| later.duration());
        self.bytes == other.bytes && apart <= Duration::from_secs(2)
    }

    /// Whether this is the same file, and not one that took its place.
    fn is(&self, other: &Self) -> bool {
        #[cfg(unix)]
        {
            let file = |saved: &Self| (saved.device, saved.inode, saved.bytes);
            file(self) == file(other)
        }
        #[cfg(not(unix))]
        {
            self.matches(other)
        }
    }

    fn inspect(path: &Path) -> std::io::Result<Self> {
        Self::new(&path.symlink_metadata()?)
    }

    fn new(meta: &std::fs::Metadata) -> std::io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        if !meta.is_file() {
            return Err(std::io::Error::other("Expected a regular capture file."));
        }
        Ok(Self {
            bytes: meta.len(),
            modified: meta.modified()?,
            #[cfg(unix)]
            device: meta.dev(),
            #[cfg(unix)]
            inode: meta.ino(),
        })
    }
}

/// What became of saved files.
#[derive(Default)]
pub struct Look {
    /// Still there and unchanged.
    pub present: BTreeMap<String, PathBuf>,
    /// Deleted, moved, or on a drive that isn't connected.
    pub missing: HashSet<String>,
}

impl Archive {
    /// Looks for the files of some captures, or of all. Their drives may take a while to answer.
    pub fn look(&self, ids: Option<&[String]>) -> Look {
        let files: Vec<_> = match ids {
            Some(ids) => ids.iter().filter_map(|id| self.files.get_key_value(id)).collect(),
            None => self.files.iter().collect(),
        };
        let mut look = Look::default();
        for (id, path) in files {
            match SavedFile::inspect(path) {
                Ok(found) if self.identities.get(id).is_some_and(|saved| saved.matches(&found)) => {
                    look.present.insert(id.clone(), path.clone());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    look.missing.insert(id.clone());
                }
                // Replaced by something else, or impossible to tell.
                _ => {}
            }
        }
        look
    }

    pub fn record(&mut self, item: &Capture, file: &PlacedFile) {
        self.identities.insert(item.id.clone(), file.saved.clone());
        self.folders.insert(item.id.clone(), file.root.clone());
        self.files.insert(item.id.clone(), file.path.clone());
        self.describe(item);
    }

    /// Keeps what stays true about a capture without Xbox.
    fn describe(&mut self, item: &Capture) {
        let kept = Capture {
            thumbnail: None,
            media: None,
            media_expiry: None,
            state: None,
            restricted: false,
            views: None,
            likes: None,
            ..item.clone()
        };
        self.captures.insert(item.id.clone(), kept);
    }

    /// Adds everything that was saved while this history couldn't be read.
    pub fn absorb(&mut self, later: &Self) {
        self.files.extend(later.files.clone());
        self.identities.extend(later.identities.clone());
        self.folders.extend(later.folders.clone());
        self.captures.extend(later.captures.clone());
    }

    /// The capture in a saved file, without any links. Older versions only wrote down the file.
    pub fn capture(&self, id: &str) -> Option<Capture> {
        let known = self.captures.get(id).cloned();
        known.or_else(|| Some(guess(id, self.files.get(id)?)))
    }

    /// Whether an older version saved this without writing down what it is.
    fn is_vague(&self, id: &str) -> bool {
        self.files.contains_key(id) && !self.captures.contains_key(id)
    }

    /// Whether some saved captures are only known by the names of their files.
    pub fn has_gaps(&self) -> bool {
        self.files.keys().any(|id| self.is_vague(id))
    }

    /// Fills gaps with what Xbox says about these captures. Returns the ones that were missing.
    pub fn learn(&mut self, items: &[Capture]) -> Vec<String> {
        let vague: Vec<_> = items.iter().filter(|item| self.is_vague(&item.id)).collect();
        for item in &vague {
            self.describe(item);
        }
        vague.into_iter().map(|item| item.id.clone()).collect()
    }

    /// Xbox doesn't know the rest any more, so the names of the files have to do. Returns what
    /// was added.
    pub fn close_gaps(&mut self) -> Vec<String> {
        // Other captures of the same game tell how it is really spelled.
        let known = self.captures.values();
        let games: BTreeMap<_, _> = known
            .map(|item| {
                (
                    safe_title(&item.title_name),
                    (item.title_name.clone(), item.title_id.clone()),
                )
            })
            .collect();
        let mut closed = Vec::new();
        for (id, file) in &self.files {
            if self.captures.contains_key(id) {
                continue;
            }
            let mut item = guess(id, file);
            if let Some((name, title_id)) = games.get(&item.title_name) {
                item.title_name.clone_from(name);
                item.title_id.clone_from(title_id);
            }
            closed.push(id.clone());
            self.captures.insert(id.clone(), item);
        }
        closed
    }

    /// Whether a capture was saved in this backup or download folder.
    pub fn saved_in(&self, id: &str, folder: &Path) -> bool {
        self.folders.get(id).is_some_and(|saved| saved == folder)
    }

    /// Adds what older versions didn't write down: in which of the chosen `folders` they saved each
    /// file. Returns whether anything was missing.
    pub fn learn_folders(&mut self, folders: &[PathBuf]) -> bool {
        let known = self.folders.len();
        for (id, file) in &self.files {
            self.folders.entry(id.clone()).or_insert_with(|| {
                let around = folders.iter().filter(|folder| file.starts_with(folder));
                let closest = around.max_by_key(|folder| folder.components().count());
                // Another folder was chosen since then.
                let unknown = || file.parent().unwrap_or(file).to_owned();
                closest.cloned().unwrap_or_else(unknown)
            });
        }
        self.folders.len() > known
    }

    /// Whether both know the same file for a capture. One that was saved again is another file,
    /// even if it has the same name.
    pub fn agrees(&self, other: &Self, id: &str) -> bool {
        self.files.get(id) == other.files.get(id) && self.identities.get(id) == other.identities.get(id)
    }

    pub fn read(store: &Store, name: &str) -> Result<Self> {
        Ok(store
            .load(name)
            .map_err(|_| {
                log::write("capture: archive read failed");
                Error::msg("Could not read the capture archive. Check the app data folder.")
            })?
            .unwrap_or_default())
    }
}

fn safe_title(title: &str) -> String {
    let clean: String = title
        .chars()
        .take(55)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim();
    let upper = clean.to_ascii_uppercase();
    if clean.is_empty() {
        return "Unknown game".into();
    }
    if matches!(upper.as_str(), "CON" | "AUX" | "PRN" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
    {
        return format!("_{clean}");
    }
    clean.to_owned()
}

/// How file names tell when a capture was made.
const STAMP: &str = "%Y-%m-%d %H.%M.%S";

/// What the name of a file that `destination` came up with tells about the capture in it.
fn guess(id: &str, file: &Path) -> Capture {
    const LENGTH: usize = "2026-03-15 12.00.00".len();
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    // Without the number of a second file with the same name.
    let numbered = stem.strip_suffix(')').and_then(|rest| rest.rsplit_once(" ("));
    let name = match numbered {
        Some((name, number)) if number.parse::<u32>().is_ok() => name,
        _ => &*stem,
    };
    let date = |stamp: Option<&str>| {
        let date = NaiveDateTime::parse_from_str(stamp?, STAMP).ok()?;
        Some(date.and_local_timezone(Local).earliest()?.to_rfc3339())
    };
    let (start, end) = (name.get(..LENGTH), name.len().checked_sub(LENGTH));
    let (title, date) = if let Some(date) = date(start) {
        (&name[LENGTH..], Some(date))
    } else if let Some((end, date)) = end.and_then(|end| Some((end, date(name.get(end..))?))) {
        (&name[..end], Some(date))
    } else {
        (name, None)
    };
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    let video = matches!(&*extension, "mp4" | "mov");
    Capture {
        id: id.into(),
        content_id: id.rsplit(':').next().unwrap_or_default().into(),
        kind: if video {
            CaptureKind::Clip
        } else {
            CaptureKind::Screenshot
        },
        title_id: None,
        title_name: safe_title(title),
        date,
        uploaded_at: None,
        duration_seconds: None,
        width: None,
        height: None,
        thumbnail: None,
        media: None,
        media_expiry: None,
        state: None,
        restricted: false,
        views: None,
        likes: None,
        device: None,
    }
}

fn destination(root: &Path, capture: &Capture, prefs: &Preferences) -> (PathBuf, String) {
    let title = safe_title(&capture.title_name);
    let date = capture
        .date
        .as_deref()
        .and_then(|d| DateTime::parse_from_rfc3339(d).ok())
        .map(|d| d.with_timezone(&Local));
    let mut dir = root.to_owned();
    if matches!(prefs.folders, Folders::Game | Folders::GameMonth) {
        dir.push(&title);
    }
    if matches!(prefs.folders, Folders::Month | Folders::GameMonth) {
        dir.push(
            date.map(|d| d.format("%Y-%m").to_string())
                .unwrap_or_else(|| "Undated".into()),
        );
    }
    let stamp = date.map(|d| d.format(STAMP).to_string()).unwrap_or_else(|| {
        capture
            .content_id
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(8)
            .collect()
    });
    let stem = if prefs.date_first {
        format!("{stamp} {title}")
    } else {
        format!("{title} {stamp}")
    };
    (dir, stem)
}

use tokio::io::AsyncWriteExt;

const ALLOWED: [&str; 6] = ["mp4", "mov", "jpg", "jpeg", "png", "webp"];

pub fn extension(capture: &Capture, url: &str) -> String {
    let from_url = url::Url::parse(url)
        .ok()
        .and_then(|u| u.path().rsplit('.').next().map(str::to_lowercase))
        .filter(|e| ALLOWED.contains(&e.as_str()));
    from_url.unwrap_or_else(|| {
        if capture.kind == CaptureKind::Clip {
            "mp4".into()
        } else {
            "png".into()
        }
    })
}

const PARTIAL_PREFIX: &str = ".greenroom-";
const PARTIAL_SUFFIX: &str = ".part";

/// Removes partial downloads that a crash or power cut left in a save folder.
fn sweep_partials(root: &Path) {
    let hour = Duration::from_secs(3600);
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(PARTIAL_PREFIX) || !name.ends_with(PARTIAL_SUFFIX) {
            continue;
        }
        let abandoned = entry
            .metadata()
            .ok()
            .filter(std::fs::Metadata::is_file)
            .and_then(|meta| meta.modified().ok()?.elapsed().ok())
            .is_some_and(|age| age > hour);
        if abandoned && std::fs::remove_file(entry.path()).is_ok() {
            log::write("capture: removed an abandoned partial download");
        }
    }
}

/// Runs work that may have to wait for a drive, without holding up other tasks.
pub fn blocking<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current().map(|runtime| runtime.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        // Tests have only one thread.
        _ => work(),
    }
}

/// An unfinished file. It is closed and removed unless it gets another name, and a drive can take
/// its time even for that.
struct Partial {
    file: Option<tokio::fs::File>,
    path: Option<tempfile::TempPath>,
}

impl Drop for Partial {
    fn drop(&mut self) {
        blocking(|| {
            drop(self.file.take());
            drop(self.path.take());
        });
    }
}

/// A finished download that doesn't have its final name yet.
pub struct PendingFile {
    /// The backup or download folder.
    pub root: PathBuf,
    partial: Partial,
    folder: PathBuf,
    stem: String,
    ext: String,
}

/// A capture under its final name. Its file is removed again unless it is kept.
pub struct PlacedFile {
    /// The backup or download folder.
    pub root: PathBuf,
    path: PathBuf,
    saved: SavedFile,
    keep: bool,
}

impl PlacedFile {
    /// Leaves the file where it is.
    pub fn keep(mut self) {
        self.keep = true;
    }
}

impl Drop for PlacedFile {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        blocking(|| {
            // Another program may have moved it and put something else there.
            let ours = SavedFile::inspect(&self.path).is_ok_and(|found| found == self.saved);
            if !ours || std::fs::remove_file(&self.path).is_err() {
                log::write("capture: could not remove an unwanted file");
            }
        });
    }
}

use cap_std::fs::Dir;
use std::io::ErrorKind::AlreadyExists;

/// Moves a file to a new name in one step, so it can't replace another file.
fn move_to_new_name(from: &Dir, name: &OsStr, to: &Dir, new: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use rustix::{fs::RenameFlags, io::Errno};
        match rustix::fs::renameat_with(from, name, to, new, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            Err(Errno::EXIST) => return Err(AlreadyExists.into()),
            // Some network drives only know hard links.
            Err(_) => {}
        }
    }
    // The old name is removed with the rest of the download.
    from.hard_link(name, to, new)
}

impl PendingFile {
    /// Gives the file its final name, leaving out names that are `reserved` or in use.
    pub fn place(self, reserved: impl Fn(&Path) -> bool) -> Result<PlacedFile> {
        self.place_with(move_to_new_name, reserved)
    }

    // All generated components are resolved relative to an open directory
    // capability. A symlink cannot redirect a write outside the chosen root.
    fn place_with(
        self,
        move_to_new_name: impl Fn(&Dir, &OsStr, &Dir, &str) -> std::io::Result<()>,
        reserved: impl Fn(&Path) -> bool,
    ) -> Result<PlacedFile> {
        let root = Dir::open_ambient_dir(&self.root, cap_std::ambient_authority())?;
        let folder = if self.folder.as_os_str().is_empty() {
            root.try_clone()?
        } else {
            root.create_dir_all(&self.folder)?;
            root.open_dir(&self.folder)?
        };
        let missing = || Error::msg("Missing temporary capture.");
        let partial = self.partial.path.as_ref().ok_or_else(missing)?;
        let ours = SavedFile::inspect(partial)?;
        let partial = partial.file_name().ok_or_else(missing)?;
        let mut claim = cap_std::fs::OpenOptions::new();
        claim.write(true).create_new(true);
        for number in 1..=10000 {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!(" ({number})")
            };
            let file = format!("{}{suffix}.{}", self.stem, self.ext);
            let path = self.root.join(&self.folder).join(&file);
            if reserved(&path) {
                continue;
            }
            let placed = |saved| PlacedFile {
                root: self.root.clone(),
                path: path.clone(),
                saved,
                keep: false,
            };
            match move_to_new_name(&root, partial, &folder, &file) {
                Ok(()) => {}
                Err(error) if error.kind() == AlreadyExists => continue,
                // exFAT and FAT32 drives can't do that. There, an empty file claims the name first.
                Err(_) => {
                    let claimed = match folder.open_with(&file, &claim) {
                        Ok(claimed) => SavedFile::new(&claimed.into_std().metadata()?)?,
                        Err(error) if error.kind() == AlreadyExists => continue,
                        Err(error) => return Err(error.into()),
                    };
                    // If the capture can't replace the empty file, this removes it again.
                    let claimed = placed(claimed);
                    root.rename(partial, &folder, &file)?;
                    claimed.keep();
                }
            }
            // Another program may have been faster to put something else there. That isn't ours.
            let found = SavedFile::inspect(&path).ok().filter(|found| found.is(&ours));
            return Ok(placed(found.unwrap_or(ours)));
        }
        Err(Error::msg(
            "Too many duplicate capture names. Choose another folder.",
        ))
    }
}

/// Starts a download. The file becomes the capture, so it is created like any other file. The usual
/// temporary files are private on Unix and marked as disposable on Windows.
fn partial_file(root: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix(PARTIAL_PREFIX)
        .suffix(PARTIAL_SUFFIX)
        .make_in(root, |path| std::fs::File::create_new(path))
}

fn transfer_error(error: reqwest::Error, message: &str) -> Error {
    // reqwest errors may contain signed media URLs. Only log classifications.
    log::write(format!(
        "capture transfer failed: status={:?} timeout={} connect={} body={}",
        error.status().map(|status| status.as_u16()),
        error.is_timeout(),
        error.is_connect(),
        error.is_body()
    ));
    if error.status().is_some() {
        Error::msg(message)
    } else {
        Error::Network(message.into())
    }
}

async fn media(client: &reqwest::Client, capture: &Capture) -> Result<reqwest::Response> {
    let url = capture
        .media
        .as_deref()
        .ok_or_else(|| Error::msg("Xbox hasn't provided a download link yet."))?;
    client
        .get(url)
        .timeout(Duration::from_secs(1800))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| transfer_error(e, "Couldn't fetch the capture. Check your connection and retry."))
}

/// Pictures are read as a whole, up to this size.
const MAX_PICTURE: u64 = 64 * 1024 * 1024;

fn too_large() -> Error {
    Error::msg("This picture is too large.")
}

async fn picture(mut response: reqwest::Response) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| transfer_error(e, "Picture download interrupted."))?
    {
        if (bytes.len() + chunk.len()) as u64 > MAX_PICTURE {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub async fn screenshot(client: &reqwest::Client, capture: &Capture) -> Result<Vec<u8>> {
    picture(media(client, capture).await?).await
}

/// The small picture that Xbox shows for a capture.
pub async fn thumbnail(client: &reqwest::Client, capture: &Capture) -> Result<Vec<u8>> {
    let missing = || Error::msg("Xbox has no picture of this capture.");
    let url = capture.thumbnail.as_deref().ok_or_else(missing)?;
    let response = client.get(url).send().await;
    let response = response.and_then(reqwest::Response::error_for_status);
    picture(response.map_err(|e| transfer_error(e, "Couldn't fetch a picture."))?).await
}

/// A screenshot that was saved earlier. Its drive may take a while to answer.
pub fn read_screenshot(file: &Path) -> Result<Vec<u8>> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let file = std::fs::File::open(file)?;
        file.take(MAX_PICTURE + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().map_err(|error| {
        log::write(format!("capture: saved file unreadable ({:?})", error.kind()));
        Error::msg("Couldn't read the saved file.")
    })?;
    if bytes.len() as u64 > MAX_PICTURE {
        return Err(too_large());
    }
    Ok(bytes)
}

/// A screenshot the way the clipboard needs it.
pub fn for_clipboard(bytes: &[u8]) -> Result<tauri::image::Image<'static>> {
    let picture = pictures::decode(bytes)?.into_rgba8();
    let (width, height) = picture.dimensions();
    Ok(tauri::image::Image::new_owned(picture.into_raw(), width, height))
}

/// `target` says where and how to save. It is asked once Xbox answers and again when the file is
/// there, because the drive can disappear at any time.
pub async fn download(
    client: &reqwest::Client,
    capture: &Capture,
    target: impl Fn() -> Result<(PathBuf, Preferences)>,
    progress: impl Fn(u64, Option<u64>),
) -> Result<PendingFile> {
    let mut response = media(client, capture).await?;
    let total = response.content_length();
    let (root, prefs) = target()?;
    let (folder, stem) = destination(Path::new(""), capture, &prefs);
    let created = blocking(|| {
        std::fs::create_dir_all(&root)?;
        partial_file(&root)
    });
    let (file, path) = created?.into_parts();
    let mut partial = Partial {
        file: None,
        path: Some(path),
    };
    let file = partial.file.insert(tokio::fs::File::from_std(file));
    target()?;
    let swept = root.clone();
    tokio::task::spawn_blocking(move || sweep_partials(&swept));
    let mut bytes = 0;
    let mut last = Instant::now();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| transfer_error(e, "Download interrupted. Try again."))?
    {
        file.write_all(&chunk).await?;
        bytes += chunk.len() as u64;
        if last.elapsed() >= Duration::from_millis(250) {
            progress(bytes, total);
            last = Instant::now();
        }
    }
    if bytes == 0 || total.is_some_and(|size| size != bytes) {
        return Err(Error::msg("Incomplete download. Try again."));
    }
    file.flush().await?;
    blocking(|| drop(partial.file.take()));
    let ext = extension(capture, capture.media.as_deref().unwrap_or_default());
    Ok(PendingFile {
        root,
        partial,
        folder,
        stem,
        ext,
    })
}

/// A finished download, waiting for its final name.
#[cfg(test)]
pub(crate) fn staged(root: &Path, folder: &str) -> PendingFile {
    staged_as(root, folder, "mp4", b"capture")
}

#[cfg(test)]
pub(crate) fn staged_as(root: &Path, folder: &str, ext: &str, content: &[u8]) -> PendingFile {
    let temp = partial_file(root).unwrap();
    std::fs::write(temp.path(), content).unwrap();
    PendingFile {
        root: root.into(),
        partial: Partial {
            file: None,
            path: Some(temp.into_temp_path()),
        },
        folder: folder.into(),
        stem: "a".into(),
        ext: ext.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_preserves_rgba_and_rejects_invalid_media() {
        let pixels = vec![10, 20, 30, 255, 40, 50, 60, 127];
        let source = image::RgbaImage::from_raw(2, 1, pixels.clone()).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        source.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let image = for_clipboard(png.get_ref()).unwrap();
        assert_eq!((image.width(), image.height()), (2, 1));
        assert_eq!(image.rgba(), pixels);
        assert!(for_clipboard(&[1, 2, 3]).is_err());
    }

    fn capture(kind: CaptureKind) -> Capture {
        Capture {
            id: "x".into(),
            content_id: "abcdef123456".into(),
            kind,
            title_id: None,
            title_name: "Halo: Infinite/Test".into(),
            date: None,
            uploaded_at: None,
            duration_seconds: None,
            width: None,
            height: None,
            thumbnail: None,
            media: None,
            media_expiry: None,
            state: None,
            restricted: false,
            views: None,
            likes: None,
            device: None,
        }
    }

    #[test]
    fn backup_covers_only_new_published_uploads_of_the_chosen_kind() {
        let mut prefs = Preferences::default();
        let mut item = capture(CaptureKind::Clip);
        item.uploaded_at = Some("2026-03-15T12:00:00Z".into());
        assert!(!prefs.covers(&item), "backup is off by default");
        prefs.since = Some(1);
        assert!(prefs.covers(&item));
        item.state = Some("PendingUpload".into());
        assert!(!prefs.covers(&item));
        item.state = None;
        prefs.kind = Some(CaptureKind::Screenshot);
        assert!(!prefs.covers(&item));
        prefs.kind = Some(CaptureKind::Clip);
        assert!(prefs.covers(&item));
        prefs.since = Some(i64::MAX);
        assert!(!prefs.covers(&item));
        prefs.since = Some(1);
        item.uploaded_at = None;
        assert!(!prefs.covers(&item), "no date to compare");
    }

    #[test]
    fn reads_archives_from_older_versions() {
        let json = r#"{"files":{"a":"/clips/a.mp4"},"identities":{},"preferences":{"since":5,"kind":"clip",
            "minutes":1,"parallel":1,"folders":"gameMonth","dateFirst":true,"notify":false}}"#;
        let archive: Archive = serde_json::from_str(json).unwrap();
        let prefs = archive.preferences.clone().unwrap();
        assert_eq!((prefs.since, prefs.minutes, prefs.notify), (Some(5), 1, false));
        assert!(!prefs.restore_deleted);
        assert_eq!(archive.files["a"], Path::new("/clips/a.mp4"));
        let wild = Preferences {
            minutes: 0,
            parallel: 200,
            ..prefs
        };
        let clean = wild.sanitize();
        assert_eq!((clean.minutes, clean.parallel), (1, 4));
    }

    #[test]
    fn backup_layout_stays_in_folder_and_uses_local_month() {
        let mut clip = capture(CaptureKind::Clip);
        clip.title_name = "../Halo".into();
        clip.date = Some("2026-03-15T12:00:00Z".into());
        let prefs = Preferences {
            folders: Folders::GameMonth,
            date_first: true,
            ..Default::default()
        };
        let (dir, stem) = destination(Path::new("root"), &clip, &prefs);
        assert_eq!(dir, Path::new("root").join("___Halo").join("2026-03"));
        assert!(stem.starts_with("2026-03"));
        assert_eq!(safe_title("CON"), "_CON");
        assert_eq!(safe_title("Command"), "Command");
    }

    #[test]
    fn names_are_safe_and_unique() {
        let clip = capture(CaptureKind::Clip);
        assert_eq!(
            destination(Path::new("."), &clip, &Preferences::default()).1,
            "Halo_ Infinite_Test abcdef12"
        );
        assert_eq!(extension(&clip, "https://x.invalid/a/b.MP4?sig=1"), "mp4");
        assert_eq!(extension(&clip, "https://x.invalid/a/b"), "mp4");
        assert_eq!(
            extension(&capture(CaptureKind::Screenshot), "https://x.invalid/a.exe"),
            "png"
        );
        let dir = crate::xbox::storage::temp_dir("dl");
        std::fs::write(dir.join("a.mp4"), b"").unwrap();
        let reserved = dir.join("a (2).mp4");
        let placed = staged(&dir, "").place(|path| path == reserved).unwrap();
        assert_eq!(placed.path, dir.join("a (3).mp4"));
    }

    /// Saves a capture the way a finished download does.
    fn save(archive: &mut Archive, root: &Path, folder: &str, id: &str) -> PathBuf {
        let placed = staged(root, folder).place(|_| false).unwrap();
        let mut item = capture(CaptureKind::Clip);
        item.id = id.into();
        archive.record(&item, &placed);
        placed.keep();
        archive.files[id].clone()
    }

    #[test]
    fn a_placed_file_stays_only_when_it_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let placed = staged(dir.path(), "game/month").place(|_| false).unwrap();
        let path = placed.path.clone();
        assert_eq!(path, dir.path().join("game/month/a.mp4"));
        assert_eq!(std::fs::read(&path).unwrap(), b"capture");
        drop(placed);
        assert!(!path.exists());
        assert!(save(&mut Archive::default(), dir.path(), "game/month", "x").exists());
        let left = |folder: &str| std::fs::read_dir(dir.path().join(folder)).unwrap().count();
        assert_eq!((left(""), left("game/month")), (1, 1), "no partial files");
        // A file that another program put there meanwhile isn't ours to remove.
        let placed = staged(dir.path(), "").place(|_| false).unwrap();
        let path = placed.path.clone();
        std::fs::rename(&path, dir.path().join("moved")).unwrap();
        std::fs::write(&path, b"someone else's").unwrap();
        drop(placed);
        assert_eq!(std::fs::read(&path).unwrap(), b"someone else's");
    }

    #[test]
    fn files_of_other_programs_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        let theirs = || std::fs::write(&path, b"someone else's");
        // Another program takes the name at the last moment.
        let taken = |from: &Dir, name: &OsStr, to: &Dir, new: &str| {
            theirs()?;
            move_to_new_name(from, name, to, new)
        };
        let placed = staged(dir.path(), "").place_with(taken, |_| false).unwrap();
        assert_eq!(placed.path, dir.path().join("a (2).mp4"));
        drop(placed);
        assert_eq!(std::fs::read(&path).unwrap(), b"someone else's");
        // Or it replaces the capture right away.
        std::fs::remove_file(&path).unwrap();
        let replaced = |from: &Dir, name: &OsStr, to: &Dir, new: &str| {
            move_to_new_name(from, name, to, new)?;
            std::fs::remove_file(&path)?;
            theirs()
        };
        drop(staged(dir.path(), "").place_with(replaced, |_| false).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"someone else's");
        // Even a file of the same size.
        std::fs::remove_file(&path).unwrap();
        let synced = |from: &Dir, name: &OsStr, to: &Dir, new: &str| {
            let copy = dir.path().join("copy");
            std::fs::write(&copy, b"another")?;
            // Files that come from another computer keep their dates.
            #[cfg(windows)]
            std::fs::File::options()
                .write(true)
                .open(&copy)?
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(60))?;
            move_to_new_name(from, name, to, new)?;
            std::fs::rename(copy, &path)
        };
        drop(staged(dir.path(), "").place_with(synced, |_| false).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"another");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn saves_on_drives_that_can_only_replace_files() {
        let dir = tempfile::tempdir().unwrap();
        let left = || std::fs::read_dir(dir.path()).unwrap().count();
        let unsupported = |_: &Dir, _: &OsStr, _: &Dir, _: &str| Err(std::io::ErrorKind::Unsupported.into());
        for name in ["a.mp4", "a (2).mp4"] {
            let placed = staged(dir.path(), "").place_with(unsupported, |_| false).unwrap();
            assert_eq!(placed.path, dir.path().join(name));
            assert_eq!(std::fs::read(&placed.path).unwrap(), b"capture");
            placed.keep();
        }
        drop(staged(dir.path(), "").place_with(unsupported, |_| false).unwrap());
        assert_eq!(left(), 2);
        // Without the download, no empty file stays behind either.
        let unplugged = |from: &Dir, name: &OsStr, _: &Dir, _: &str| {
            from.remove_file(name)?;
            Err(std::io::ErrorKind::Unsupported.into())
        };
        let file = staged(dir.path(), "");
        assert!(file.place_with(unplugged, |_| false).is_err());
        assert_eq!(left(), 2);
    }

    #[test]
    fn a_download_that_disappears_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let file = staged(dir.path(), "");
        std::fs::remove_file(file.partial.path.as_ref().unwrap()).unwrap();
        assert!(file.place(|_| false).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn remembers_which_folder_a_capture_was_saved_in() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("videos/greenroom");
        std::fs::create_dir_all(&old).unwrap();
        let mut archive = Archive::default();
        save(&mut archive, &old, "halo", "id");
        assert!(archive.saved_in("id", &old));
        assert!(!archive.saved_in("id", &dir.path().join("videos")));
        assert!(!archive.saved_in("unknown", &old));
    }

    #[test]
    fn learns_where_older_versions_saved_their_files() {
        let mut archive = Archive::default();
        let [videos, backup] = ["/videos", "/videos/backup"].map(PathBuf::from);
        for (id, file) in [
            ("download", "/videos/a.mp4"),
            ("backup", "/videos/backup/halo/b.mp4"),
            ("earlier", "/clips/c.mp4"),
        ] {
            archive.files.insert(id.into(), file.into());
        }
        assert!(archive.learn_folders(&[videos.clone(), backup.clone()]));
        assert!(archive.saved_in("download", &videos));
        assert!(archive.saved_in("backup", &backup) && !archive.saved_in("backup", &videos));
        assert!(archive.saved_in("earlier", Path::new("/clips")));
        // Folders that are chosen later don't change that.
        let learned = archive.folders.clone();
        assert!(!archive.learn_folders(&["/videos/backup/halo".into()]));
        assert!(archive.folders == learned);
    }

    #[test]
    fn a_saved_capture_is_known_without_xbox() {
        let dir = tempfile::tempdir().unwrap();
        let known = Capture {
            id: "id".into(),
            title_id: Some("7".into()),
            date: Some("2026-03-15T12:00:00+00:00".into()),
            duration_seconds: Some(30),
            device: Some("Xbox One".into()),
            ..capture(CaptureKind::Clip)
        };
        let listed = Capture {
            thumbnail: Some("https://xbox.test/thumbnail".into()),
            media: Some("https://xbox.test/media".into()),
            media_expiry: Some("2026-03-16T12:00:00+00:00".into()),
            restricted: true,
            views: Some(3),
            likes: Some(1),
            ..known.clone()
        };
        let mut archive = Archive::default();
        let placed = staged(dir.path(), "").place(|_| false).unwrap();
        archive.record(&listed, &placed);
        let written = serde_json::to_string(&archive).unwrap();
        let read: Archive = serde_json::from_str(&written).unwrap();
        assert_eq!(read.capture("id"), Some(known));
        assert_eq!(read.capture("unknown"), None);
        assert!(!written.contains("xbox.test"));
    }

    #[test]
    fn file_names_tell_what_is_in_them() {
        let mut item = capture(CaptureKind::Clip);
        item.date = Some("2026-03-15T12:00:00Z".into());
        let time = |item: &Capture| DateTime::parse_from_rfc3339(item.date.as_ref()?).ok();
        for date_first in [false, true] {
            let prefs = Preferences {
                date_first,
                folders: Folders::GameMonth,
                ..Default::default()
            };
            let (folder, stem) = destination(Path::new("/clips"), &item, &prefs);
            for number in ["", " (2)"] {
                let found = guess("gameclips:0a-1b", &folder.join(format!("{stem}{number}.mp4")));
                assert_eq!(found.title_name, "Halo_ Infinite_Test");
                assert_eq!(time(&found), time(&item));
                assert_eq!((&*found.content_id, found.kind), ("0a-1b", CaptureKind::Clip));
            }
        }
        for (name, title) in [
            ("Pokémon.png", "Pokémon"),
            ("é 2026-13-45 12.00.00.jpg", "é 2026-13-45 12_00_00"),
        ] {
            let found = guess("a", Path::new(name));
            assert_eq!((&*found.title_name, found.date), (title, None));
            assert_eq!(found.kind, CaptureKind::Screenshot);
        }
        let nameless = guess("a", Path::new("2026-03-15 12.00.00.mp4"));
        assert!(nameless.date.is_some() && nameless.title_name == "Unknown game");
    }

    #[test]
    fn xbox_or_else_file_names_tell_what_older_versions_saved() {
        let mut archive = Archive::default();
        for (id, name) in [
            ("a", "Halo_ Infinite_Test"),
            ("b", "Halo_ Infinite_Test"),
            ("c", "Hades"),
        ] {
            let file = format!("/clips/{name} 2026-03-15 12.00.00.mp4");
            archive.files.insert(id.into(), file.into());
        }
        assert!(archive.has_gaps());
        assert_eq!(archive.capture("a").unwrap().title_name, "Halo_ Infinite_Test");
        let listed = ["a", "never saved"].map(|id| Capture {
            id: id.into(),
            title_id: Some("7".into()),
            ..capture(CaptureKind::Clip)
        });
        assert_eq!(archive.learn(&listed), ["a"]);
        assert!(archive.learn(&listed).is_empty(), "nothing new");
        assert_eq!(archive.close_gaps(), ["b", "c"]);
        assert!(!archive.has_gaps() && archive.close_gaps().is_empty());
        let game = |id| archive.capture(id).map(|item| (item.title_name, item.title_id));
        // The same game is still one game.
        let halo = Some(("Halo: Infinite/Test".to_owned(), Some("7".to_owned())));
        assert_eq!((game("a"), game("b")), (halo.clone(), halo));
        assert_eq!(game("c"), Some(("Hades".into(), None)));
    }

    #[test]
    fn a_capture_that_was_saved_again_is_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut archive = Archive::default();
        let path = save(&mut archive, dir.path(), "", "id");
        let before = archive.clone();
        assert!(archive.agrees(&before, "id"));
        std::fs::rename(&path, dir.path().join("moved")).unwrap();
        assert_eq!(save(&mut archive, dir.path(), "", "id"), path);
        assert!(!archive.agrees(&before, "id"));
    }

    /// Answers one request with a small video as soon as `ready` lets it.
    fn media_server(ready: impl FnOnce() + Send + 'static) -> String {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/clip.mp4", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut request, _) = server.accept().unwrap();
            let _ = request.read(&mut [0; 4096]);
            ready();
            let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nvideo";
            let _ = request.write_all(answer);
        });
        url
    }

    #[tokio::test]
    async fn asks_where_to_save_only_when_xbox_answers() {
        let dir = tempfile::tempdir().unwrap();
        let drive = dir.path().join("drive");
        let (root, client) = (drive.join("clips"), reqwest::Client::new());
        let target = || {
            let there = drive.is_dir().then(|| (root.clone(), Preferences::default()));
            there.ok_or_else(|| Error::msg("The drive is gone."))
        };
        let mut clip = capture(CaptureKind::Clip);
        clip.media = Some(media_server(|| {}));
        std::fs::create_dir(&drive).unwrap();
        let file = download(&client, &clip, target, |_, _| {}).await.unwrap();
        let placed = file.place(|_| false).unwrap();
        assert!(placed.path.starts_with(&root));
        assert_eq!(std::fs::read(&placed.path).unwrap(), b"video");
        drop(placed);
        // The drive is disconnected while the request is on its way.
        let unplugged = drive.clone();
        clip.media = Some(media_server(move || std::fs::remove_dir_all(unplugged).unwrap()));
        assert!(download(&client, &clip, target, |_, _| {}).await.is_err());
        assert!(!drive.exists());
        // Or right after the answer, so the file ends up somewhere else.
        let asked = std::cell::Cell::new(false);
        let target = || {
            let there = !asked.replace(true);
            there
                .then(|| (root.clone(), Preferences::default()))
                .ok_or_else(|| Error::msg("The drive is gone."))
        };
        clip.media = Some(media_server(|| {}));
        assert!(download(&client, &clip, target, |_, _| {}).await.is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn tells_deleted_files_from_changed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let mut archive = Archive::default();
        let [same, changed, deleted] =
            ["same", "changed", "deleted"].map(|id| save(&mut archive, dir.path(), "", id));
        std::fs::write(&changed, b"edited in place").unwrap();
        std::fs::remove_file(&deleted).unwrap();
        let look = archive.look(None);
        assert_eq!(look.present, BTreeMap::from([("same".into(), same)]));
        assert_eq!(look.missing, HashSet::from(["deleted".into()]));
        let look = archive.look(Some(&["deleted".into(), "unknown".into()]));
        assert!(look.present.is_empty() && look.missing.len() == 1);
    }

    #[test]
    fn a_recovered_history_learns_what_was_saved_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let (mut history, mut meanwhile) = (Archive::default(), Archive::default());
        save(&mut history, dir.path(), "", "old");
        save(&mut meanwhile, dir.path(), "", "new");
        history.absorb(&meanwhile);
        assert_eq!(history.look(None).present.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_remounted_drive_keeps_its_saved_captures() {
        let dir = tempfile::tempdir().unwrap();
        let mut archive = Archive::default();
        save(&mut archive, dir.path(), "", "id");
        let identity = archive.identities.get_mut("id").unwrap();
        identity.device += 1;
        identity.inode += 1;
        identity.modified += Duration::from_millis(1900);
        assert_eq!(archive.look(None).present.len(), 1);
        archive.identities.get_mut("id").unwrap().modified += Duration::from_secs(60);
        let look = archive.look(None);
        assert!(
            look.present.is_empty() && look.missing.is_empty(),
            "changed since"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_capture_has_the_permissions_of_an_ordinary_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ordinary = dir.path().join("ordinary");
        std::fs::write(&ordinary, b"").unwrap();
        let saved = save(&mut Archive::default(), dir.path(), "", "id");
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode();
        assert_eq!(mode(&saved), mode(&ordinary));
    }

    #[test]
    fn sweeps_only_its_own_abandoned_partials() {
        let dir = tempfile::tempdir().unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(7200);
        for (name, age) in [
            (".greenroom-abc.part", Some(old)),
            (".greenroom-running.part", None),
            ("holiday.part", Some(old)),
            (".greenroom-notes.txt", Some(old)),
        ] {
            let file = std::fs::File::create(dir.path().join(name)).unwrap();
            if let Some(age) = age {
                file.set_modified(age).unwrap();
            }
        }
        sweep_partials(dir.path());
        sweep_partials(&dir.path().join("missing"));
        let mut left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [".greenroom-notes.txt", ".greenroom-running.part", "holiday.part"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn organized_capture_rejects_redirected_parent() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("game")).unwrap();
        assert!(staged(root.path(), "game/month").place(|_| false).is_err());
        assert!(!outside.path().join("month").exists());
    }
}
