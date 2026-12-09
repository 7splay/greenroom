//! Saving captures to disk with readable, unique file names.

use crate::xbox::captures::{Capture, CaptureKind};
use crate::xbox::{log, Error, Result};
use chrono::{DateTime, Local};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio::io::AsyncWriteExt;

const ALLOWED: [&str; 6] = ["mp4", "mov", "jpg", "jpeg", "png", "webp"];

/// "Halo Infinite 2026-05-01 12.00.00.mp4"
pub fn file_stem(capture: &Capture) -> String {
    let title: String = capture
        .title_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let stamp = capture
        .date
        .as_deref()
        .and_then(|d| DateTime::parse_from_rfc3339(d).ok())
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H.%M.%S").to_string())
        .unwrap_or_else(|| capture.content_id.chars().take(8).collect());
    format!("{} {stamp}", title.trim())
}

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
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({counter}).{ext}"));
        counter += 1;
    }
    candidate
}

/// Streams `capture.media` into `dir`. The link is signed and short-lived, so callers refresh it first.
pub async fn download(client: &reqwest::Client, capture: &Capture, dir: &Path) -> Result<PathBuf> {
    let url = capture
        .media
        .as_deref()
        .ok_or_else(|| Error::msg("Xbox returned no download link for this capture."))?;
    let started = Instant::now();
    log::write(format!(
        "download: start kind={} url={} expiry={}",
        capture.kind.endpoint(),
        log::safe_url(url),
        capture.media_expiry.as_deref().unwrap_or("unknown")
    ));
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| Error::msg("Download failed: network error."))?;
    let status = response.status().as_u16();
    if !response.status().is_success() {
        log::write(format!("download: status={status} elapsed={}", log::ms(started)));
        return Err(Error::msg(
            "Download failed (the link may have expired). Refresh and try again.",
        ));
    }
    tokio::fs::create_dir_all(dir).await?;
    let target = unique_path(dir, &file_stem(capture), &extension(capture, url));
    let partial = target.with_extension("part");
    let mut file = tokio::fs::File::create(&partial).await?;
    let mut bytes = 0u64;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                bytes += chunk.len() as u64;
                file.write_all(&chunk).await?;
            }
            Ok(None) => break,
            Err(_) => {
                drop(file);
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(Error::msg("Download was interrupted. Try again."));
            }
        }
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&partial, &target).await?;
    log::write(format!(
        "download: status={status} bytes={bytes} elapsed={} saved ext={}",
        log::ms(started),
        target.extension().and_then(|e| e.to_str()).unwrap_or("-")
    ));
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(kind: CaptureKind) -> Capture {
        Capture {
            id: "x".into(),
            content_id: "abcdef123456".into(),
            kind,
            title_id: None,
            title_name: "Halo: Infinite/Test".into(),
            date: None,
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
    fn names_are_safe_and_unique() {
        let clip = capture(CaptureKind::Clip);
        assert_eq!(file_stem(&clip), "Halo_ Infinite_Test abcdef12");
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
