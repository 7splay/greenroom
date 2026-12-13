//! Xbox Game Pass catalog and Microsoft Store search via public Display Catalog APIs.
//!
//! Sources (no auth required):
//! - SIGLS lists: `https://catalog.gamepass.com/sigls/v2?id=…&language=…&market=…`
//!   (collection ids from xbox.com Game Pass pages / backlogia `GAMEPASS_PLAN_MAP`)
//! - Product hydrate: `https://displaycatalog.mp.microsoft.com/v7.0/products?bigIds=…`
//! - Store search: `…/v7.0/productFamilies/autosuggest`
//!   (xbox-webapi-python CatalogProvider)

use super::error::{Error, Result};
use super::games::{AchievementSummary, Game};
use super::http::{decode, Http};
use super::images::secure_image_url;
use super::log;
use super::xal::{many, text};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use url::Url;

const SIGLS_URL: &str = "https://catalog.gamepass.com/sigls/v2";
const PRODUCTS_URL: &str = "https://displaycatalog.mp.microsoft.com/v7.0/products";
const AUTOSUGGEST_URL: &str = "https://displaycatalog.mp.microsoft.com/v7.0/productFamilies/autosuggest";
const MARKET: &str = "US";
const LANGUAGE: &str = "en-us";
/// Display Catalog rejects very large bigIds batches; keep batches modest.
const PRODUCT_BATCH: usize = 20;
const SEARCH_TOP: usize = 25;

/// Subscription tier for the Game Pass filter chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePassTier {
    Essential,
    Premium,
    Ultimate,
}

impl GamePassTier {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "essential" => Some(Self::Essential),
            "premium" => Some(Self::Premium),
            "ultimate" => Some(Self::Ultimate),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Essential => "essential",
            Self::Premium => "premium",
            Self::Ultimate => "ultimate",
        }
    }

    /// SIGLS collection ids for this tier.
    /// Essential / Premium / Ultimate plan maps: backlogia `GAMEPASS_PLAN_MAP`.
    /// Ultimate also pulls EA Play + Ubisoft+ console lists (Ultimate add-ons;
    /// pazguille/xbox-games-api list ids).
    fn lists(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Essential => &[("34031711-5a70-4196-bab7-45757dc2294e", "Game Pass Essential")],
            Self::Premium => &[("09a72c0d-c466-426a-9580-b78955d8173a", "Game Pass Premium")],
            Self::Ultimate => &[
                ("97c6c862-d28a-4907-a3d5-c401f2296a53", "Game Pass Ultimate"),
                ("b8900d09-a491-44cc-916e-32b5acae621b", "EA Play"),
                ("aed03b50-b954-4ee4-a426-fe1686b64f85", "Ubisoft+"),
            ],
        }
    }
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct CatalogImage {
    #[serde(default, deserialize_with = "text")]
    image_purpose: Option<String>,
    #[serde(default, deserialize_with = "text")]
    uri: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct LocalizedProperties {
    #[serde(default, deserialize_with = "text")]
    product_title: Option<String>,
    #[serde(default, deserialize_with = "many")]
    images: Vec<CatalogImage>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct AlternateId {
    #[serde(default, deserialize_with = "text")]
    id_type: Option<String>,
    #[serde(default, deserialize_with = "text")]
    value: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct CatalogProduct {
    #[serde(default, deserialize_with = "text")]
    product_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    product_type: Option<String>,
    #[serde(default, deserialize_with = "many")]
    localized_properties: Vec<LocalizedProperties>,
    #[serde(default, deserialize_with = "many")]
    alternate_ids: Vec<AlternateId>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "PascalCase")]
struct CatalogPage {
    #[serde(default, deserialize_with = "many")]
    products: Vec<CatalogProduct>,
}

fn product_ids_from_sigls(body: &Value) -> Vec<String> {
    let Some(items) = body.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(id) = id {
            if seen.insert(id.to_string()) {
                out.push(id.to_string());
            }
        }
    }
    out
}

fn catalog_image<'a>(images: &'a [CatalogImage], kinds: &[&str]) -> Option<&'a str> {
    kinds.iter().find_map(|kind| {
        images
            .iter()
            .find(|i| {
                i.image_purpose
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(kind))
                    && i.uri.as_deref().is_some_and(|u| !u.is_empty())
            })
            .and_then(|i| i.uri.as_deref())
    })
}

