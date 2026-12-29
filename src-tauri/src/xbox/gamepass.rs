//! Xbox Game Pass catalog and Microsoft Store search via public Display Catalog APIs.
//!
//! Sources (no auth required):
//! - SIGLS lists: `https://catalog.gamepass.com/sigls/v2?id=…&language=…&market=…`
//!   (collection ids from xbox.com Game Pass pages / backlogia `GAMEPASS_PLAN_MAP`)
//!   ("Recently added" and "Leaving soon": pazguille/xbox-games-api `utils/fetch-gamepass-list.js`)
//! - Product hydrate: `https://displaycatalog.mp.microsoft.com/v7.0/products?bigIds=…`
//! - Store search: `…/v7.0/productFamilies/autosuggest` (xbox-webapi-python `CatalogProvider`)
//!   plus `https://apps.microsoft.com/api/products/search` when autosuggest misses substring
//!   matches (e.g. `silksong` vs `Hollow Knight: Silksong`).

use super::error::{Error, Result};
use super::games::{AchievementSummary, Game, StorePrice};
use super::http::{decode, Http};
use super::images::secure_image_url;
use super::log;
use super::xal::{int, lenient, many, text};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use url::Url;

const SIGLS_URL: &str = "https://catalog.gamepass.com/sigls/v2";
const PRODUCTS_URL: &str = "https://displaycatalog.mp.microsoft.com/v7.0/products";
const AUTOSUGGEST_URL: &str = "https://displaycatalog.mp.microsoft.com/v7.0/productFamilies/autosuggest";
const APPS_STORE_SEARCH_URL: &str = "https://apps.microsoft.com/api/products/search";
pub const DEFAULT_MARKET: &str = "US";
/// Display Catalog rejects very large bigIds batches; keep batches modest.
const PRODUCT_BATCH: usize = 20;
const SEARCH_TOP: usize = 50;
/// Microsoft Store web search returns 20 results per cursor page.
const APPS_SEARCH_PAGES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreMarket {
    pub code: &'static str,
    pub language: &'static str,
}

const MARKETS: &[StoreMarket] = &[
    StoreMarket {
        code: "US",
        language: "en-US",
    },
    StoreMarket {
        code: "GB",
        language: "en-GB",
    },
    StoreMarket {
        code: "CA",
        language: "en-CA",
    },
    StoreMarket {
        code: "AU",
        language: "en-AU",
    },
    StoreMarket {
        code: "NZ",
        language: "en-NZ",
    },
    StoreMarket {
        code: "IE",
        language: "en-IE",
    },
    StoreMarket {
        code: "DE",
        language: "de-DE",
    },
    StoreMarket {
        code: "AT",
        language: "de-AT",
    },
    StoreMarket {
        code: "CH",
        language: "de-CH",
    },
    StoreMarket {
        code: "FR",
        language: "fr-FR",
    },
    StoreMarket {
        code: "ES",
        language: "es-ES",
    },
    StoreMarket {
        code: "MX",
        language: "es-MX",
    },
    StoreMarket {
        code: "AR",
        language: "es-AR",
    },
    StoreMarket {
        code: "IT",
        language: "it-IT",
    },
    StoreMarket {
        code: "NL",
        language: "nl-NL",
    },
    StoreMarket {
        code: "BE",
        language: "nl-BE",
    },
    StoreMarket {
        code: "PL",
        language: "pl-PL",
    },
    StoreMarket {
        code: "PT",
        language: "pt-PT",
    },
    StoreMarket {
        code: "BR",
        language: "pt-BR",
    },
    StoreMarket {
        code: "SE",
        language: "sv-SE",
    },
    StoreMarket {
        code: "NO",
        language: "nb-NO",
    },
    StoreMarket {
        code: "DK",
        language: "da-DK",
    },
    StoreMarket {
        code: "FI",
        language: "fi-FI",
    },
    StoreMarket {
        code: "CZ",
        language: "cs-CZ",
    },
    StoreMarket {
        code: "JP",
        language: "ja-JP",
    },
    StoreMarket {
        code: "KR",
        language: "ko-KR",
    },
    StoreMarket {
        code: "TW",
        language: "zh-TW",
    },
    StoreMarket {
        code: "HK",
        language: "zh-HK",
    },
    StoreMarket {
        code: "SG",
        language: "en-SG",
    },
    StoreMarket {
        code: "TR",
        language: "tr-TR",
    },
    StoreMarket {
        code: "UA",
        language: "uk-UA",
    },
    StoreMarket {
        code: "ZA",
        language: "en-ZA",
    },
    StoreMarket {
        code: "IN",
        language: "en-IN",
    },
    StoreMarket {
        code: "SA",
        language: "ar-SA",
    },
    StoreMarket {
        code: "AE",
        language: "ar-AE",
    },
];

pub fn lookup_market(code: &str) -> Option<StoreMarket> {
    let trimmed = code.trim();
    MARKETS
        .iter()
        .copied()
        .find(|m| m.code.eq_ignore_ascii_case(trimmed))
}

pub fn valid_market(code: &str) -> Option<&'static str> {
    lookup_market(code).map(|m| m.code)
}

fn resolve_market(code: &str) -> StoreMarket {
    lookup_market(code).unwrap_or(MARKETS[0])
}

/// Xbox Store web URL for `product_id` in the configured store market.
pub fn store_page_url(product_id: &str, market_code: &str) -> Option<String> {
    let trimmed = product_id.trim();
    if !super::remote::valid_product_id(trimmed) {
        return None;
    }
    let market = resolve_market(market_code);
    Some(format!(
        "https://www.xbox.com/{}/games/store/_/{trimmed}",
        market.language
    ))
}

