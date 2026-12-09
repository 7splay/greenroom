//! Clips and screenshots uploaded to Xbox cloud storage (mediahub search, contract 3).

use super::error::Result;
use super::http::decode;
use super::log;
use super::service::{ApiCall, XboxService};
use super::xal::{int, many, parse_date, text};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureKind {
    Clip,
    Screenshot,
}

impl CaptureKind {
    pub const ALL: [CaptureKind; 2] = [CaptureKind::Clip, CaptureKind::Screenshot];
    pub fn endpoint(self) -> &'static str {
        match self {
            CaptureKind::Clip => "gameclips",
            CaptureKind::Screenshot => "screenshots",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            CaptureKind::Clip => "Clips",
            CaptureKind::Screenshot => "Screenshots",
        }
    }
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Locator {
    #[serde(default, deserialize_with = "text")]
    pub locator_type: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub uri: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub expiration: Option<String>,
}

impl Locator {
    fn kind(&self) -> String {
        self.locator_type.clone().unwrap_or_default().to_lowercase()
    }
    fn https(&self) -> Option<&str> {
        self.uri
            .as_deref()
            .filter(|u| u.to_ascii_lowercase().starts_with("https://"))
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RawCapture {
    pub content_id: String,
    #[serde(default, deserialize_with = "text")]
    pub title_name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub title_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub upload_date: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub capture_date: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub date_uploaded: Option<String>,
    #[serde(default, deserialize_with = "int")]
    pub duration_in_seconds: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    pub resolution_width: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    pub resolution_height: Option<i64>,
    #[serde(default, deserialize_with = "many")]
    pub content_locators: Vec<Locator>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct CapturePage {
    /// Items without a contentId are skipped rather than failing the page.
    #[serde(default, deserialize_with = "many")]
    pub values: Vec<RawCapture>,
    #[serde(default, deserialize_with = "text")]
    pub continuation_token: Option<String>,
}

/// What the UI gets for each capture.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Capture {
    pub id: String,
    pub content_id: String,
    pub kind: CaptureKind,
    pub title_id: Option<String>,
    pub title_name: String,
    pub date: Option<String>,
    pub duration_seconds: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub thumbnail: Option<String>,
    pub media: Option<String>,
    pub media_expiry: Option<String>,
}

impl RawCapture {
    fn locator(&self, kind: &str) -> Option<&Locator> {
        self.content_locators
            .iter()
            .find(|l| l.kind() == kind && l.https().is_some())
    }

    /// SDR "Download" first (plays everywhere), HDR or other originals as fallbacks.
    fn media_locator(&self) -> Option<&Locator> {
        let usable = || {
            self.content_locators
                .iter()
                .filter(|l| !l.kind().contains("thumbnail") && l.https().is_some())
        };
        self.locator("download")
            .or_else(|| {
                usable()
                    .find(|l| ["source", "original", "gameclip", "screenshot"].contains(&l.kind().as_str()))
            })
            .or_else(|| usable().next())
    }

    pub fn into_capture(self, kind: CaptureKind) -> Capture {
        let media = self.media_locator().cloned();
        let thumbnail = self
            .locator("thumbnail_large")
            .or_else(|| self.locator("thumbnail_small"))
            .or_else(|| {
                self.content_locators
                    .iter()
                    .find(|l| l.kind().contains("thumbnail") && l.https().is_some())
            })
            .and_then(|l| l.https().map(str::to_string))
            .or_else(|| {
                (kind == CaptureKind::Screenshot)
                    .then(|| media.as_ref().and_then(|m| m.https().map(str::to_string)))
                    .flatten()
            });
        let date = [&self.capture_date, &self.upload_date, &self.date_uploaded]
            .into_iter()
            .flatten()
            .find_map(|d| parse_date(d))
            .map(|d| d.to_rfc3339());
        Capture {
            id: format!("{}:{}", kind.endpoint(), self.content_id),
            content_id: self.content_id,
            kind,
            title_id: self.title_id,
            title_name: self
                .title_name
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Unknown game".into()),
            date,
            duration_seconds: self.duration_in_seconds.filter(|_| kind == CaptureKind::Clip),
            width: self.resolution_width,
            height: self.resolution_height,
            thumbnail,
            media: media.as_ref().and_then(|m| m.https().map(str::to_string)),
            media_expiry: media
                .and_then(|m| m.expiration)
                .as_deref()
                .and_then(parse_date)
                .map(|d| d.to_rfc3339()),
        }
    }
}

impl XboxService {
    /// All captures of one kind, following continuation tokens (or skip offsets) until exhausted.
    pub async fn captures(&self, kind: CaptureKind) -> Result<Vec<Capture>> {
        let mut all: Vec<Capture> = Vec::new();
        let mut seen = HashSet::new();
        let mut skip = 0usize;
        let mut continuation: Option<String> = None;
        let url = format!("https://mediahub.xboxlive.com/{}/search", kind.endpoint());
        let step = format!("captures {}", kind.endpoint());
        for _ in 0..100 {
            let token = continuation.clone();
            let offset = skip;
            let body = move |s: &super::xal::Session| {
                let mut body =
                    json!({"max": 100, "skip": offset, "query": format!("OwnerXuid eq {}", s.xuid)});
                if let Some(token) = &token {
                    body["continuationToken"] = json!(token);
                }
                body
            };
            let data = self
                .api(ApiCall {
                    step: &step,
                    method: reqwest::Method::POST,
                    version: "3",
                    url: &|_| url.clone(),
                    body: Some(&body),
                    extra_headers: &[],
                })
                .await?;
            let page: CapturePage = decode(&data, &format!("mediahub {} search", kind.endpoint()), None)?;
            let count = page.values.len();
            let fresh: Vec<Capture> = page
                .values
                .into_iter()
                .filter(|c| seen.insert(c.content_id.clone()))
                .map(|c| c.into_capture(kind))
                .collect();
            let added = fresh.len();
            all.extend(fresh);
            log::write(format!(
                "captures {}: page items={count} new={added} continuation={} total={}",
                kind.endpoint(),
                match page.continuation_token.as_deref() {
                    None => "none",
                    Some("") => "empty",
                    Some(_) => "yes",
                },
                all.len()
            ));
            if added == 0 {
                break;
            }
            if let Some(next) = page.continuation_token.filter(|t| !t.is_empty()) {
                continuation = Some(next);
                continue;
            }
            if count < 100 {
                break;
            }
            skip += count;
        }
        all.sort_by(|a, b| b.date.cmp(&a.date));
        Ok(all)
    }
}

impl Capture {
    /// Signed media links expire; treat links within a minute of expiry as expired.
    pub fn media_expired(&self) -> bool {
        self.media_expiry
            .as_deref()
            .and_then(parse_date)
            .is_some_and(|e| e <= chrono::Utc::now() + chrono::Duration::seconds(60))
    }
}

impl XboxService {
    /// Same capture with a fresh media link when the current one has expired.
    pub async fn fresh_capture(&self, capture: &Capture) -> Result<Capture> {
        if !capture.media_expired() && capture.media.is_some() {
            return Ok(capture.clone());
        }
        log::write(format!(
            "media link expired for {}; refetching list",
            capture.kind.endpoint()
        ));
        self.captures(capture.kind)
            .await?
            .into_iter()
            .find(|c| c.id == capture.id)
            .ok_or_else(|| super::Error::msg("This capture is no longer in Xbox cloud storage."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locator_preference_and_continuation() {
        let json = r#"{"values":[{"contentId":"c1","localId":"l1","titleName":"Game","titleId":1985701699,"durationInSeconds":75,"captureDate":"2026-05-01T10:00:00.0000000Z","contentLocators":[{"locatorType":"Thumbnail_Small","uri":"https://example.invalid/s.jpg"},{"locatorType":"Thumbnail_Large","uri":"https://example.invalid/l.jpg"},{"locatorType":"Download_HDR","uri":"https://example.invalid/hdr.mp4"},{"locatorType":"Download","uri":"https://example.invalid/sdr.mp4","expiration":"2099-01-01T00:00:00Z"}]},{"contentId":"c2","contentLocators":[]},{"noContentId":true}],"continuationToken":"next"}"#;
        let page: CapturePage = serde_json::from_str(json).unwrap();
        assert_eq!(page.continuation_token.as_deref(), Some("next"));
        assert_eq!(page.values.len(), 2);
        let mut values = page.values.into_iter();
        let clip = values.next().unwrap().into_capture(CaptureKind::Clip);
        assert_eq!(clip.id, "gameclips:c1");
        assert_eq!(clip.title_id.as_deref(), Some("1985701699"));
        assert_eq!(clip.thumbnail.as_deref(), Some("https://example.invalid/l.jpg"));
        assert_eq!(clip.media.as_deref(), Some("https://example.invalid/sdr.mp4"));
        assert_eq!(clip.duration_seconds, Some(75));
        assert!(clip.media_expiry.is_some());
        assert!(clip.date.unwrap().starts_with("2026-05-01T10:00:00"));
        assert_eq!(
            values.next().unwrap().into_capture(CaptureKind::Clip).title_name,
            "Unknown game"
        );
    }

    #[test]
    fn screenshot_falls_back_to_media_for_thumbnail_and_rejects_http() {
        let json = r#"{"contentId":"s","contentLocators":[{"locatorType":"Download","uri":"https://example.invalid/full.png"},{"locatorType":"Thumbnail_Large","uri":"http://example.invalid/t.png"}]}"#;
        let raw: RawCapture = serde_json::from_str(json).unwrap();
        let shot = raw.into_capture(CaptureKind::Screenshot);
        assert_eq!(
            shot.thumbnail.as_deref(),
            Some("https://example.invalid/full.png")
        );
        assert_eq!(shot.duration_seconds, None);
    }
}