fn title_id_from_product(product: &CatalogProduct) -> Option<String> {
    for alt in &product.alternate_ids {
        if alt
            .id_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("XboxTitleId"))
        {
            if let Some(value) = alt.value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                // Keep decimal XboxTitleId so it matches titlehub, userstats, and achievements.
                return Some(value.to_string());
            }
        }
    }
    product
        .product_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn product_to_game(product: CatalogProduct, is_game_pass: Option<bool>) -> Option<Game> {
    let product_id = product.product_id.clone().filter(|s| !s.trim().is_empty())?;
    let kind = product.product_type.as_deref().unwrap_or("Game");
    if kind.eq_ignore_ascii_case("Application")
        || kind.eq_ignore_ascii_case("Movie")
        || kind.eq_ignore_ascii_case("Pass")
    {
        return None;
    }
    let locale = product.localized_properties.first()?;
    let name = locale.product_title.clone().filter(|n| !n.trim().is_empty())?;
    let title_id = title_id_from_product(&product)?;
    let images = &locale.images;
    Some(Game {
        title_id,
        name,
        is_game: true,
        cover: secure_image_url(catalog_image(images, &["Poster", "BoxArt"]), Some(360)),
        square: secure_image_url(
            catalog_image(images, &["BoxArt", "FeaturePromotionalSquareArt", "Tile", "Logo"]),
            Some(160),
        ),
        hero: secure_image_url(
            catalog_image(
                images,
                &[
                    "SuperHeroArt",
                    "TitledHeroArt",
                    "Hero",
                    "BrandedKeyArt",
                    "Screenshot",
                ],
            ),
            Some(1600),
        ),
        logo: secure_image_url(catalog_image(images, &["Logo"]), Some(600)),
        platforms: vec!["Xbox Series", "Xbox One"],
        is_game_pass,
        last_played: None,
        achievements: AchievementSummary::default(),
        has_achievements: false,
        progress: 0.0,
        completion: "none",
        product_id: Some(product_id),
    })
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct SuggestProduct {
    #[serde(default, deserialize_with = "text")]
    product_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    title: Option<String>,
    #[serde(rename = "Type", default, deserialize_with = "text")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "text")]
    icon: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct SuggestFamily {
    #[serde(default, deserialize_with = "many")]
    products: Vec<SuggestProduct>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "PascalCase")]
struct SuggestPage {
    #[serde(default, deserialize_with = "many")]
    results: Vec<SuggestFamily>,
}

fn suggest_to_game(product: SuggestProduct) -> Option<Game> {
    let product_id = product.product_id.filter(|s| !s.trim().is_empty())?;
    let kind = product.kind.as_deref().unwrap_or("Game");
    // Autosuggest includes Games and some bundles; skip obvious non-installables.
    if kind.eq_ignore_ascii_case("Application")
        || kind.eq_ignore_ascii_case("Movie")
        || kind.eq_ignore_ascii_case("Pass")
    {
        return None;
    }
    let name = product.title.filter(|n| !n.trim().is_empty())?;
    let art = secure_image_url(product.icon.as_deref(), Some(160));
    Some(Game {
        // No XboxTitleId in autosuggest; product id is stable for install + UI keys.
        title_id: product_id.clone(),
        name,
        is_game: true,
        cover: art.clone(),
        square: art,
        hero: None,
        logo: None,
        platforms: vec!["Xbox Series", "Xbox One"],
        is_game_pass: None,
        last_played: None,
        achievements: AchievementSummary::default(),
        has_achievements: false,
        progress: 0.0,
        completion: "none",
        product_id: Some(product_id),
    })
}

/// Microsoft Store name search (xbox-webapi-python `CatalogProvider.product_search`).
pub async fn search_store(http: &Http, query: &str) -> Result<Vec<Game>> {
    let needle = query.trim();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    if needle.chars().count() > 100 {
        return Err(Error::msg("Search query is too long."));
    }
    let url = Url::parse_with_params(
        AUTOSUGGEST_URL,
        &[
            ("market", MARKET),
            ("languages", "en-US"),
            ("query", needle),
            ("productFamilyNames", "Games"),
            ("platformDependencyName", "windows.xbox"),
            ("topProducts", &SEARCH_TOP.to_string()),
        ],
    )
    .map_err(|_| Error::msg("Invalid store search URL."))?;
    let response = http
        .send(
            http.request(reqwest::Method::GET, &url, None, None),
            "store search",
        )
        .await?;
    if !response.ok() {
        return Err(Error::msg(format!(
            "Couldn't search the Microsoft Store (HTTP {}).",
            response.status
        )));
    }
    let page: SuggestPage = decode(&response.body, "store search", None)?;
    let mut games = Vec::new();
    let mut seen = HashSet::new();
    for family in page.results {
        for product in family.products {
            if let Some(game) = suggest_to_game(product) {
                if let Some(pid) = game.product_id.clone() {
                    if seen.insert(pid) {
                        games.push(game);
                    }
                }
            }
        }
    }
    log::write(format!(
        "store search: query_len={} games={}",
        needle.chars().count(),
        games.len()
    ));
    Ok(games)
}

async fn fetch_sigls(http: &Http, list_id: &str, label: &str) -> Result<Vec<String>> {
    let url = Url::parse_with_params(
        SIGLS_URL,
        &[("id", list_id), ("language", LANGUAGE), ("market", MARKET)],
    )
    .map_err(|_| Error::msg("Invalid Game Pass catalog URL."))?;
    let response = http
        .send(
            http.request(reqwest::Method::GET, &url, None, None),
            "gamepass sigls",
        )
        .await?;
    if !response.ok() {
        return Err(Error::msg(format!(
            "Couldn't load the {label} Game Pass list (HTTP {}).",
            response.status
        )));
    }
    let body: Value = decode(&response.body, "gamepass sigls", None)?;
    let ids = product_ids_from_sigls(&body);
    log::write(format!("gamepass sigls: list={label} products={}", ids.len()));
    Ok(ids)
}

async fn fetch_products(http: &Http, ids: &[String]) -> Result<Vec<CatalogProduct>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let joined = ids.join(",");
    let url = Url::parse_with_params(
        PRODUCTS_URL,
        &[
            ("bigIds", joined.as_str()),
            ("market", MARKET),
            ("languages", "en-US"),
            ("fieldsTemplate", "details"),
        ],
    )
    .map_err(|_| Error::msg("Invalid Display Catalog URL."))?;
    let response = http
        .send(
            http.request(reqwest::Method::GET, &url, None, None),
            "gamepass products",
        )
        .await?;
    if !response.ok() {
        return Err(Error::msg(format!(
            "Couldn't load Game Pass product details (HTTP {}).",
            response.status
        )));
    }
    let page: CatalogPage = decode(&response.body, "gamepass products", None)?;
    Ok(page.products)
}