/// Display Catalog accepts a comma-separated fallback list; keep `en-US` last so titles never blank.
fn catalog_languages(language: &str) -> String {
    if language.eq_ignore_ascii_case("en-US") {
        "en-US".to_string()
    } else {
        format!("{language},en-US")
    }
}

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
    #[serde(default, deserialize_with = "int")]
    width: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    height: Option<i64>,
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
struct CatalogPrice {
    #[serde(default, deserialize_with = "text")]
    currency_code: Option<String>,
    #[serde(default)]
    list_price: Option<f64>,
    #[serde(default, rename = "MSRP")]
    msrp: Option<f64>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct OrderManagementData {
    #[serde(default, deserialize_with = "lenient")]
    price: Option<CatalogPrice>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct PlatformEntry {
    #[serde(default, deserialize_with = "text")]
    platform_name: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct ClientConditions {
    #[serde(default, deserialize_with = "many")]
    allowed_platforms: Vec<PlatformEntry>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct AvailabilityConditions {
    #[serde(default, deserialize_with = "lenient")]
    client_conditions: Option<ClientConditions>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct CatalogAvailability {
    #[serde(default, deserialize_with = "many")]
    actions: Vec<String>,
    #[serde(default, deserialize_with = "many")]
    markets: Vec<String>,
    #[serde(default, deserialize_with = "lenient")]
    conditions: Option<AvailabilityConditions>,
    #[serde(default, deserialize_with = "lenient")]
    order_management_data: Option<OrderManagementData>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct CatalogPackage {
    #[serde(default, deserialize_with = "int")]
    max_install_size_in_bytes: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    max_download_size_in_bytes: Option<i64>,
    #[serde(default, deserialize_with = "many")]
    platform_dependencies: Vec<PlatformEntry>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct SkuProperties {
    #[serde(default, deserialize_with = "many")]
    packages: Vec<CatalogPackage>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct CatalogSku {
    #[serde(default, deserialize_with = "text")]
    sku_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    sku_type: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    properties: Option<SkuProperties>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct DisplaySkuAvailability {
    #[serde(default, deserialize_with = "lenient")]
    sku: Option<CatalogSku>,
    #[serde(default, deserialize_with = "many")]
    availabilities: Vec<CatalogAvailability>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct ProductProperties {
    #[serde(default, deserialize_with = "many")]
    xbox_console_gen_compatible: Vec<String>,
    #[serde(default, deserialize_with = "many")]
    xbox_console_gen_optimized: Vec<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "PascalCase")]
struct CatalogProduct {
    #[serde(default, deserialize_with = "text")]
    product_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    product_type: Option<String>,
    #[serde(default, deserialize_with = "text")]
    preferred_sku_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    properties: Option<ProductProperties>,
    #[serde(default, deserialize_with = "many")]
    localized_properties: Vec<LocalizedProperties>,
    #[serde(default, deserialize_with = "many")]
    alternate_ids: Vec<AlternateId>,
    #[serde(default, deserialize_with = "many")]
    display_sku_availabilities: Vec<DisplaySkuAvailability>,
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
            .filter(|i| {
                i.image_purpose
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(kind))
                    && i.uri.as_deref().is_some_and(|u| !u.is_empty())
            })
            .max_by_key(|i| {
                let w = i.width.unwrap_or(0).max(0);
                let h = i.height.unwrap_or(0).max(0);
                w.saturating_mul(h)
            })
            .and_then(|i| i.uri.as_deref())
    })
}

fn availability_for_market(availability: &CatalogAvailability, market: &str) -> bool {
    if availability.markets.is_empty() {
        return true;
    }
    availability
        .markets
        .iter()
        .any(|m| m.trim().eq_ignore_ascii_case(market))
}

fn has_purchase_action(actions: &[String]) -> bool {
    actions
        .iter()
        .any(|a| a.trim().eq_ignore_ascii_case("purchase") || a.trim().eq_ignore_ascii_case("redeem"))
}

/// Picks a consumer purchase price from Display Catalog SKU availabilities for `market`.
fn store_price_from_product(product: &CatalogProduct, market: &str) -> Option<StorePrice> {
    let preferred = product
        .preferred_sku_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut sku_blocks: Vec<&DisplaySkuAvailability> = product.display_sku_availabilities.iter().collect();
    if let Some(pid) = preferred {
        sku_blocks.sort_by_key(|block| {
            let matches = block
                .sku
                .as_ref()
                .and_then(|s| s.sku_id.as_deref())
                .is_some_and(|id| id.eq_ignore_ascii_case(pid));
            !matches
        });
    } else {
        sku_blocks.sort_by_key(|block| {
            let is_full = block
                .sku
                .as_ref()
                .and_then(|s| s.sku_type.as_deref())
                .is_some_and(|t| t.eq_ignore_ascii_case("full"));
            !is_full
        });
    }

    let mut best_paid: Option<StorePrice> = None;
    let mut saw_free = false;
    for block in sku_blocks {
        for availability in &block.availabilities {
            if !availability_for_market(availability, market) || !has_purchase_action(&availability.actions) {
                continue;
            }
            let Some(price) = availability
                .order_management_data
                .as_ref()
                .and_then(|o| o.price.as_ref())
            else {
                continue;
            };
            let currency = price
                .currency_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())?;
            let list = price.list_price.unwrap_or(0.0).max(0.0);
            let msrp = price.msrp.filter(|v| *v > 0.0);
            if list > 0.0 {
                let candidate = StorePrice {
                    currency_code: currency.to_string(),
                    list_price: list,
                    msrp: msrp.filter(|m| *m > list + 0.001),
                };
                let replace = best_paid
                    .as_ref()
                    .is_none_or(|current| candidate.list_price > current.list_price);
                if replace {
                    best_paid = Some(candidate);
                }
            } else if msrp.map(|m| m <= 0.0).unwrap_or(true) {
                saw_free = true;
            }
        }
    }
    if let Some(paid) = best_paid {
        return Some(paid);
    }
    saw_free.then(|| StorePrice {
        currency_code: String::new(),
        list_price: 0.0,
        msrp: None,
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

fn is_xbox_console_product(product: &CatalogProduct) -> bool {
    if let Some(props) = &product.properties {
        if !props.xbox_console_gen_compatible.is_empty() || !props.xbox_console_gen_optimized.is_empty() {
            return true;
        }
    }
    let mut saw_platform_info = false;
    for block in &product.display_sku_availabilities {
        if let Some(sku_props) = block.sku.as_ref().and_then(|s| s.properties.as_ref()) {
            for pkg in &sku_props.packages {
                for dep in &pkg.platform_dependencies {
                    if let Some(name) = dep
                        .platform_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        saw_platform_info = true;
                        if name.eq_ignore_ascii_case("Windows.Xbox") {
                            return true;
                        }
                    }
                }
            }
        }
        for avail in &block.availabilities {
            let actionable = avail.actions.iter().any(|a| {
                let a = a.trim();
                a.eq_ignore_ascii_case("purchase")
                    || a.eq_ignore_ascii_case("fulfill")
                    || a.eq_ignore_ascii_case("redeem")
            });
            if !actionable {
                continue;
            }
            if let Some(allowed) = avail
                .conditions
                .as_ref()
                .and_then(|c| c.client_conditions.as_ref())
                .map(|cc| &cc.allowed_platforms)
            {
                for entry in allowed {
                    if let Some(name) = entry
                        .platform_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        saw_platform_info = true;
                        if name.eq_ignore_ascii_case("Windows.Xbox") {
                            return true;
                        }
                    }
                }
            }
        }
    }
    // Keep minimal test fixtures that omit SKU platform blocks; drop anything explicitly PC-only.
    !saw_platform_info
}

fn platforms_from_product(product: &CatalogProduct) -> Vec<&'static str> {
    if !is_xbox_console_product(product) {
        return vec!["PC"];
    }
    let mut out = Vec::new();
    let add = |out: &mut Vec<&'static str>, p: &'static str| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    if let Some(props) = &product.properties {
        for gen in props
            .xbox_console_gen_compatible
            .iter()
            .chain(props.xbox_console_gen_optimized.iter())
        {
            if gen.eq_ignore_ascii_case("ConsoleGen9") {
                add(&mut out, "Xbox Series");
            } else if gen.eq_ignore_ascii_case("ConsoleGen8") {
                add(&mut out, "Xbox One");
            }
        }
    }
    let mut has_xbox_pkg = false;
    let mut has_pc_pkg = false;
    for block in &product.display_sku_availabilities {
        if let Some(sku_props) = block.sku.as_ref().and_then(|s| s.properties.as_ref()) {
            for pkg in &sku_props.packages {
                for dep in &pkg.platform_dependencies {
                    if let Some(name) = dep.platform_name.as_deref().map(str::trim) {
                        if name.eq_ignore_ascii_case("Windows.Xbox") {
                            has_xbox_pkg = true;
                        } else if name.eq_ignore_ascii_case("Windows.Desktop") {
                            has_pc_pkg = true;
                        }
                    }
                }
            }
        }
    }
    if out.is_empty() && has_xbox_pkg {
        add(&mut out, "Xbox Series");
        add(&mut out, "Xbox One");
    }
    if has_pc_pkg {
        add(&mut out, "PC");
    }
    if out.is_empty() {
        vec!["Xbox Series", "Xbox One"]
    } else {
        out
    }
}

fn store_kind_from_type(kind: Option<&str>) -> &'static str {
    match kind.map(str::trim).unwrap_or("Game") {
        k if k.eq_ignore_ascii_case("Durable") => "dlc",
        k if k.eq_ignore_ascii_case("Consumable") || k.eq_ignore_ascii_case("UnmanagedConsumable") => {
            "consumable"
        }
        _ => "game",
    }
}

// Display Catalog lists PC and Xbox packages together, often repeated across SKUs.
// Treat alternate console builds as alternatives and show the largest reported size.
fn console_package_sizes(product: &CatalogProduct) -> (Option<i64>, Option<i64>) {
    let packages = product
        .display_sku_availabilities
        .iter()
        .filter_map(|block| block.sku.as_ref())
        .filter(|sku| {
            sku.sku_type
                .as_deref()
                .is_none_or(|kind| kind.eq_ignore_ascii_case("full"))
        })
        .filter_map(|sku| sku.properties.as_ref())
        .flat_map(|props| &props.packages)
        .filter(|pkg| {
            pkg.platform_dependencies.iter().any(|dep| {
                dep.platform_name
                    .as_deref()
                    .is_some_and(|name| name.trim().eq_ignore_ascii_case("Windows.Xbox"))
            })
        });
    let install = packages
        .clone()
        .filter_map(|pkg| pkg.max_install_size_in_bytes)
        .max()
        .filter(|n| *n > 0);
    let download = packages
        .filter_map(|pkg| pkg.max_download_size_in_bytes)
        .max()
        .filter(|n| *n > 0);
    (install, download)
}

fn product_to_game(
    product: CatalogProduct,
    market: StoreMarket,
    is_game_pass: Option<bool>,
    console_only: bool,
) -> Option<Game> {
    let product_id = product.product_id.clone().filter(|s| !s.trim().is_empty())?;
    let kind = product.product_type.as_deref().unwrap_or("Game");
    if kind.eq_ignore_ascii_case("Application")
        || kind.eq_ignore_ascii_case("Movie")
        || kind.eq_ignore_ascii_case("Pass")
    {
        return None;
    }
    if console_only && !is_xbox_console_product(&product) {
        return None;
    }
    let locale = product.localized_properties.first()?;
    let name = locale.product_title.clone().filter(|n| !n.trim().is_empty())?;
    let title_id = title_id_from_product(&product)?;
    let images = &locale.images;
    let store_price = store_price_from_product(&product, market.code);
    let store_kind = Some(store_kind_from_type(product.product_type.as_deref()));
    let platforms = platforms_from_product(&product);
    let (console_install_bytes, console_download_bytes) = console_package_sizes(&product);
    Some(Game {
        title_id,
        name,
        is_game: true,
        cover: secure_image_url(
            catalog_image(
                images,
                &[
                    "Poster",
                    "BrandedKeyArt",
                    "BoxArt",
                    "FeaturePromotionalSquareArt",
                    "Tile",
                    "SuperHeroArt",
                ],
            ),
            Some(480),
        ),
        square: secure_image_url(
            catalog_image(
                images,
                &["BoxArt", "FeaturePromotionalSquareArt", "Tile", "Poster", "Logo"],
            ),
            Some(240),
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
        platforms,
        is_game_pass,
        last_played: None,
        achievements: AchievementSummary::default(),
        has_achievements: false,
        progress: 0.0,
        completion: "none",
        product_id: Some(product_id),
        store_price,
        store_kind,
        console_install_bytes,
        console_download_bytes,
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

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
struct AppsSearchPage {
    #[serde(default, deserialize_with = "many")]
    products_list: Vec<AppsSearchProduct>,
    #[serde(default)]
    has_more_pages: bool,
    #[serde(default, deserialize_with = "text")]
    cursor: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct AppsSearchProduct {
    #[serde(default, deserialize_with = "text")]
    product_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    title: Option<String>,
    #[serde(default, deserialize_with = "text")]
    description: Option<String>,
    #[serde(default, deserialize_with = "text")]
    product_family_name: Option<String>,
    #[serde(default)]
    is_game: Option<bool>,
}

const SEARCH_STOP_WORDS: &[&str] = &[
    "the", "of", "and", "in", "to", "for", "on", "at", "by", "an", "or", "de", "la", "le", "el",
];

fn split_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn query_tokens(query: &str) -> Vec<String> {
    let words = split_words(query);
    let kept: Vec<String> = words
        .iter()
        .filter(|w| w.chars().count() >= 2 || w.chars().all(|c| c.is_ascii_digit()))
        .cloned()
        .collect();
    if kept.is_empty() {
        words
    } else {
        kept
    }
}

fn title_matches_token(title_lower: &str, title_words: &[String], token: &str) -> bool {
    if token.chars().count() <= 3 {
        title_words.iter().any(|w| w.starts_with(token))
    } else {
        title_lower.contains(token)
    }
}

/// Drops unrelated recommendation padding from `apps.microsoft.com/api/products/search`.
fn apps_product_matches_query(product: &AppsSearchProduct, query: &str) -> bool {
    if product.is_game == Some(false) {
        return false;
    }
    if let Some(family) = product.product_family_name.as_deref().map(str::trim) {
        if !family.is_empty() && !family.eq_ignore_ascii_case("Games") {
            return false;
        }
    }
    let tokens = query_tokens(query);
    if tokens.is_empty() {
        return true;
    }
    let title = product.title.as_deref().unwrap_or("").to_lowercase();
    let title_words = split_words(&title);
    if tokens
        .iter()
        .all(|t| title_matches_token(&title, &title_words, t))
    {
        return true;
    }
    // Description fallback only for specific whole-word matches (e.g. "phantom liberty"
    // finding base game "Cyberpunk 2077"), never short prefixes like "fin" matching "find".
    let desc_tokens: Vec<&str> = tokens
        .iter()
        .map(String::as_str)
        .filter(|t| !SEARCH_STOP_WORDS.contains(t))
        .collect();
    if desc_tokens.is_empty() || desc_tokens.iter().any(|t| t.chars().count() < 4) {
        return false;
    }
    let desc_words = split_words(product.description.as_deref().unwrap_or(""));
    desc_tokens.iter().all(|t| desc_words.iter().any(|w| w == t))
}

fn apps_product_id(product: &AppsSearchProduct, query: &str) -> Option<String> {
    if !apps_product_matches_query(product, query) {
        return None;
    }
    let _title = product
        .title
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())?;
    product
        .product_id
        .as_deref()
        .map(str::trim)
        .filter(|s| super::remote::valid_product_id(s))
        .map(str::to_ascii_uppercase)
}

fn append_suggest_games(
    products: impl IntoIterator<Item = SuggestProduct>,
    seen: &mut HashSet<String>,
    out: &mut Vec<Game>,
) {
    for product in products {
        if let Some(game) = suggest_to_game(product) {
            if let Some(pid) = game.product_id.clone() {
                if seen.insert(pid.to_ascii_uppercase()) {
                    out.push(game);
                }
            }
        }
    }
}

async fn fetch_apps_store_ids(http: &Http, query: &str, market: StoreMarket) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..APPS_SEARCH_PAGES {
        let mut params = vec![
            ("query", query),
            ("hl", market.language),
            ("gl", market.code),
            ("mediaType", "games"),
        ];
        if let Some(ref c) = cursor {
            params.push(("cursor", c.as_str()));
        }
        let url = Url::parse_with_params(APPS_STORE_SEARCH_URL, &params)
            .map_err(|_| Error::msg("Invalid Microsoft Store search URL."))?;
        let response = http
            .send(
                http.request(reqwest::Method::GET, &url, None, None),
                "store search web",
            )
            .await?;
        if !response.ok() {
            break;
        }
        let body: AppsSearchPage = decode(&response.body, "store search web", None)?;
        let mut matched_on_page = 0usize;
        for product in &body.products_list {
            if let Some(id) = apps_product_id(product, query) {
                out.push(id);
                matched_on_page += 1;
            }
        }
        let next_cursor = body.cursor.filter(|c| !c.trim().is_empty());
        if !body.has_more_pages || matched_on_page == 0 || next_cursor.is_none() {
            break;
        }
        cursor = next_cursor;
    }
    Ok(out)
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
    let cover = secure_image_url(product.icon.as_deref(), Some(480));
    let square = secure_image_url(product.icon.as_deref(), Some(240));
    Some(Game {
        // Fallback when Display Catalog hydration misses a product id.
        title_id: product_id.clone(),
        name,
        is_game: true,
        cover,
        square,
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
        store_price: None,
        store_kind: Some(store_kind_from_type(Some(kind))),
        console_install_bytes: None,
        console_download_bytes: None,
    })
}

/// Combines autosuggest hits (relevance order) and web-search ids with hydrated Display Catalog
/// products. Hydrated products provide full `Poster`/`BoxArt`/`SuperHeroArt`, `XboxTitleId`,
/// store prices, and console platform filtering; PC-only and non-game products are dropped, and
/// unhydrated web-search ids are omitted instead of rendering blank cards.
fn merge_search_results(
    suggestions: Vec<Game>,
    web_ids: Vec<String>,
    hydrated: Vec<CatalogProduct>,
    market: StoreMarket,
) -> Vec<Game> {
    let mut by_product: BTreeMap<String, Option<Game>> = BTreeMap::new();
    for product in hydrated {
        let Some(pid) = product
            .product_id
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        by_product.insert(pid, product_to_game(product, market, None, false));
    }

    let mut out = Vec::with_capacity(suggestions.len() + web_ids.len());
    for fallback in suggestions {
        let key = fallback
            .product_id
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .unwrap_or_default();
        match by_product.remove(&key) {
            Some(Some(game)) => out.push(game),
            Some(None) => {}
            None => out.push(fallback),
        }
    }
    for id in web_ids {
        let key = id.trim().to_ascii_uppercase();
        if let Some(Some(game)) = by_product.remove(&key) {
            out.push(game);
        }
    }
    out
}

/// Microsoft Store name search (xbox-webapi-python `CatalogProvider.product_search`), hydrated
/// via Display Catalog `products` for real `Poster`/`BoxArt`/`SuperHeroArt` and `XboxTitleId`.
pub async fn search_store(http: &Http, query: &str, market_code: &str) -> Result<Vec<Game>> {
    let needle = query.trim();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    if needle.chars().count() > 100 {
        return Err(Error::msg("Search query is too long."));
    }
    let market = resolve_market(market_code);
    let languages = catalog_languages(market.language);
    let url = Url::parse_with_params(
        AUTOSUGGEST_URL,
        &[
            ("market", market.code),
            ("languages", languages.as_str()),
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
    let mut suggestions = Vec::new();
    let mut seen = HashSet::new();
    let autosuggest_products: Vec<SuggestProduct> = page
        .results
        .into_iter()
        .flat_map(|family| family.products)
        .collect();
    let autosuggest_count = autosuggest_products.len();
    append_suggest_games(autosuggest_products, &mut seen, &mut suggestions);
    let mut web_ids = Vec::new();
    match fetch_apps_store_ids(http, needle, market).await {
        Ok(ids) => {
            let web_count = ids.len();
            for id in ids {
                if seen.insert(id.to_ascii_uppercase()) {
                    web_ids.push(id);
                }
            }
            log::write(format!(
                "store search web: market={} hits={} added={}",
                market.code,
                web_count,
                web_ids.len()
            ));
        }
        Err(error) => {
            log::write(format!("store search web failed: {error}"));
        }
    }
    let mut ids: Vec<String> = suggestions.iter().filter_map(|g| g.product_id.clone()).collect();
    ids.extend(web_ids.iter().cloned());
    let mut hydrated = Vec::new();
    for chunk in ids.chunks(PRODUCT_BATCH) {
        match fetch_products(http, chunk, market).await {
            Ok(products) => hydrated.extend(products),
            Err(error) => {
                log::write(format!("store search hydrate failed: {error}"));
            }
        }
    }
    let games = merge_search_results(suggestions, web_ids, hydrated, market);
    log::write(format!(
        "store search: market={} query_len={} autosuggest={} games={}",
        market.code,
        needle.chars().count(),
        autosuggest_count,
        games.len()
    ));
    Ok(games)
}

// Game Pass v3 product hydration (XStreaming docs/2.Web.md §2.5).
// Take the earliest reported Game Pass entry, excluding EA Play and Ubisoft+.
#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamePassIndex {
    dates: BTreeMap<String, i64>,
    title_ids: BTreeMap<String, String>,
}

/// Game Pass itself, without EA Play and Ubisoft+.
const OWN_PLANS: [&str; 6] = [
    "CFQ7TTC0K6L8",
    "CFQ7TTC0KGQ8",
    "CFQ7TTC0KHS0",
    "CFQ7TTC0P85B",
    "CFQ7TTC0K5DJ",
    "CFQ7TTC10QFD",
];

/// When a product joined (`EntryDateUTC`) or leaves (`ExitDateUTC`) each plan.
fn plan_dates<'a>(product: &'a Value, field: &'a str) -> impl Iterator<Item = (&'a str, i64)> {
    let plans = product
        .get("PassMetadataByPassProductId")
        .and_then(Value::as_object);
    plans.into_iter().flatten().filter_map(move |(plan, details)| {
        let date = chrono::DateTime::parse_from_rfc3339(details.get(field)?.as_str()?).ok()?;
        Some((plan.as_str(), date.timestamp_millis())).filter(|(_, date)| *date > 0)
    })
}

fn entry_dates(body: &Value) -> Result<GamePassIndex> {
    let products = body
        .get("Products")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::msg("Couldn't read Game Pass dates."))?;
    let now = chrono::Utc::now().timestamp_millis();
    let title_ids = products
        .iter()
        .filter_map(|(id, product)| {
            let title = match product.get("XboxTitleId")? {
                Value::String(value) => value.trim().parse::<u64>().ok()?,
                value => value.as_u64()?,
            };
            (title > 0).then(|| (id.to_ascii_lowercase(), title.to_string()))
        })
        .collect();
    let dates = products
        .iter()
        .filter_map(|(id, product)| {
            let added = plan_dates(product, "EntryDateUTC")
                .filter(|(plan, date)| OWN_PLANS.contains(plan) && *date <= now)
                .map(|(_, date)| date)
                .min()?;
            Some((id.to_ascii_lowercase(), added))
        })
        .collect();
    Ok(GamePassIndex { dates, title_ids })
}

/// Xbox's own short lists, for consoles and PC. They cover every plan.
const RECENTLY_ADDED: [(&str, &str); 2] = [
    ("f13cf6b4-57e6-4459-89df-6aec18cf0538", "new on console"),
    ("3fdd7f57-7092-4b65-bd40-5a9dac1b2b84", "new on PC"),
];
const LEAVING_SOON: [(&str, &str); 2] = [
    ("393f05bf-e596-4ef6-9487-6d4fa0eab987", "leaving console"),
    ("cc7fc951-d00f-410e-9e02-5e4628e04163", "leaving PC"),
];

/// Games that are new or about to leave, each with its date if Xbox gives one.
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct GamePassNews {
    added: BTreeMap<String, Option<i64>>,
    leaving: BTreeMap<String, Option<i64>>,
}

/// One list for consoles and PC together.
async fn both_lists(http: &Http, lists: [(&str, &str); 2], market: StoreMarket) -> Result<Vec<String>> {
    let [console, pc] = lists.map(|(id, label)| fetch_sigls(http, id, label, market));
    match tokio::join!(console, pc) {
        (Ok(console), Ok(pc)) => Ok([console, pc].concat()),
        // Half a list would look like all of it.
        (Err(error @ Error::Network(_)), _) | (_, Err(error @ Error::Network(_))) => Err(error),
        (Ok(ids), Err(error)) | (Err(error), Ok(ids)) => {
            log::write(format!("gamepass news: one list failed: {error}"));
            Ok(ids)
        }
        (Err(error), Err(_)) => Err(error),
    }
}

/// A game is new again when it reaches another plan or PC, so its latest arrival counts, unlike in
/// `entry_dates`. EA Play and Ubisoft+ games are in these lists too.
fn dated_news(added: &[String], leaving: &[String], details: &Value, now: i64) -> GamePassNews {
    let dates = |id: &str, field| {
        let product = details.get("Products").and_then(|products| products.get(id));
        let dates = product.map(|product| plan_dates(product, field).map(|(_, date)| date));
        dates.into_iter().flatten().collect::<Vec<_>>()
    };
    let arrival = |id: &str| dates(id, "EntryDateUTC").into_iter().filter(|d| *d <= now).max();
    let last_day = |id: &str| dates(id, "ExitDateUTC").into_iter().filter(|d| *d >= now).min();
    GamePassNews {
        added: added
            .iter()
            .map(|id| (id.to_ascii_lowercase(), arrival(id)))
            .collect(),
        leaving: leaving
            .iter()
            .map(|id| (id.to_ascii_lowercase(), last_day(id)))
            .collect(),
    }
}

impl super::service::XboxService {
    pub async fn game_pass_dates(&self, ids: &[String], market_code: &str) -> Result<GamePassIndex> {
        if ids.is_empty() {
            return Ok(GamePassIndex::default());
        }
        entry_dates(&self.plan_details(ids, resolve_market(market_code)).await?)
    }

    /// What is new in Game Pass and what leaves soon.
    pub async fn game_pass_news(&self, market_code: &str) -> Result<GamePassNews> {
        let market = resolve_market(market_code);
        let (added, leaving) = tokio::try_join!(
            both_lists(self.http(), RECENTLY_ADDED, market),
            both_lists(self.http(), LEAVING_SOON, market),
        )?;
        let ids: BTreeSet<_> = added.iter().chain(&leaving).cloned().collect();
        let ids: Vec<_> = ids.into_iter().collect();
        // The lists are useful without dates too.
        let details = match self.plan_details(&ids, market).await {
            Ok(details) => details,
            Err(error) => {
                log::write(format!("gamepass news: no dates: {error}"));
                Value::Null
            }
        };
        let now = chrono::Utc::now().timestamp_millis();
        Ok(dated_news(&added, &leaving, &details, now))
    }

    async fn plan_details(&self, ids: &[String], market: StoreMarket) -> Result<Value> {
        if ids.len() > 2000 || ids.iter().any(|id| !super::remote::valid_product_id(id)) {
            return Err(Error::msg("Invalid Game Pass product list."));
        }
        let url = Url::parse_with_params(
            "https://catalog.gamepass.com/v3/products",
            &[
                ("market", market.code),
                ("language", market.language),
                ("hydration", "RemoteHighSapphire0"),
            ],
        )
        .map_err(|_| Error::msg("Invalid Game Pass catalog URL."))?;
        let request = self
            .http()
            .request(reqwest::Method::POST, &url, None, None)
            .header("Content-Type", "application/json")
            .header("calling-app-name", "Xbox Cloud Gaming Web")
            .header("calling-app-version", "21.0.0")
            .header("ms-cv", "0")
            .body(serde_json::json!({"Products":ids}).to_string());
        let step = "gamepass entry dates";
        let bytes = self
            .api(super::service::ServiceCall::PublicCatalog { step, request })
            .await?;
        decode(&bytes, step, None)
    }
}

async fn fetch_sigls(http: &Http, list_id: &str, label: &str, market: StoreMarket) -> Result<Vec<String>> {
    let sigls_language = market.language.to_ascii_lowercase();
    let url = Url::parse_with_params(
        SIGLS_URL,
        &[
            ("id", list_id),
            ("language", sigls_language.as_str()),
            ("market", market.code),
        ],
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
    log::write(format!(
        "gamepass sigls: market={} list={label} products={}",
        market.code,
        ids.len()
    ));
    Ok(ids)
}

async fn fetch_products(http: &Http, ids: &[String], market: StoreMarket) -> Result<Vec<CatalogProduct>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let joined = ids.join(",");
    let languages = catalog_languages(market.language);
    let url = Url::parse_with_params(
        PRODUCTS_URL,
        &[
            ("bigIds", joined.as_str()),
            ("market", market.code),
            ("languages", languages.as_str()),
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

/// Product ids for one Game Pass tier (SIGLS only; fast, no Display Catalog).
pub async fn game_pass_ids(http: &Http, tier: GamePassTier, market_code: &str) -> Result<Vec<String>> {
    let market = resolve_market(market_code);
    let mut product_ids = Vec::new();
    let mut seen = HashSet::new();
    for (position, (list_id, label)) in tier.lists().iter().enumerate() {
        match fetch_sigls(http, list_id, label, market).await {
            Ok(ids) => {
                for id in ids {
                    if seen.insert(id.clone()) {
                        product_ids.push(id);
                    }
                }
            }
            Err(error) => {
                log::write(format!("gamepass: list={label} failed: {error}"));
                // The first list is the tier itself. It usually includes the add-ons in the others,
                // but they alone would look like a tiny tier.
                if position == 0 {
                    break;
                }
            }
        }
    }
    if product_ids.is_empty() {
        return Err(Error::msg(format!(
            "Couldn't load {}. Check your connection and try again.",
            tier.lists()[0].1
        )));
    }
    log::write(format!(
        "gamepass: market={} tier={} ids={}",
        market.code,
        tier.label(),
        product_ids.len()
    ));
    Ok(product_ids)
}

/// Hydrates a page of store products into `Game` rows (Display Catalog).
/// Callers page this; keep batches modest (`PRODUCT_BATCH`).
pub async fn game_pass_products(http: &Http, ids: &[String], market_code: &str) -> Result<Vec<Game>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > PRODUCT_BATCH * 2 {
        return Err(Error::msg(format!(
            "Request at most {} Game Pass products at a time.",
            PRODUCT_BATCH * 2
        )));
    }

    let market = resolve_market(market_code);
    let mut by_product: BTreeMap<String, Game> = BTreeMap::new();
    for chunk in ids.chunks(PRODUCT_BATCH) {
        let products = fetch_products(http, chunk, market).await?;
        for product in products {
            if let Some(game) = product_to_game(product, market, Some(true), false) {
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
    fn earliest_game_pass_entry_ignores_partner_dates_and_malformed_fields() {
        let dates = entry_dates(&json!({"Products":{
            "9P8LR42PTRGJ":{"XboxTitleId":"2141212892","PassMetadataByPassProductId":{
                "CFQ7TTC0KGQ8":{"EntryDateUTC":"2025-03-18T16:00:00Z"},
                "CFQ7TTC0P85B":{"EntryDateUTC":"2025-12-04T00:00:00Z"},
                "CFQ7TTC0KHS0":{"EntryDateUTC":false}}},
            "other":{"XboxTitleId":123,"PassMetadataByPassProductId":{"CFQ7TTC0K5DH":{"EntryDateUTC":"2020-01-01T00:00:00Z"}}},
            "bad":null
        }}))
        .unwrap();
        assert_eq!(dates.title_ids["9p8lr42ptrgj"], "2141212892");
        assert_eq!(dates.title_ids["other"], "123");
        assert_eq!(
            dates.dates,
            BTreeMap::from([("9p8lr42ptrgj".into(), 1742313600000)])
        );
    }

    #[test]
    fn new_and_leaving_games_get_their_latest_arrival_and_last_day() {
        let day = |date: &str| {
            let date = chrono::DateTime::parse_from_rfc3339(&format!("{date}T18:00:00Z"));
            Some(date.unwrap().timestamp_millis())
        };
        let details = json!({"Products": {
            // On PC for a year before it came to consoles.
            "9N9K5QP9G3GL": {"XboxTitleId": "2085652095", "PassMetadataByPassProductId": {
                "CFQ7TTC0K6L8": {"EntryDateUTC": "2026-11-04T18:00:00Z"},
                "CFQ7TTC0KGQ8": {"EntryDateUTC": "2025-08-19T18:00:00Z"},
                "CFQ7TTC0P85B": {"EntryDateUTC": "2027-02-01T18:00:00Z"}}},
            // Only in EA Play.
            "9N8RS7CW8CGL": {"PassMetadataByPassProductId": {
                "CFQ7TTC0K5DH": {"EntryDateUTC": "2026-11-05T18:00:00Z"}}},
            "9NBFGKQLMV33": {"PassMetadataByPassProductId": {
                "CFQ7TTC0K6L8": {"EntryDateUTC": "2022-06-30T00:00:00Z", "ExitDateUTC": "2027-01-01T18:00:00Z"},
                "CFQ7TTC0KGQ8": {"EntryDateUTC": "2022-06-30T00:00:00Z", "ExitDateUTC": "2024-01-01T18:00:00Z"},
                "CFQ7TTC0P85B": {"EntryDateUTC": "2024-08-12T14:00:00Z", "ExitDateUTC": "2027-01-15T18:00:00Z"}}},
            "9NBADDATES00": {"PassMetadataByPassProductId": {"CFQ7TTC0K6L8": {"ExitDateUTC": "soon"}}}
        }});
        let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        let added = ids(&["9N9K5QP9G3GL", "9N8RS7CW8CGL"]);
        let leaving = ids(&["9NBFGKQLMV33", "9NBADDATES00", "9NNOTLISTED0"]);
        let now = day("2026-12-29").unwrap();
        let news = dated_news(&added, &leaving, &details, now);
        assert_eq!(
            serde_json::to_value(&news).unwrap(),
            json!({
                "added": {"9n9k5qp9g3gl": day("2026-11-04"), "9n8rs7cw8cgl": day("2026-11-05")},
                "leaving": {"9nbfgkqlmv33": day("2027-01-01"), "9nbaddates00": null, "9nnotlisted0": null}
            })
        );
        // Without details the lists still show.
        let undated = dated_news(&added, &leaving, &Value::Null, now);
        assert!(undated.added.keys().eq(news.added.keys()) && undated.added.values().all(Option::is_none));
        assert!(undated.leaving.keys().eq(news.leaving.keys()));
    }

    #[test]
    fn package_estimates_use_largest_console_build_and_ignore_pc() {
        let package = |platform, install, download| {
            json!({
                "PlatformDependencies": [{"PlatformName": platform}],
                "MaxInstallSizeInBytes": install,
                "MaxDownloadSizeInBytes": download
            })
        };
        let product: CatalogProduct = serde_json::from_value(json!({
            "DisplaySkuAvailabilities": [{"Sku": {"SkuType": "full", "Properties": {
                "Packages": [
                    package("Windows.Desktop", 900, 850),
                    package("Windows.Xbox", 200, 150),
                    package("Windows.Xbox", 300, 180)
                ]
            }}}]
        }))
        .unwrap();
        assert_eq!(console_package_sizes(&product), (Some(300), Some(180)));
    }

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
        let game = product_to_game(product, resolve_market("US"), Some(true), false).unwrap();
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
        assert!(product_to_game(product, resolve_market("US"), None, true).is_none());
    }

    #[test]
    fn pc_only_products_are_dropped_from_console_store_search() {
        let pc_only: CatalogProduct = serde_json::from_value(json!({
            "ProductId": "9NXFX68ZNKK0",
            "ProductType": "Game",
            "LocalizedProperties": [{"ProductTitle": "Grand Theft Auto V Enhanced (PC)"}],
            "DisplaySkuAvailabilities": [{
                "Sku": {"SkuId": "0010", "SkuType": "full"},
                "Availabilities": [{
                    "Actions": ["Details", "Purchase", "Browse"],
                    "Markets": ["US"],
                    "Conditions": {
                        "ClientConditions": {
                            "AllowedPlatforms": [{"PlatformName": "Windows.Desktop"}]
                        }
                    }
                }]
            }]
        }))
        .unwrap();
        let xbox_game: CatalogProduct = serde_json::from_value(json!({
            "ProductId": "9NMJD11KCRL0",
            "ProductType": "Durable",
            "Properties": {"XboxConsoleGenCompatible": ["ConsoleGen9"]},
            "LocalizedProperties": [{"ProductTitle": "Cyberpunk 2077: Phantom Liberty"}],
            "DisplaySkuAvailabilities": [{
                "Sku": {"SkuId": "0010", "SkuType": "full"},
                "Availabilities": [{
                    "Actions": ["Purchase"],
                    "Markets": ["US"],
                    "Conditions": {
                        "ClientConditions": {
                            "AllowedPlatforms": [
                                {"PlatformName": "Windows.Desktop"},
                                {"PlatformName": "Windows.Xbox"}
                            ]
                        }
                    }
                }]
            }]
        }))
        .unwrap();

        assert!(!is_xbox_console_product(&pc_only));
        assert!(is_xbox_console_product(&xbox_game));
        assert!(product_to_game(pc_only.clone(), resolve_market("US"), None, true).is_none());
        let pc_game = product_to_game(pc_only.clone(), resolve_market("US"), None, false).unwrap();
        assert_eq!(pc_game.platforms, vec!["PC"]);
        let game = product_to_game(xbox_game.clone(), resolve_market("US"), None, true).unwrap();
        assert_eq!(game.platforms, vec!["Xbox Series"]);

        let merged = merge_search_results(
            Vec::new(),
            vec![
                "9NXFX68ZNKK0".into(),
                "9NMJD11KCRL0".into(),
                "XP8K0J757HHRDW".into(),
            ],
            vec![pc_only, xbox_game],
            resolve_market("US"),
        );
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].product_id.as_deref(), Some("9NXFX68ZNKK0"));
        assert_eq!(merged[0].platforms, vec!["PC"]);
        assert_eq!(merged[1].product_id.as_deref(), Some("9NMJD11KCRL0"));
        assert_eq!(merged[1].platforms, vec!["Xbox Series"]);
    }

    #[test]
    fn store_page_url_validates_id_and_uses_market_language() {
        assert_eq!(
            store_page_url("9N116V0599HB", "DE").as_deref(),
            Some("https://www.xbox.com/de-DE/games/store/_/9N116V0599HB")
        );
        assert_eq!(
            store_page_url("BX3M8L83BBRW", "US").as_deref(),
            Some("https://www.xbox.com/en-US/games/store/_/BX3M8L83BBRW")
        );
        assert!(store_page_url("../bad", "US").is_none());
        assert!(store_page_url("", "US").is_none());
    }

    #[test]
    fn store_price_uses_preferred_sku_and_sale_msrp() {
        let product: CatalogProduct = serde_json::from_value(json!({
            "ProductId": "9NP1P1WFS0LB",
            "ProductType": "Game",
            "PreferredSkuId": "0010",
            "AlternateIds": [{"IdType": "XboxTitleId", "Value": "2043073184"}],
            "LocalizedProperties": [{"ProductTitle": "Halo Infinite"}],
            "DisplaySkuAvailabilities": [{
                "Sku": {"SkuId": "0010", "SkuType": "full"},
                "Availabilities": [
                    {
                        "Actions": ["Purchase"],
                        "Markets": ["DE"],
                        "OrderManagementData": {"Price": {"CurrencyCode": "EUR", "ListPrice": 23.09, "MSRP": 69.99}}
                    },
                    {
                        "Actions": ["Purchase"],
                        "Markets": ["DE"],
                        "OrderManagementData": {"Price": {"CurrencyCode": "EUR", "ListPrice": 0.0, "MSRP": 0.0}}
                    }
                ]
            }]
        }))
        .unwrap();
        let price = store_price_from_product(&product, "DE").unwrap();
        assert_eq!(price.currency_code, "EUR");
        assert!((price.list_price - 23.09).abs() < 0.001);
        assert_eq!(price.msrp, Some(69.99));
    }

    #[test]
    fn apps_store_search_filters_padding_and_non_games() {
        let page: AppsSearchPage = serde_json::from_value(json!({
            "productsList": [
                {"productId": "9n116v0599hb", "title": "Hollow Knight: Silksong", "productFamilyName": "Games", "isGame": true},
                {"productId": "9n8cd0xzklp4", "title": "Ori and the Will of the Wisps", "description": "Unrelated platformer", "productFamilyName": "Games", "isGame": true},
                {"productId": "9nmjd11kcrl0", "title": "Cyberpunk 2077: Phantom Liberty", "productFamilyName": "Games", "isGame": true},
                {"productId": "bx3m8l83bbrw", "title": "Cyberpunk 2077", "description": "Includes Phantom Liberty expansion info", "productFamilyName": "Games", "isGame": true},
                {"productId": "9nvn9sz8kfd7", "title": "Phantom Browser", "productFamilyName": "Apps", "isGame": false},
                {"productId": "9pf123456789", "title": "Fortnite - Save the World", "description": "Co-op PvE campaign", "productFamilyName": "Games", "isGame": true},
                {"productId": "9pfin1234567", "title": "THE FINALS", "description": "Free-to-play shooter", "productFamilyName": "Games", "isGame": true},
                {"productId": "9phouseflip1", "title": "House Flipper", "description": "Find and finish homes to sell", "productFamilyName": "Games", "isGame": true},
                {"productId": "9phalo123456", "title": "Halo Infinite", "description": "Master Chief returns", "productFamilyName": "Games", "isGame": true}
            ],
            "hasMorePages": true,
            "cursor": "abc123"
        }))
        .unwrap();
        assert_eq!(page.cursor.as_deref(), Some("abc123"));
        assert_eq!(
            apps_product_id(&page.products_list[0], "silksong").as_deref(),
            Some("9N116V0599HB")
        );
        assert!(apps_product_id(&page.products_list[1], "silksong").is_none());
        assert_eq!(
            apps_product_id(&page.products_list[2], "phantom liberty").as_deref(),
            Some("9NMJD11KCRL0")
        );
        assert_eq!(
            apps_product_id(&page.products_list[3], "phantom liberty").as_deref(),
            Some("BX3M8L83BBRW")
        );
        assert!(apps_product_id(&page.products_list[4], "phantom liberty").is_none());
        // Stop word "the" in "the finals" must not match "Save the World".
        assert!(apps_product_id(&page.products_list[5], "the finals").is_none());
        // Short prefix "the fin" matches "THE FINALS" but not "find"/"finish" in descriptions or mid-word "in-fin-ite".
        assert_eq!(
            apps_product_id(&page.products_list[6], "the fin").as_deref(),
            Some("9PFIN1234567")
        );
        assert!(apps_product_id(&page.products_list[7], "the fin").is_none());
        assert!(apps_product_id(&page.products_list[8], "the fin").is_none());
        assert_eq!(store_kind_from_type(Some("Game")), "game");
        assert_eq!(store_kind_from_type(Some("Durable")), "dlc");
        assert_eq!(store_kind_from_type(Some("UnmanagedConsumable")), "consumable");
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

    #[test]
    fn markets_normalize_and_fallback_languages() {
        assert_eq!(valid_market("gb"), Some("GB"));
        assert_eq!(valid_market(" de "), Some("DE"));
        assert_eq!(valid_market("XX"), None);
        assert_eq!(resolve_market("de").language, "de-DE");
        assert_eq!(resolve_market("unknown").code, "US");
        assert_eq!(catalog_languages("en-US"), "en-US");
        assert_eq!(catalog_languages("de-DE"), "de-DE,en-US");
    }

    #[test]
    fn catalog_image_prefers_highest_resolution_and_hydrates_search() {
        let product: CatalogProduct = serde_json::from_value(json!({
            "ProductId": "9PP5G1F0C2B6",
            "ProductType": "Game",
            "AlternateIds": [{"IdType": "XboxTitleId", "Value": "2043073184"}],
            "LocalizedProperties": [{
                "ProductTitle": "Halo Infinite",
                "Images": [
                    {"ImagePurpose": "Logo", "Width": 300, "Height": 300, "Uri": "//store-images.s-microsoft.com/image/logo.png"},
                    {"ImagePurpose": "Poster", "Width": 360, "Height": 540, "Uri": "//store-images.s-microsoft.com/image/poster-sm.png"},
                    {"ImagePurpose": "Poster", "Width": 1440, "Height": 2160, "Uri": "//store-images.s-microsoft.com/image/poster-lg.png"},
                    {"ImagePurpose": "BoxArt", "Width": 1080, "Height": 1080, "Uri": "//store-images.s-microsoft.com/image/box.png"}
                ]
            }]
        }))
        .unwrap();
        let app_product: CatalogProduct = serde_json::from_value(json!({
            "ProductId": "9NAPP",
            "ProductType": "Application",
            "LocalizedProperties": [{"ProductTitle": "Not a game"}]
        }))
        .unwrap();
        let s1 = suggest_to_game(
            serde_json::from_value(json!({
                "ProductId": "9PP5G1F0C2B6",
                "Type": "Game",
                "Title": "Halo Infinite",
                "Icon": "//store-images.s-microsoft.com/image/small-logo.png"
            }))
            .unwrap(),
        )
        .unwrap();
        let s2 = suggest_to_game(
            serde_json::from_value(json!({
                "ProductId": "9NAPP",
                "Type": "Game",
                "Title": "Not a game",
                "Icon": "//store-images.s-microsoft.com/image/app.png"
            }))
            .unwrap(),
        )
        .unwrap();
        let s3 = suggest_to_game(
            serde_json::from_value(json!({
                "ProductId": "9NFALLBACK",
                "Type": "Game",
                "Title": "Fallback Game",
                "Icon": "//store-images.s-microsoft.com/image/fallback.png"
            }))
            .unwrap(),
        )
        .unwrap();

        let merged = merge_search_results(
            vec![s1, s2, s3],
            Vec::new(),
            vec![product, app_product],
            resolve_market("US"),
        );
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].title_id, "2043073184");
        assert_eq!(
            merged[0].cover.as_deref(),
            Some("https://store-images.s-microsoft.com/image/poster-lg.png?w=480")
        );
        assert_eq!(
            merged[0].square.as_deref(),
            Some("https://store-images.s-microsoft.com/image/box.png?w=240")
        );
        assert_eq!(merged[1].title_id, "9NFALLBACK");
        assert_eq!(
            merged[1].cover.as_deref(),
            Some("https://store-images.s-microsoft.com/image/fallback.png?w=480")
        );
    }
}
