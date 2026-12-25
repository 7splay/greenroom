//! Saving captures to disk with readable, unique file names.

use crate::xbox::captures::{Capture, CaptureKind};
use crate::xbox::storage::Store;
use crate::xbox::{log, Error, Result};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Archive {
    pub files: BTreeMap<String, PathBuf>,
    pub preferences: Option<Preferences>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub since: Option<i64>,
    pub kind: Option<CaptureKind>,
    pub minutes: u16,
    pub parallel: u8,
    pub folders: Folders,
    pub date_first: bool,
    pub notify: bool,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Folders {
    #[default]
    Flat,
    Game,
    Month,
    GameMonth,
}

impl Archive {
    pub fn check_backup(&self, capture: &Capture) -> Result<()> {
        let prefs = self.preferences.as_ref().ok_or(Error::Canceled)?;
        let since = prefs.since.ok_or(Error::Canceled)?;
        let uploaded = capture
            .uploaded_at
            .as_ref()
            .or(capture.date.as_ref())
            .and_then(|date| DateTime::parse_from_rfc3339(date).ok())
            .map(|date| date.timestamp_millis());
        if capture.state.is_some()
            || prefs.kind.is_some_and(|kind| kind != capture.kind)
            || !uploaded.is_some_and(|time| time >= since)
        {
            return Err(Error::Canceled);
        }
        Ok(())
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

fn destination(root: &Path, capture: &Capture, prefs: Option<&Preferences>) -> (PathBuf, String) {
    let title = safe_title(&capture.title_name);
    let date = capture
        .date
        .as_deref()
        .and_then(|d| DateTime::parse_from_rfc3339(d).ok())
        .map(|d| d.with_timezone(&Local));
    let mut dir = root.to_owned();
    let layout = prefs.map(|p| p.folders).unwrap_or_default();
    if matches!(layout, Folders::Game | Folders::GameMonth) {
        dir.push(&title);
    }
    if matches!(layout, Folders::Month | Folders::GameMonth) {
        dir.push(
            date.map(|d| d.format("%Y-%m").to_string())
                .unwrap_or_else(|| "Undated".into()),
        );
    }
    let stamp = date
        .map(|d| d.format("%Y-%m-%d %H.%M.%S").to_string())
        .unwrap_or_else(|| {
            capture
                .content_id
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(8)
                .collect()
        });
    let stem = if prefs.is_some_and(|p| p.date_first) {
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

pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut counter = 2;
    while candidate.symlink_metadata().is_ok() {
        candidate = dir.join(format!("{stem} ({counter}).{ext}"));
        counter += 1;
    }
    candidate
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
    Error::msg(message)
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

pub async fn screenshot(client: &reqwest::Client, capture: &Capture) -> Result<tauri::image::Image<'static>> {
    let mut response = media(client, capture).await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| transfer_error(e, "Screenshot download interrupted."))?
    {
        if bytes.len() + chunk.len() > 64 * 1024 * 1024 {
            return Err(Error::msg("Screenshot too large to copy."));
        }
        bytes.extend_from_slice(&chunk);
    }
    tokio::task::spawn_blocking(move || decode_screenshot(bytes))
        .await
        .map_err(|_| {
            log::write("capture: screenshot worker failed");
            Error::msg("Couldn't prepare the screenshot.")
        })?
}

fn decode_screenshot(bytes: Vec<u8>) -> Result<tauri::image::Image<'static>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| {
            log::write("capture: screenshot decode failed");
            Error::msg("Couldn't decode this screenshot.")
        })?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Ok(tauri::image::Image::new_owned(img.into_raw(), w, h))
}

pub async fn download(
    client: &reqwest::Client,
    capture: &Capture,
    root: &Path,
    prefs: Option<&Preferences>,
    progress: &tauri::ipc::Channel<(u64, Option<u64>)>,
) -> Result<PathBuf> {
    let (dir, stem) = destination(root, capture, prefs);
    let mut response = media(client, capture).await?;
    let total = response.content_length();
    tokio::fs::create_dir_all(&dir).await?;
    let builder = tempfile::Builder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        use std::os::unix::fs::PermissionsExt;
        // Apply the user's umask at creation, before no-clobber publication.
        builder.permissions(std::fs::Permissions::from_mode(0o666));
        builder
    };
    let (file, partial) = builder.tempfile_in(&dir)?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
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
            let _ = progress.send((bytes, total));
            last = Instant::now();
        }
    }
    if bytes == 0 || total.is_some_and(|size| size != bytes) {
        return Err(Error::msg("Incomplete download. Try again."));
    }
    file.flush().await?;
    drop(file);
    let ext = extension(capture, capture.media.as_deref().unwrap_or_default());
    let mut partial = partial;
    loop {
        let target = unique_path(&dir, &stem, &ext);
        match partial.persist_noclobber(&target) {
            Ok(()) => {
                log::write(format!("download complete: bytes={bytes}"));
                return Ok(target);
            }
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => partial = e.path,
            Err(e) => return Err(e.error.into()),
        }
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
        let image = decode_screenshot(png.into_inner()).unwrap();
        assert_eq!((image.width(), image.height()), (2, 1));
        assert_eq!(image.rgba(), pixels);
        assert!(decode_screenshot(vec![1, 2, 3]).is_err());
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
    fn backup_requires_enabled_matching_preferences_and_recent_upload() {
        let mut archive = Archive::default();
        let mut item = capture(CaptureKind::Clip);
        item.uploaded_at = Some("2026-03-15T12:00:00Z".into());
        assert!(archive.check_backup(&item).is_err());
        archive.preferences = Some(Preferences {
            since: None,
            kind: None,
            minutes: 5,
            parallel: 2,
            folders: Folders::Flat,
            date_first: false,
            notify: true,
        });
        assert!(archive.check_backup(&item).is_err());
        archive.preferences.as_mut().unwrap().since = Some(1);
        assert!(archive.check_backup(&item).is_ok());
        item.kind = CaptureKind::Screenshot;
        archive.preferences.as_mut().unwrap().kind = Some(CaptureKind::Clip);
        assert!(archive.check_backup(&item).is_err());
        item.kind = CaptureKind::Clip;
        archive.preferences.as_mut().unwrap().since = Some(i64::MAX);
        assert!(archive.check_backup(&item).is_err());
    }

    #[test]
    fn backup_layout_stays_in_folder_and_uses_local_month() {
        let mut clip = capture(CaptureKind::Clip);
        clip.title_name = "../Halo".into();
        clip.date = Some("2026-03-15T12:00:00Z".into());
        let prefs = Preferences {
            since: None,
            kind: None,
            minutes: 5,
            parallel: 2,
            folders: Folders::GameMonth,
            date_first: true,
            notify: true,
        };
        let (dir, stem) = destination(Path::new("root"), &clip, Some(&prefs));
        assert_eq!(dir, Path::new("root").join("___Halo").join("2026-03"));
        assert!(stem.starts_with("2026-03"));
        assert_eq!(safe_title("CON"), "_CON");
        assert_eq!(safe_title("Command"), "Command");
    }

    #[test]
    fn names_are_safe_and_unique() {
        let clip = capture(CaptureKind::Clip);
        assert_eq!(
            destination(Path::new("."), &clip, None).1,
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
        assert_eq!(unique_path(&dir, "a", "mp4"), dir.join("a (2).mp4"));
    }
}
