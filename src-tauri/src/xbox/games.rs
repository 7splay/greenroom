//! Game library (titlehub title history), playtime (userstats) and achievements.

use super::error::{Error, Result};
use super::http::decode;
use super::images::secure_image_url;
use super::log;
use super::service::{ApiCall, XboxService};
use super::xal::{int, lenient, many, parse_date, text};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

/// titlehub wants the Xbox app's client headers.
const TITLEHUB_HEADERS: [(&str, &str); 3] = [
    ("x-xbl-client-name", "XboxApp"),
    ("x-xbl-client-type", "UWA"),
    ("x-xbl-client-version", "39.39.22001.0"),
];

/// Stats-only bodies accept 200+ titles; adding "Hero" groups makes the service reject more than
/// 10 with 400 InvalidRequestError, so failed batches are retried in pieces of this size.
pub const PLAYTIME_BATCH: usize = 100;
pub const PLAYTIME_FALLBACK_BATCH: usize = 10;

#[derive(Deserialize, Debug, Default, Clone)]
pub struct TitleImage {
    #[serde(default, deserialize_with = "text")]
    pub url: Option<String>,
    #[serde(rename = "type", default, deserialize_with = "text")]
    pub kind: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TitleProgress {
    #[serde(default, deserialize_with = "int")]
    pub current_achievements: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    pub total_achievements: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    pub current_gamerscore: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    pub total_gamerscore: Option<i64>,
    #[serde(default, deserialize_with = "lenient")]
    pub progress_percentage: Option<f64>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct GamePassFlag {
    #[serde(default, deserialize_with = "lenient")]
    is_game_pass: Option<bool>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct History {
    #[serde(default, deserialize_with = "text")]
    last_time_played: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RawTitle {
    #[serde(default, deserialize_with = "text")]
    title_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    name: Option<String>,
    #[serde(rename = "type", default, deserialize_with = "text")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "text")]
    display_image: Option<String>,
    #[serde(default, deserialize_with = "text")]
    service_config_id: Option<String>,
    #[serde(default, deserialize_with = "many")]
    devices: Vec<String>,
    #[serde(default, deserialize_with = "many")]
    images: Vec<TitleImage>,
    #[serde(default, deserialize_with = "lenient")]
    game_pass: Option<GamePassFlag>,
    #[serde(default, deserialize_with = "lenient")]
    title_history: Option<History>,
    #[serde(default, deserialize_with = "lenient")]
    achievement: Option<TitleProgress>,
    #[serde(default, deserialize_with = "text")]
    product_id: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
struct TitlePage {
    #[serde(default, deserialize_with = "many")]
    titles: Vec<RawTitle>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AchievementSummary {
    pub current: i64,
    pub total: i64,
    pub current_gamerscore: i64,
    pub total_gamerscore: i64,
}

/// Microsoft Store list price for a market (from Display Catalog `OrderManagementData.Price`).
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StorePrice {
    pub currency_code: String,
    pub list_price: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msrp: Option<f64>,
}

/// What the UI gets for each title.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub title_id: String,
    pub name: String,
    pub is_game: bool,
    pub cover: Option<String>,
    pub square: Option<String>,
    pub hero: Option<String>,
    pub logo: Option<String>,
    pub platforms: Vec<&'static str>,
    pub is_game_pass: Option<bool>,
    pub last_played: Option<String>,
    pub achievements: AchievementSummary,
    pub has_achievements: bool,
    pub progress: f64,
    pub completion: &'static str,
    /// Store product id (bigId) when known up front; used to install without a titlehub detail round-trip.
    pub product_id: Option<String>,
    /// Purchase price in the configured store market (Store search / Game Pass hydrate only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_price: Option<StorePrice>,
    /// Store item category: `"game"`, `"dlc"`, or `"consumable"` (Store search / catalog only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub console_install_bytes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub console_download_bytes: Option<i64>,
}

impl RawTitle {
    fn image(&self, kinds: &[&str]) -> Option<&str> {
        kinds.iter().find_map(|kind| {
            self.images
                .iter()
                .find(|i| i.kind.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(kind)) && i.url.is_some())
                .and_then(|i| i.url.as_deref())
        })
    }

    fn art(&self, kinds: &[&str], width: u32) -> Option<String> {
        secure_image_url(self.image(kinds).or(self.display_image.as_deref()), Some(width))
    }

    pub fn into_game(self) -> Option<Game> {
        let title_id = self.title_id.clone().filter(|t| !t.is_empty())?;
        let progress = self.achievement.clone().unwrap_or_default();
        let summary = AchievementSummary {
            current: progress.current_achievements.unwrap_or(0),
            total: progress.total_achievements.unwrap_or(0),
            current_gamerscore: progress.current_gamerscore.unwrap_or(0),
            total_gamerscore: progress.total_gamerscore.unwrap_or(0),
        };
        let has_achievements = summary.total > 0 || summary.total_gamerscore > 0;
        let ratio = if summary.total_gamerscore > 0 {
            summary.current_gamerscore as f64 / summary.total_gamerscore as f64
        } else if let Some(percent) = progress.progress_percentage {
            percent / 100.0
        } else if summary.total > 0 {
            summary.current as f64 / summary.total as f64
        } else {
            0.0
        }
        .clamp(0.0, 1.0);
        let completion = if !has_achievements {
            "none"
        } else if (summary.total > 0 && summary.current >= summary.total) || ratio >= 0.999 {
            "completed"
        } else if summary.current == 0 && summary.current_gamerscore == 0 {
            "notStarted"
        } else {
            "inProgress"
        };
        let mut platforms: Vec<&'static str> = Vec::new();
        for device in &self.devices {
            let platform = match device.to_lowercase().as_str() {
                "xboxseries" | "scarlett" => Some("Xbox Series"),
                "xboxone" | "durango" => Some("Xbox One"),
                "xbox360" => Some("Xbox 360"),
                "pc" | "win32" | "windows" => Some("PC"),
                "ios" | "android" | "mobile" | "windowsphone" => Some("Mobile"),
                _ => None,
            };
            if let Some(p) = platform.filter(|p| !platforms.contains(p)) {
                platforms.push(p);
            }
        }
        Some(Game {
            name: self
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Unknown title".into()),
            is_game: self
                .kind
                .as_deref()
                .is_none_or(|k| k.eq_ignore_ascii_case("game")),
            // Portrait art first; tiles crop whatever comes back to 2:3.
            cover: self.art(&["Poster", "BrandedKeyArt", "BoxArt"], 480),
            square: self.art(&["BoxArt", "FeaturePromotionalSquareArt", "Tile"], 240),
            hero: self.art(
                &[
                    "SuperHeroArt",
                    "TitledHeroArt",
                    "Hero",
                    "BrandedKeyArt",
                    "Screenshot",
                ],
                1600,
            ),
            logo: secure_image_url(self.image(&["Logo"]), Some(600)),
            platforms,
            is_game_pass: self.game_pass.as_ref().and_then(|g| g.is_game_pass),
            last_played: self
                .title_history
                .as_ref()
                .and_then(|h| h.last_time_played.as_deref())
                .and_then(parse_date)
                .map(|d| d.to_rfc3339()),
            achievements: summary,
            has_achievements,
            progress: ratio,
            completion,
            title_id,
            product_id: self.product_id.filter(|p| super::remote::valid_product_id(p)),
            store_price: None,
            store_kind: None,
            console_install_bytes: None,
            console_download_bytes: None,
        })
    }
}

pub fn parse_titles(body: &[u8]) -> Result<Vec<Game>> {
    let page: TitlePage = decode(body, "titlehub", None)?;
    Ok(unique_games(page.titles))
}

/// The UI keys games by title id, so a repeated title keeps only its first entry.
fn unique_games(titles: Vec<RawTitle>) -> Vec<Game> {
    let mut seen = HashSet::new();
    titles
        .into_iter()
        .filter_map(RawTitle::into_game)
        .filter(|g| seen.insert(g.title_id.clone()))
        .collect()
}

/// 100 per page; caps paging if the service keeps handing out fresh tokens.
const MAX_ACHIEVEMENT_PAGES: usize = 50;

/// Adds one page, skipping repeated ids (the UI keys achievements by id) and giving
/// id-less entries a stable placeholder. Returns how many were new.
fn add_achievements(all: &mut Vec<Achievement>, seen: &mut HashSet<String>, page: Vec<Achievement>) -> usize {
    let before = all.len();
    for mut achievement in page {
        if achievement.id.is_empty() {
            achievement.id = format!("#{}", all.len());
        }
        if seen.insert(achievement.id.clone()) {
            all.push(achievement);
        }
    }
    all.len() - before
}

#[derive(Deserialize, Default)]
struct UserStatsBatch {
    #[serde(default, deserialize_with = "many")]
    statlistscollection: Vec<StatList>,
}
#[derive(Deserialize, Default)]
struct StatList {
    #[serde(default, deserialize_with = "many")]
    stats: Vec<Stat>,
}
#[derive(Deserialize, Default)]
struct Stat {
    #[serde(default, deserialize_with = "text")]
    name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    titleid: Option<String>,
    #[serde(default, deserialize_with = "text")]
    value: Option<String>,
}

/// MinutesPlayed per title id from a userstats batch response.
pub fn parse_minutes(body: &[u8]) -> Result<HashMap<String, i64>> {
    let batch: UserStatsBatch = decode(body, "userstats batch", None)?;
    Ok(batch
        .statlistscollection
        .into_iter()
        .flat_map(|l| l.stats)
        .filter(|s| s.name.as_deref() == Some("MinutesPlayed"))
        .filter_map(|s| Some((s.titleid?, s.value?.trim().parse().ok()?)))
        .collect())
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TitleDetail {
    #[serde(default, deserialize_with = "text")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub short_description: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub developer_name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub publisher_name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub release_date: Option<String>,
    #[serde(default, deserialize_with = "many")]
    pub genres: Vec<String>,
    /// Store product id (bigId) from titlehub's `productId` decoration; used to install on a console.
    #[serde(default, deserialize_with = "text")]
    pub product_id: Option<String>,
}

#[derive(Deserialize, Default)]
struct DetailPage {
    #[serde(default, deserialize_with = "many")]
    titles: Vec<DetailEntry>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct DetailEntry {
    #[serde(default, deserialize_with = "lenient")]
    detail: Option<TitleDetail>,
    #[serde(default, deserialize_with = "text")]
    product_id: Option<String>,
}

/// Title detail plus the Store product id, which titlehub puts on the title, not in `detail`.
pub fn parse_detail(body: &[u8]) -> Result<Option<TitleDetail>> {
    let page: DetailPage = decode(body, "titlehub detail", None)?;
    let Some(entry) = page.titles.into_iter().next() else {
        return Ok(None);
    };
    let product_id = entry.product_id.filter(|p| super::remote::valid_product_id(p));
    Ok(match (entry.detail, product_id) {
        (Some(detail), product_id) => Some(TitleDetail { product_id, ..detail }),
        (None, Some(product_id)) => Some(TitleDetail {
            product_id: Some(product_id),
            ..TitleDetail::default()
        }),
        (None, None) => None,
    })
}

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct RawAchievement {
    #[serde(default, deserialize_with = "text")]
    id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    description: Option<String>,
    #[serde(default, deserialize_with = "text")]
    locked_description: Option<String>,
    #[serde(default, deserialize_with = "text")]
    progress_state: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    is_secret: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    progression: Option<Progression>,
    #[serde(default, deserialize_with = "many")]
    rewards: Vec<Reward>,
    #[serde(default, deserialize_with = "many")]
    media_assets: Vec<TitleImage>,
    #[serde(default, deserialize_with = "lenient")]
    rarity: Option<RawRarity>,
}
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct Progression {
    #[serde(default, deserialize_with = "text")]
    time_unlocked: Option<String>,
    #[serde(default, deserialize_with = "many")]
    requirements: Vec<Requirement>,
}
#[derive(Deserialize, Default, Clone)]
struct Requirement {
    #[serde(default, deserialize_with = "text")]
    current: Option<String>,
    #[serde(default, deserialize_with = "text")]
    target: Option<String>,
}
#[derive(Deserialize, Default, Clone)]
struct Reward {
    #[serde(rename = "type", default, deserialize_with = "text")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "text")]
    value: Option<String>,
}
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct RawRarity {
    #[serde(default, deserialize_with = "text")]
    current_category: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    current_percentage: Option<f64>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AchievementPage {
    #[serde(default, deserialize_with = "many")]
    achievements: Vec<RawAchievement>,
    #[serde(default, deserialize_with = "lenient")]
    paging_info: Option<Paging>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Paging {
    #[serde(default, deserialize_with = "text")]
    continuation_token: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Rarity {
    pub category: Option<String>,
    pub percentage: Option<f64>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Achievement {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub locked_description: Option<String>,
    pub unlocked: bool,
    pub is_secret: bool,
    pub gamerscore: i64,
    pub unlock_date: Option<String>,
    pub icon: Option<String>,
    pub rarity: Option<Rarity>,
    pub progress_current: Option<String>,
    pub progress_target: Option<String>,
}

impl RawAchievement {
    fn into_achievement(self) -> Achievement {
        let unlocked = self
            .progress_state
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("achieved"));
        // Locked achievements report 0001-01-01 as their unlock time.
        let unlock_date = self
            .progression
            .as_ref()
            .and_then(|p| p.time_unlocked.as_deref())
            .and_then(parse_date)
            .filter(|d| unlocked && d.timestamp() > 86_400)
            .map(|d| d.to_rfc3339());
        let icon_asset = self
            .media_assets
            .iter()
            .find(|a| a.kind.as_deref().is_some_and(|k| k.eq_ignore_ascii_case("icon")))
            .or(self.media_assets.first());
        let requirement = self
            .progression
            .as_ref()
            .and_then(|p| p.requirements.first().cloned());
        Achievement {
            id: self.id.unwrap_or_default(),
            name: self.name.unwrap_or_else(|| "Achievement".into()),
            description: self.description.filter(|d| !d.is_empty()),
            locked_description: self.locked_description.filter(|d| !d.is_empty()),
            unlocked,
            is_secret: self.is_secret.unwrap_or(false),
            gamerscore: self
                .rewards
                .iter()
                .find(|r| {
                    r.kind
                        .as_deref()
                        .is_some_and(|k| k.eq_ignore_ascii_case("gamerscore"))
                })
                .and_then(|r| r.value.as_deref()?.parse().ok())
                .unwrap_or(0),
            unlock_date,
            icon: secure_image_url(icon_asset.and_then(|a| a.url.as_deref()), Some(240)),
            rarity: self.rarity.map(|r| Rarity {
                category: r.current_category,
                percentage: r.current_percentage,
            }),
            progress_current: requirement.as_ref().and_then(|r| r.current.clone()),
            progress_target: requirement.and_then(|r| r.target),
        }
    }
}

fn numeric(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())
}

impl XboxService {
    /// Product ids for one Game Pass tier (SIGLS). No Xbox Live auth required.
    pub async fn game_pass_ids(
        &self,
        tier: super::gamepass::GamePassTier,
        market: &str,
    ) -> Result<Vec<String>> {
        super::gamepass::game_pass_ids(self.http(), tier, market).await
    }

    /// Hydrate a page of Game Pass product ids via Display Catalog.
    pub async fn game_pass_products(&self, ids: &[String], market: &str) -> Result<Vec<Game>> {
        super::gamepass::game_pass_products(self.http(), ids, market).await
    }

    /// Microsoft Store name search (any Xbox game, not just owned / Game Pass).
    pub async fn search_store(&self, query: &str, market: &str) -> Result<Vec<Game>> {
        super::gamepass::search_store(self.http(), query, market).await
    }

    pub async fn games(&self) -> Result<Vec<Game>> {
        let data = self
            .api(ApiCall {
                step: "titlehub games",
                method: reqwest::Method::GET,
                version: "2",
                url: &|s| {
                    format!(
                        "https://titlehub.xboxlive.com/users/xuid({})/titles/titlehistory/decoration/achievement,image,scid,gamepass,productId?maxItems=1000",
                        s.xuid
                    )
                },
                body: None,
                extra_headers: &TITLEHUB_HEADERS,
            })
            .await?;
        let page: TitlePage = decode(&data, "titlehub", None)?;
        let devices: BTreeSet<String> = page.titles.iter().flat_map(|t| t.devices.clone()).collect();
        let with_scid = page
            .titles
            .iter()
            .filter(|t| t.service_config_id.is_some())
            .count();
        let flags = page
            .titles
            .iter()
            .filter(|t| t.game_pass.as_ref().and_then(|g| g.is_game_pass).is_some())
            .count();
        let games = unique_games(page.titles);
        log::write(format!(
            "titlehub: titles={} games={} withCover={} withProductId={} withScid={with_scid} gamePassFlag={flags} devices={devices:?}",
            games.len(),
            games.iter().filter(|g| g.is_game).count(),
            games.iter().filter(|g| g.cover.is_some()).count(),
            games.iter().filter(|g| g.product_id.is_some()).count()
        ));
        Ok(games)
    }

    /// MinutesPlayed via userstats batch (contract 2). Titles without the stat are omitted.
    pub async fn minutes_played(&self, title_ids: &[String]) -> Result<HashMap<String, i64>> {
        let ids: Vec<String> = title_ids.iter().filter(|id| numeric(id)).cloned().collect();
        let mut queue: VecDeque<Vec<String>> = ids.chunks(PLAYTIME_BATCH).map(<[String]>::to_vec).collect();
        let mut result = HashMap::new();
        let mut failures = 0;
        let mut index = 0;
        while let Some(chunk) = queue.pop_front() {
            index += 1;
            let body = |s: &super::xal::Session| {
                json!({
                    "arrangebyfield": "xuid",
                    "xuids": [s.xuid],
                    "stats": chunk.iter().map(|id| json!({"name": "MinutesPlayed", "titleId": id})).collect::<Vec<_>>()
                })
            };
            let outcome = self
                .api(ApiCall {
                    step: "userstats batch",
                    method: reqwest::Method::POST,
                    version: "2",
                    url: &|_| "https://userstats.xboxlive.com/batch".into(),
                    body: Some(&body),
                    extra_headers: &[],
                })
                .await
                .and_then(|data| parse_minutes(&data));
            match outcome {
                Ok(found) => {
                    log::write(format!(
                        "userstats: chunk={index} titles={} withMinutes={}",
                        chunk.len(),
                        found.len()
                    ));
                    result.extend(found);
                }
                Err(error @ (Error::SignInRequired(_) | Error::Canceled)) => return Err(error),
                Err(error) => {
                    log::write(format!(
                        "userstats: chunk={index} titles={} FAILED {error}",
                        chunk.len()
                    ));
                    if chunk.len() > PLAYTIME_FALLBACK_BATCH {
                        // One bad title or a lower server limit then only loses a few rows.
                        queue.extend(chunk.chunks(PLAYTIME_FALLBACK_BATCH).map(<[String]>::to_vec));
                    } else {
                        failures += 1;
                    }
                }
            }
        }
        if failures > 0 && result.is_empty() {
            return Err(Error::msg("Playtime unavailable (userstats failed)."));
        }
        Ok(result)
    }

    pub async fn title_detail(&self, title_id: &str) -> Result<Option<TitleDetail>> {
        if !numeric(title_id) {
            return Ok(None);
        }
        let data = self
            .api(ApiCall {
                step: "titlehub detail",
                method: reqwest::Method::GET,
                version: "2",
                url: &|s| {
                    format!("https://titlehub.xboxlive.com/users/xuid({})/titles/titleid({title_id})/decoration/detail,productId", s.xuid)
                },
                body: None,
                extra_headers: &TITLEHUB_HEADERS,
            })
            .await?;
        let detail = parse_detail(&data)?;
        log::write(format!(
            "titlehub detail: present={} productId={} genres={} release={}",
            detail.is_some(),
            detail.as_ref().is_some_and(|d| d.product_id.is_some()),
            detail.as_ref().map(|d| d.genres.len()).unwrap_or(0),
            detail.as_ref().is_some_and(|d| d.release_date.is_some())
        ));
        Ok(detail)
    }

    /// Achievements for one title (contract 4, which adds rarity), following continuation tokens.
    pub async fn achievements(&self, title_id: &str) -> Result<Vec<Achievement>> {
        if !numeric(title_id) {
            return Err(Error::msg("Invalid title ID."));
        }
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let mut ids = HashSet::new();
        let mut continuation: Option<String> = None;
        for _ in 0..MAX_ACHIEVEMENT_PAGES {
            let token = continuation.clone();
            let url = move |s: &super::xal::Session| {
                let mut url = url::Url::parse(&format!(
                    "https://achievements.xboxlive.com/users/xuid({})/achievements",
                    s.xuid
                ))
                .expect("static URL");
                url.query_pairs_mut()
                    .append_pair("titleId", title_id)
                    .append_pair("maxItems", "100");
                if let Some(token) = &token {
                    url.query_pairs_mut().append_pair("continuationToken", token);
                }
                url.to_string()
            };
            let data = self
                .api(ApiCall {
                    step: "achievements v4",
                    method: reqwest::Method::GET,
                    version: "4",
                    url: &url,
                    body: None,
                    extra_headers: &[],
                })
                .await?;
            let page: AchievementPage = decode(&data, "achievements", None)?;
            let added = add_achievements(
                &mut all,
                &mut ids,
                page.achievements
                    .into_iter()
                    .map(RawAchievement::into_achievement)
                    .collect(),
            );
            // A page with nothing new ends paging even if a token comes back.
            match page
                .paging_info
                .and_then(|p| p.continuation_token)
                .filter(|t| !t.is_empty())
            {
                Some(next) if added > 0 && seen.insert(next.clone()) => continuation = Some(next),
                _ => break,
            }
        }
        log::write(format!(
            "achievements: title={title_id} count={} unlocked={} withRarity={} withIcon={}",
            all.len(),
            all.iter().filter(|a| a.unlocked).count(),
            all.iter().filter(|a| a.rarity.is_some()).count(),
            all.iter().filter(|a| a.icon.is_some()).count()
        ));
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLES: &str = r#"{"titles":[
      {"titleId":"1","name":"Halo","type":"Game","productId":"9PP5G1F0C2B6","displayImage":"http://store-images.s-microsoft.com/image/d","serviceConfigId":"scid","devices":["PC","XboxSeries","XboxOne","Win32"],"gamePass":{"isGamePass":true},
       "images":[{"type":"BoxArt","url":"http://store-images.s-microsoft.com/image/box"},{"type":"Poster","url":"http://store-images.s-microsoft.com/image/poster"},{"type":"SuperHeroArt","url":"http://store-images.s-microsoft.com/image/hero"}],
       "titleHistory":{"lastTimePlayed":"2026-11-01T10:00:00.0000000Z"},
       "achievement":{"currentAchievements":10,"totalAchievements":10,"currentGamerscore":1000,"totalGamerscore":1000,"progressPercentage":100}},
      {"titleId":"2","name":"App","type":"App","images":null,"achievement":{"currentAchievements":0,"totalAchievements":0,"currentGamerscore":0,"totalGamerscore":0}},
      {"titleId":3,"name":"Started","devices":["Android"],"images":[{"type":"BoxArt","url":"https://store-images.s-microsoft.com/image/sq"}],"achievement":{"currentAchievements":0,"totalAchievements":5,"currentGamerscore":0,"totalGamerscore":100}},
      {"name":"No id"}
    ]}"#;

    #[test]
    fn titles_decode_with_art_platforms_and_completion() {
        let games = parse_titles(TITLES.as_bytes()).unwrap();
        assert_eq!(games.len(), 3);
        let halo = &games[0];
        assert_eq!(
            halo.cover.as_deref(),
            Some("https://store-images.s-microsoft.com/image/poster?w=480")
        );
        assert_eq!(
            halo.square.as_deref(),
            Some("https://store-images.s-microsoft.com/image/box?w=240")
        );
        assert_eq!(
            halo.hero.as_deref(),
            Some("https://store-images.s-microsoft.com/image/hero?w=1600")
        );
        assert_eq!(halo.platforms, vec!["PC", "Xbox Series", "Xbox One"]);
        assert_eq!(halo.is_game_pass, Some(true));
        assert_eq!(halo.product_id.as_deref(), Some("9PP5G1F0C2B6"));
        assert_eq!(halo.completion, "completed");
        assert!(halo.last_played.is_some());
        assert!(!games[1].is_game);
        assert_eq!(games[1].completion, "none");
        let started = &games[2];
        assert_eq!(started.title_id, "3");
        assert_eq!(started.completion, "notStarted");
        assert_eq!(started.platforms, vec!["Mobile"]);
        // No Poster: falls back to square BoxArt (the tile crops it to 2:3).
        assert_eq!(
            started.cover.as_deref(),
            Some("https://store-images.s-microsoft.com/image/sq?w=480")
        );
    }

    #[test]
    fn repeated_titles_keep_the_first_entry() {
        let body = br#"{"titles":[{"titleId":"7","name":"First"},{"titleId":"8","name":"Other"},{"titleId":7,"name":"Again"}]}"#;
        let games = parse_titles(body).unwrap();
        assert_eq!(
            games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            ["First", "Other"]
        );
    }

    #[test]
    fn achievement_pages_skip_repeats_and_fill_missing_ids() {
        let body = br#"{"achievements":[{"id":"1","name":"A"},{"id":"2","name":"B"},{"name":"No id"},{"name":"No id either"}]}"#;
        let page = |body: &[u8]| -> Vec<Achievement> {
            serde_json::from_slice::<AchievementPage>(body)
                .unwrap()
                .achievements
                .into_iter()
                .map(RawAchievement::into_achievement)
                .collect()
        };
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        assert_eq!(add_achievements(&mut all, &mut seen, page(body)), 4);
        let ids: HashSet<_> = all.iter().map(|a| a.id.clone()).collect();
        assert_eq!(ids.len(), 4);
        let repeat = br#"{"achievements":[{"id":"1","name":"A"},{"id":"2","name":"B"}]}"#;
        assert_eq!(add_achievements(&mut all, &mut seen, page(repeat)), 0);
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn userstats_minutes() {
        let body = br#"{"groups":[],"statlistscollection":[{"arrangebyfield":"xuid","stats":[{"name":"MinutesPlayed","titleid":"1985701699","type":"Integer","value":"2319"},{"name":"MinutesPlayed","titleid":"2091037333","type":"Integer"},{"name":"Other","titleid":"5","value":"1"}]}]}"#;
        let minutes = parse_minutes(body).unwrap();
        assert_eq!(minutes.get("1985701699"), Some(&2319));
        assert_eq!(minutes.len(), 1);
    }

    #[test]
    fn achievements_with_rarity_icon_and_dates() {
        let body = br#"{"achievements":[
          {"id":"1","name":"A","progressState":"Achieved","progression":{"timeUnlocked":"2026-05-01T12:00:00.0000000Z","requirements":[]},"rarity":{"currentCategory":"Rare","currentPercentage":3.2},"mediaAssets":[{"name":"x","type":"Icon","url":"http://images-eds.xboxlive.com/image?url=abc"}],"rewards":[{"type":"Gamerscore","value":"50"}]},
          {"id":"2","name":"B","progressState":"NotStarted","isSecret":true,"progression":{"timeUnlocked":"0001-01-01T00:00:00.0000000Z","requirements":[{"current":"3","target":"10"}]}}
        ],"pagingInfo":{"continuationToken":null}}"#;
        let page: AchievementPage = serde_json::from_slice(body).unwrap();
        let list: Vec<Achievement> = page
            .achievements
            .into_iter()
            .map(RawAchievement::into_achievement)
            .collect();
        assert_eq!(list[0].rarity.as_ref().unwrap().percentage, Some(3.2));
        assert_eq!(
            list[0].icon.as_deref(),
            Some("https://images-eds-ssl.xboxlive.com/image?url=abc")
        );
        assert!(list[0].unlock_date.is_some());
        assert_eq!(list[0].gamerscore, 50);
        assert!(list[1].unlock_date.is_none());
        assert!(list[1].is_secret);
        assert_eq!(list[1].progress_target.as_deref(), Some("10"));
    }

    #[test]
    fn detail_decoding() {
        let body = br#"{"titles":[{"detail":{"description":"D","developerName":"Dev","genres":["Shooter"],"releaseDate":"2021-12-08T00:00:00Z","attributes":[]}}]}"#;
        let page: DetailPage = serde_json::from_slice(body).unwrap();
        let detail = page.titles.into_iter().next().unwrap().detail.unwrap();
        assert_eq!(detail.genres, vec!["Shooter"]);
        assert_eq!(detail.developer_name.as_deref(), Some("Dev"));
    }

    #[test]
    fn detail_carries_product_id() {
        let body = br#"{"titles":[{"titleId":"1","productId":"9NBLGGH4R315","productIds":["9NBLGGH4R315"],"detail":{"description":"D","genres":[]}}]}"#;
        let detail = parse_detail(body).unwrap().unwrap();
        assert_eq!(detail.product_id.as_deref(), Some("9NBLGGH4R315"));
        assert_eq!(detail.description.as_deref(), Some("D"));
        let only_id = parse_detail(br#"{"titles":[{"productId":"9A"}]}"#)
            .unwrap()
            .unwrap();
        assert_eq!(only_id.product_id.as_deref(), Some("9A"));
        let bad = parse_detail(br#"{"titles":[{"productId":"../x","detail":{}}]}"#)
            .unwrap()
            .unwrap();
        assert_eq!(bad.product_id, None);
        assert_eq!(parse_detail(br#"{"titles":[]}"#).unwrap(), None);
    }
}
