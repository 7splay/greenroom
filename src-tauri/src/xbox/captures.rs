//! Clips and screenshots uploaded to Xbox cloud storage.
//!
//! Listing: `POST mediahub.xboxlive.com/{gameclips|screenshots}/search`, contract 3
//! (xbox-webapi-python `MediahubProvider`).
//! Deleting: `DELETE mediahub.xboxlive.com/{gameclips|screenshots}/{contentId}`, contract 2, as
//! sent by the Xbox app (documented in den.dev, "Hidden Xbox APIs: Backing Up Media Captures").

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
    #[serde(default, deserialize_with = "text")]
    pub content_state: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub enforcement_state: Option<String>,
    #[serde(default, deserialize_with = "int")]
    pub view_count: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    pub like_count: Option<i64>,
    #[serde(default, deserialize_with = "text")]
    pub upload_device_type: Option<String>,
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
    pub uploaded_at: Option<String>,
    pub duration_seconds: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub thumbnail: Option<String>,
    pub media: Option<String>,
    pub media_expiry: Option<String>,
    /// Upload state when it isn't the normal "Published" (for example still processing).
    #[serde(default)]
    pub state: Option<String>,
    /// True when Xbox enforcement has restricted the capture.
    #[serde(default)]
    pub restricted: bool,
    #[serde(default)]
    pub views: Option<i64>,
    #[serde(default)]
    pub likes: Option<i64>,
    /// Console family that uploaded it, e.g. "Xbox Series X|S".
    #[serde(default)]
    pub device: Option<String>,
}

/// Friendly names for mediahub `uploadDeviceType` values.
pub fn device_name(kind: Option<&str>) -> Option<String> {
    let name = match kind? {
        "Scarlett" => "Xbox Series X|S",
        "Durango" | "XboxOne" => "Xbox One",
        "WindowsOneCore" | "Windows" | "PC" => "Windows PC",
        "" => return None,
        other => other,
    };
    Some(name.to_string())
}

/// Where to continue a listing: a continuation token, or a skip offset when the service
/// doesn't hand one out.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PageCursor {
    pub continuation: Option<String>,
    pub skip: usize,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CaptureChunk {
    pub items: Vec<Capture>,
    /// None when there is nothing more to load.
    pub next: Option<PageCursor>,
}

pub const PAGE_SIZE: usize = 100;

/// mediahub search body for one page of the user's own captures.
pub fn search_body(xuid: &str, cursor: &PageCursor) -> serde_json::Value {
    let mut body = json!({"max": PAGE_SIZE, "skip": cursor.skip, "query": format!("OwnerXuid eq {xuid}")});
    if let Some(token) = cursor.continuation.as_deref().filter(|t| !t.is_empty()) {
        body["continuationToken"] = json!(token);
    }
    body
}

/// Cursor for the next page. An empty page ends paging even if mediahub still
/// returns a continuation token (it does that after the last real screenshot page).
pub fn next_cursor(cursor: &PageCursor, count: usize, token: Option<String>) -> Option<PageCursor> {
    if count == 0 {
        return None;
    }
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        Some(PageCursor {
            continuation: Some(token),
            skip: cursor.skip + count,
        })
    } else if count >= PAGE_SIZE {
        Some(PageCursor {
            continuation: None,
            skip: cursor.skip + count,
        })
    } else {
        None
    }
}

/// Content ids are GUIDs; anything else is refused so it can't alter the request path.
fn valid_content_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// URL and body of the mediahub delete call. The Xbox app also sends this small JSON body.
pub fn delete_request(kind: CaptureKind, content_id: &str) -> Result<(String, serde_json::Value)> {
    if !valid_content_id(content_id) {
        return Err(super::Error::msg("This capture can't be deleted (invalid id)."));
    }
    Ok((
        format!("https://mediahub.xboxlive.com/{}/{content_id}", kind.endpoint()),
        json!({"headers": {"Accept": "application/json", "X-XBL-Contract-Version": "2"}}),
    ))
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
            uploaded_at: [&self.upload_date, &self.date_uploaded]
                .into_iter()
                .flatten()
                .find_map(|s| parse_date(s))
                .map(|d| d.to_rfc3339()),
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
            state: self
                .content_state
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("published")),
            restricted: self
                .enforcement_state
                .as_deref()
                .is_some_and(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none")),
            views: self.view_count,
            likes: self.like_count,
            device: device_name(self.upload_device_type.as_deref()),
        }
    }
}

impl XboxService {
    /// One page of captures of one kind.
    pub async fn capture_page(
        &self,
        session: u64,
        kind: CaptureKind,
        cursor: &PageCursor,
    ) -> Result<CaptureChunk> {
        let url = format!("https://mediahub.xboxlive.com/{}/search", kind.endpoint());
        let step = format!("captures {}", kind.endpoint());
        let body = |s: &super::xal::Session| search_body(&s.xuid, cursor);
        let call = ApiCall {
            step: &step,
            method: reqwest::Method::POST,
            version: "3",
            url: &|_| url.clone(),
            body: Some(&body),
            extra_headers: &[],
        };
        let data = self.api_in(session, call).await?;
        let page: CapturePage = decode(&data, &format!("mediahub {} search", kind.endpoint()), None)?;
        let count = page.values.len();
        let token = page.continuation_token.filter(|t| !t.is_empty());
        let next = next_cursor(cursor, count, token.clone());
        log::write(format!(
            "captures {}: page skip={} items={count} continuation={} next={}",
            kind.endpoint(),
            cursor.skip,
            if token.is_some() { "yes" } else { "none" },
            if next.is_some() { "yes" } else { "end" },
        ));
        let items: Vec<_> = page.values.into_iter().map(|c| c.into_capture(kind)).collect();
        self.remember_captures(session, &items).await?;
        Ok(CaptureChunk { items, next })
    }