/// Product ids for one Game Pass tier (SIGLS only — fast; no Display Catalog).
pub async fn game_pass_ids(http: &Http, tier: GamePassTier) -> Result<Vec<String>> {
    let mut product_ids = Vec::new();
    let mut seen = HashSet::new();
    for (list_id, label) in tier.lists() {
        match fetch_sigls(http, list_id, label).await {
            Ok(ids) => {
                for id in ids {
                    if seen.insert(id.clone()) {
                        product_ids.push(id);
                    }
                }
            }
            Err(error) => {
                log::write(format!("gamepass: list={label} failed: {error}"));
            }
        }
    }
    if product_ids.is_empty() {
        return Err(Error::msg(format!(
            "Couldn't load Game Pass {}. Check your connection and try again.",
            tier.label()
        )));
    }
    log::write(format!(
        "gamepass: tier={} ids={}",
        tier.label(),
        product_ids.len()
    ));
    Ok(product_ids)
}

/// Hydrates a page of store products into `Game` rows (Display Catalog).
/// Callers page this; keep batches modest (`PRODUCT_BATCH`).
pub async fn game_pass_products(http: &Http, ids: &[String]) -> Result<Vec<Game>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > PRODUCT_BATCH * 2 {
        return Err(Error::msg(format!(
            "Request at most {} Game Pass products at a time.",
            PRODUCT_BATCH * 2
        )));
    }

    let mut by_product: BTreeMap<String, Game> = BTreeMap::new();
    for chunk in ids.chunks(PRODUCT_BATCH) {
        let products = fetch_products(http, chunk).await?;
        for product in products {
            if let Some(game) = product_to_game(product, Some(true)) {
                if let Some(pid) = game.product_id.clone() {
                    by_product.entry(pid).or_insert(game);
                }
            }
        }
    }

    // Keep the caller's order so "Show more" pages stay stable.
    let mut games = Vec::with_capacity(by_product.len());
    let mut seen = HashSet::new();
    for id in ids {
        if let Some(game) = by_product.remove(id) {
            if seen.insert(game.product_id.clone().unwrap_or_default()) {
                games.push(game);
            }
        }
    }
    log::write(format!(
        "gamepass products: requested={} games={}",
        ids.len(),
        games.len()
    ));
    Ok(games)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_tiers() {
        assert_eq!(GamePassTier::parse("Essential"), Some(GamePassTier::Essential));
        assert_eq!(GamePassTier::parse("premium"), Some(GamePassTier::Premium));
        assert_eq!(GamePassTier::parse("ULTIMATE"), Some(GamePassTier::Ultimate));
        assert_eq!(GamePassTier::parse("console"), None);
    }

    #[test]
    fn sigls_skips_metadata_and_dedupes() {
        let body = json!([
            {"siglId": "abc", "title": "All Console Games"},
            {"id": "9P8LR42PTRGJ"},
            {"id": "9P8LR42PTRGJ"},
            {"id": "9NGLST31DG26"},
            {"noop": true}
        ]);
        assert_eq!(
            product_ids_from_sigls(&body),
            vec!["9P8LR42PTRGJ".to_string(), "9NGLST31DG26".to_string()]
        );
    }

    #[test]
    fn catalog_product_maps_to_game_with_title_and_product_id() {
        let product: CatalogProduct = serde_json::from_value(json!({
            "ProductId": "9P8LR42PTRGJ",
            "ProductType": "Game",
            "AlternateIds": [
                {"IdType": "XboxTitleId", "Value": "2141212892"}
            ],
            "LocalizedProperties": [{
                "ProductTitle": "33 Immortals",
                "Images": [
                    {"ImagePurpose": "Poster", "Uri": "//store-images.s-microsoft.com/image/poster.png"},
                    {"ImagePurpose": "BoxArt", "Uri": "//store-images.s-microsoft.com/image/box.png"},
                    {"ImagePurpose": "SuperHeroArt", "Uri": "//store-images.s-microsoft.com/image/hero.png"}
                ]
            }]
        }))
        .unwrap();
        let game = product_to_game(product, Some(true)).unwrap();
        assert_eq!(game.name, "33 Immortals");
        assert_eq!(game.product_id.as_deref(), Some("9P8LR42PTRGJ"));
        assert_eq!(game.title_id, "2141212892");
        assert_eq!(game.is_game_pass, Some(true));
        assert!(game.cover.as_deref().unwrap().starts_with("https://"));
        assert!(game.hero.is_some());
    }

    #[test]
    fn application_products_are_skipped() {
        let product: CatalogProduct = serde_json::from_value(json!({
            "ProductId": "9NAPP",
            "ProductType": "Application",
            "LocalizedProperties": [{"ProductTitle": "Spotify"}]
        }))
        .unwrap();
        assert!(product_to_game(product, None).is_none());
    }

    #[test]
    fn autosuggest_maps_games_with_product_id_for_install() {
        // Trimmed real-shaped autosuggest product (Halo Infinite).
        let product: SuggestProduct = serde_json::from_value(json!({
            "ProductId": "9NP1P1WFS0LB",
            "Type": "Game",
            "Title": "Halo Infinite",
            "Icon": "//store-images.s-microsoft.com/image/apps.halo.png"
        }))
        .unwrap();
        let game = suggest_to_game(product).unwrap();
        assert_eq!(game.name, "Halo Infinite");
        assert_eq!(game.product_id.as_deref(), Some("9NP1P1WFS0LB"));
        assert_eq!(game.title_id, "9NP1P1WFS0LB");
        assert!(game.square.as_deref().unwrap().starts_with("https://"));
        assert_eq!(game.is_game_pass, None);
    }
}
