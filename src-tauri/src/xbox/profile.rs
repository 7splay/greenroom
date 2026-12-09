//! Signed-in user's gamertag, gamerscore and gamerpic (profile settings, contract 3).

use super::error::Result;
use super::http::decode;
use super::images::secure_image_url;
use super::log;
use super::service::{ApiCall, XboxService};
use super::xal::{many, text};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub gamertag: Option<String>,
    pub gamerscore: Option<i64>,
    pub gamerpic: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ProfileResponse {
    #[serde(default, deserialize_with = "many")]
    profile_users: Vec<ProfileUser>,
}

#[derive(Deserialize, Default)]
struct ProfileUser {
    #[serde(default, deserialize_with = "many")]
    settings: Vec<Setting>,
}

#[derive(Deserialize, Default)]
struct Setting {
    #[serde(default, deserialize_with = "text")]
    id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    value: Option<String>,
}

pub fn parse_profile(body: &[u8]) -> Result<Profile> {
    let response: ProfileResponse = decode(body, "profile", None)?;
    let settings = response
        .profile_users
        .into_iter()
        .next()
        .map(|u| u.settings)
        .unwrap_or_default();
    let get = |id: &str| {
        settings
            .iter()
            .find(|s| s.id.as_deref() == Some(id))
            .and_then(|s| s.value.clone())
    };
    Ok(Profile {
        gamertag: get("ModernGamertag")
            .or_else(|| get("Gamertag"))
            .filter(|g| !g.is_empty()),
        gamerscore: get("Gamerscore").and_then(|g| g.parse().ok()),
        gamerpic: secure_image_url(get("GameDisplayPicRaw").as_deref(), None),
    })
}

impl XboxService {
    pub async fn profile(&self) -> Result<Profile> {
        let data = self
            .api(ApiCall {
                step: "profile",
                method: reqwest::Method::GET,
                version: "3",
                url: &|s| {
                    format!(
                        "https://profile.xboxlive.com/users/xuid({})/profile/settings?settings=GameDisplayPicRaw,Gamerscore,Gamertag,ModernGamertag",
                        s.xuid
                    )
                },
                body: None,
                extra_headers: &[],
            })
            .await?;
        let profile = parse_profile(&data)?;
        log::write(format!(
            "profile: gamertag={} gamerscore={} gamerpic={}",
            profile.gamertag.is_some(),
            profile.gamerscore.is_some(),
            profile.gamerpic.is_some()
        ));
        Ok(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_settings() {
        let body = br#"{"profileUsers":[{"id":"1","settings":[{"id":"GameDisplayPicRaw","value":"http://images-eds.xboxlive.com/image?url=z"},{"id":"Gamerscore","value":"38813"},{"id":"Gamertag","value":"Old"},{"id":"ModernGamertag","value":"New"}]}]}"#;
        let profile = parse_profile(body).unwrap();
        assert_eq!(profile.gamertag.as_deref(), Some("New"));
        assert_eq!(profile.gamerscore, Some(38813));
        assert_eq!(
            profile.gamerpic.as_deref(),
            Some("https://images-eds-ssl.xboxlive.com/image?url=z")
        );
        assert_eq!(parse_profile(b"{}").unwrap(), Profile::default());
    }
}