    /// All captures of one kind, following pages until exhausted.
    pub async fn captures(&self, kind: CaptureKind) -> Result<Vec<Capture>> {
        let mut all: Vec<Capture> = Vec::new();
        let mut seen = HashSet::new();
        let mut cursor = PageCursor::default();
        let session = self.capture_session().await?;
        for _ in 0..100 {
            let chunk = self.capture_page(session, kind, &cursor).await?;
            let before = all.len();
            all.extend(chunk.items.into_iter().filter(|c| seen.insert(c.id.clone())));
            match chunk.next {
                Some(next) if all.len() > before => cursor = next,
                _ => break,
            }
        }
        all.sort_by(|a, b| b.date.cmp(&a.date));
        Ok(all)
    }

    /// Permanently deletes a clip or screenshot of this session's account from Xbox cloud storage.
    pub async fn delete_capture(&self, session: u64, capture: &Capture) -> Result<()> {
        let (url, payload) = delete_request(capture.kind, &capture.content_id)?;
        let body = move |_: &super::xal::Session| payload.clone();
        let step = format!("delete {}", capture.kind.endpoint());
        let call = ApiCall {
            step: &step,
            method: reqwest::Method::DELETE,
            version: "2",
            url: &|_| url.clone(),
            body: Some(&body),
            extra_headers: &[],
        };
        self.api_in(session, call).await?;
        log::write(format!("deleted one {}", capture.kind.endpoint()));
        self.forget_capture(&capture.id).await;
        Ok(())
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
        // A renderer may identify a capture, but only Xbox supplies its URL and metadata.
        if let Some(item) = self.cached_capture(&capture.id).await {
            if item.kind == capture.kind && !item.media_expired() && item.media.is_some() {
                return Ok(item);
            }
        }
        self.captures(capture.kind)
            .await?
            .into_iter()
            .find(|c| c.id == capture.id)
            .ok_or_else(|| super::Error::Gone("This capture is no longer in Xbox cloud storage.".into()))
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
    fn search_body_pages_with_token_or_skip() {
        let first = search_body("2535", &PageCursor::default());
        assert_eq!(first["query"], "OwnerXuid eq 2535");
        assert_eq!(first["max"], 100);
        assert_eq!(first["skip"], 0);
        assert!(first.get("continuationToken").is_none());
        let next = search_body(
            "2535",
            &PageCursor {
                continuation: Some("abc".into()),
                skip: 100,
            },
        );
        assert_eq!(next["continuationToken"], "abc");
        assert_eq!(next["skip"], 100);
    }

    #[test]
    fn empty_page_ends_paging_even_with_token() {
        let cursor = PageCursor {
            continuation: Some("stale".into()),
            skip: 181,
        };
        assert_eq!(next_cursor(&cursor, 0, Some("still-here".into())), None);
        assert_eq!(
            next_cursor(&cursor, 81, Some("more".into())),
            Some(PageCursor {
                continuation: Some("more".into()),
                skip: 262,
            })
        );
        assert_eq!(
            next_cursor(&PageCursor::default(), PAGE_SIZE, None),
            Some(PageCursor {
                continuation: None,
                skip: PAGE_SIZE,
            })
        );
        assert_eq!(next_cursor(&PageCursor::default(), 44, None), None);
    }

    #[test]
    fn delete_request_targets_mediahub_and_rejects_bad_ids() {
        let (url, body) = delete_request(CaptureKind::Clip, "0f1e2d3c-aaaa-bbbb-cccc-1234567890ab").unwrap();
        assert_eq!(
            url,
            "https://mediahub.xboxlive.com/gameclips/0f1e2d3c-aaaa-bbbb-cccc-1234567890ab"
        );
        assert_eq!(body["headers"]["X-XBL-Contract-Version"], "2");
        let (url, _) = delete_request(CaptureKind::Screenshot, "ABCDEF12").unwrap();
        assert_eq!(url, "https://mediahub.xboxlive.com/screenshots/ABCDEF12");
        assert!(delete_request(CaptureKind::Clip, "../search").is_err());
        assert!(delete_request(CaptureKind::Clip, "").is_err());
        assert!(delete_request(CaptureKind::Clip, "abc?x=1").is_err());
    }

    #[test]
    fn upload_state_views_and_device() {
        let json = r#"{"contentId":"c","contentState":"Published","enforcementState":"None","viewCount":3,"likeCount":"1","uploadDeviceType":"Scarlett","contentLocators":[]}"#;
        let clip = serde_json::from_str::<RawCapture>(json)
            .unwrap()
            .into_capture(CaptureKind::Clip);
        assert_eq!(clip.state, None);
        assert!(!clip.restricted);
        assert_eq!(clip.views, Some(3));
        assert_eq!(clip.likes, Some(1));
        assert_eq!(clip.device.as_deref(), Some("Xbox Series X|S"));
        let json = r#"{"contentId":"c","contentState":"PendingUpload","enforcementState":"Restricted"}"#;
        let clip = serde_json::from_str::<RawCapture>(json)
            .unwrap()
            .into_capture(CaptureKind::Clip);
        assert_eq!(clip.state.as_deref(), Some("PendingUpload"));
        assert!(clip.restricted);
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
