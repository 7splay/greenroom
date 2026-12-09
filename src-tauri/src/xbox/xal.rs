//! Sign-in identity of Microsoft's own Xbox / Game Pass mobile app (XAL + SISU flow).
//!
//! Values match unknownskl/xal-node `src/xal.ts` and Geocld/XStreaming `src/xal/index.ts`.
//! Response types are tolerant: missing or oddly typed fields become `None` instead of failing.

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use url::Url;
use uuid::Uuid;

pub const APP_ID: &str = "000000004c20a908";
pub const TITLE_ID: &str = "328178078";
pub const REDIRECT_URI: &str = "ms-xal-000000004c20a908://auth";
pub const REDIRECT_SCHEME: &str = "ms-xal-000000004c20a908";
pub const SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";
pub const DEVICE_TYPE: &str = "Android";
pub const DEVICE_VERSION: &str = "15.0";
pub const DISPLAY: &str = "android_phone";
pub const WEB_RELYING_PARTY: &str = "http://xboxlive.com";

pub const DEVICE_URL: &str = "https://device.auth.xboxlive.com/device/authenticate";
pub const SISU_AUTHENTICATE_URL: &str = "https://sisu.xboxlive.com/authenticate";
pub const SISU_AUTHORIZE_URL: &str = "https://sisu.xboxlive.com/authorize";
pub const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
pub const TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";

pub fn device_token_body(device_id: &Uuid, proof_key: &Value) -> Value {
    let id = format!("{{{}}}", device_id.hyphenated());
    json!({
        "Properties": {
            "AuthMethod": "ProofOfPossession", "Id": id, "DeviceType": DEVICE_TYPE,
            "SerialNumber": id, "Version": DEVICE_VERSION, "ProofKey": proof_key
        },
        "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT"
    })
}

pub fn sisu_authenticate_body(device_token: &str, code_challenge: &str, state: &str) -> Value {
    json!({
        "AppId": APP_ID, "TitleId": TITLE_ID, "RedirectUri": REDIRECT_URI, "DeviceToken": device_token,
        "Sandbox": "RETAIL", "TokenType": "code", "Offers": [SCOPE],
        "Query": {
            "display": DISPLAY, "code_challenge": code_challenge,
            "code_challenge_method": "S256", "state": state
        }
    })
}

pub fn sisu_authorize_body(
    access_token: &str,
    device_token: &str,
    proof_key: &Value,
    session_id: Option<&str>,
) -> Value {
    let mut body = json!({
        "AccessToken": format!("t={access_token}"), "AppId": APP_ID, "DeviceToken": device_token,
        "Sandbox": "RETAIL", "SiteName": "user.auth.xboxlive.com", "UseModernGamertag": true,
        "ProofKey": proof_key
    });
    if let Some(id) = session_id {
        body["SessionId"] = json!(id);
    }
    body
}

pub fn xsts_body(device: &str, title: &str, user: &str, relying_party: &str) -> Value {
    json!({
        "Properties": { "SandboxId": "RETAIL", "DeviceToken": device, "TitleToken": title, "UserTokens": [user] },
        "RelyingParty": relying_party, "TokenType": "JWT"
    })
}

pub fn code_form(code: &str, verifier: &str) -> Vec<(&'static str, String)> {
    vec![
        ("client_id", APP_ID.into()),
        ("code", code.into()),
        ("code_verifier", verifier.into()),
        ("grant_type", "authorization_code".into()),
        ("redirect_uri", REDIRECT_URI.into()),
        ("scope", SCOPE.into()),
    ]
}

pub fn refresh_form(refresh_token: &str) -> Vec<(&'static str, String)> {
    vec![
        ("client_id", APP_ID.into()),
        ("grant_type", "refresh_token".into()),
        ("refresh_token", refresh_token.into()),
        ("scope", SCOPE.into()),
    ]
}

/// Parses `ms-xal-…://auth?code=…&state=…`, checks the scheme and state, returns the code.
pub fn parse_redirect(raw: &str, expected_state: &str) -> Result<String, String> {
    let url = Url::parse(raw).map_err(|_| "Unexpected sign-in redirect.".to_string())?;
    if !url.scheme().eq_ignore_ascii_case(REDIRECT_SCHEME) {
        return Err("Unexpected sign-in redirect.".into());
    }
    let value = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if let Some(error) = value("error") {
        if error == "access_denied" {
            return Err("Sign-in was canceled.".into());
        }
        let detail = value("error_description").unwrap_or(error);
        return Err(format!("Microsoft sign-in failed: {detail}"));
    }
    if value("state").as_deref() != Some(expected_state) {
        return Err("Sign-in response did not match this request. Try again.".into());
    }
    match value("code") {
        Some(code) if !code.is_empty() => Ok(code),
        _ => Err("Microsoft did not return a sign-in code.".into()),
    }
}

// MARK: tolerant decoding helpers

/// Any JSON value; `None` when it doesn't fit `T`.
pub fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

/// String, or a number rendered as a string.
pub fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

/// Integer, or an integer inside a string.
pub fn int<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    })
}

/// Array of `T`, a single `T`, or nothing; items that don't fit are skipped.
pub fn many<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(match Value::deserialize(deserializer)? {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        Value::Null => Vec::new(),
        single => serde_json::from_value(single)
            .map(|v| vec![v])
            .unwrap_or_default(),
    })
}

/// ISO 8601 with optional 7-digit fractional seconds (`2026-01-01T00:00:00.0000000Z`).
pub fn parse_date(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.trim())
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

// MARK: responses

#[derive(Deserialize, Debug, Default)]
pub struct MsaToken {
    #[serde(default, deserialize_with = "text")]
    pub access_token: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub refresh_token: Option<String>,
    #[serde(default, deserialize_with = "int")]
    pub expires_in: Option<i64>,
}

#[derive(Deserialize, Debug, Default)]
pub struct MsaFailure {
    #[serde(default, deserialize_with = "text")]
    pub error: Option<String>,
}

#[derive(Deserialize, Debug, Default, Clone)]
pub struct XToken {
    #[serde(rename = "Token", default, deserialize_with = "text")]
    pub token: Option<String>,
    #[serde(rename = "NotAfter", default, deserialize_with = "text")]
    pub not_after: Option<String>,
    #[serde(rename = "DisplayClaims", default, deserialize_with = "lenient")]
    pub display_claims: Option<Claims>,
}

#[derive(Deserialize, Debug, Default, Clone)]
pub struct Claims {
    /// An array in every reference implementation; a single object is accepted too.
    #[serde(default, deserialize_with = "many")]
    pub xui: Vec<UserClaim>,
}

#[derive(Deserialize, Debug, Default, Clone)]
pub struct UserClaim {
    #[serde(default, deserialize_with = "text")]
    pub uhs: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub xid: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub gtg: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub mgt: Option<String>,
}

impl XToken {
    pub fn expiry(&self) -> Option<DateTime<Utc>> {
        self.not_after.as_deref().and_then(parse_date)
    }
    pub fn user(&self) -> Option<&UserClaim> {
        self.display_claims.as_ref().and_then(|c| c.xui.first())
    }
}

#[derive(Deserialize, Debug, Default)]
pub struct SisuAuthenticateResponse {
    #[serde(rename = "MsaOauthRedirect", default, deserialize_with = "text")]
    pub msa_oauth_redirect: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
pub struct SisuAuthorization {
    /// Reference clients treat this as a string; an object with `Token` is tolerated too.
    #[serde(rename = "DeviceToken", default, deserialize_with = "string_or_token")]
    pub device_token: Option<String>,
    #[serde(rename = "TitleToken", default, deserialize_with = "lenient")]
    pub title_token: Option<XToken>,
    #[serde(rename = "UserToken", default, deserialize_with = "lenient")]
    pub user_token: Option<XToken>,
    #[serde(rename = "AuthorizationToken", default, deserialize_with = "lenient")]
    pub authorization_token: Option<XToken>,
}

fn string_or_token<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(s) => Some(s),
        object @ Value::Object(_) => serde_json::from_value::<XToken>(object)
            .ok()
            .and_then(|t| t.token),
        _ => None,
    })
}

/// Everything persisted after sign-in (tokens.json, 0600).
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub refresh_token: String,
    pub device_token: String,
    pub device_expires_at: DateTime<Utc>,
    pub title_token: String,
    pub user_token: String,
    pub sisu_expires_at: DateTime<Utc>,
    pub xsts: String,
    pub user_hash: String,
    pub xuid: String,
    pub gamertag: Option<String>,
    pub expires_at: DateTime<Utc>,
}

impl Session {
    pub fn authorization(&self) -> String {
        format!("XBL3.0 x={};{}", self.user_hash, self.xsts)
    }
}

/// Per-install proof-of-possession key and device ID (device.json, 0600).
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DeviceIdentity {
    pub device_id: Uuid,
    /// Base64 raw P-256 private scalar.
    pub private_key: String,
}

impl DeviceIdentity {
    pub fn generate() -> Self {
        use base64::Engine;
        let signer = super::signing::RequestSigner::generate();
        Self {
            device_id: Uuid::new_v4(),
            private_key: base64::engine::general_purpose::STANDARD.encode(signer.scalar()),
        }
    }
    pub fn signer(&self) -> Result<super::signing::RequestSigner, String> {
        use base64::Engine;
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&self.private_key)
            .map_err(|_| "Saved device key is invalid.".to_string())?;
        super::signing::RequestSigner::from_scalar(&raw)
    }
}

/// XErr codes documented by OpenXbox and prismarine-auth.
pub fn describe_xerr(code: i64) -> String {
    match code {
        2148916227 => "This Xbox account is banned.".into(),
        2148916229 => "Parental controls block online access for this account.".into(),
        2148916233 => {
            "This Microsoft account has no Xbox profile yet. Create one at xbox.com, then sign in again."
                .into()
        }
        2148916234 => "Accept the Xbox terms of use at xbox.com, then sign in again.".into(),
        2148916235 => "Xbox Live is not available in this account's country.".into(),
        2148916236 | 2148916237 => "This account needs age verification at login.live.com.".into(),
        2148916238 => "This is a child account. An adult must add it to a family group first.".into(),
        _ => format!("Xbox authorization failed (XErr {code})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xbox::signing::{Pkce, RequestSigner};

    #[test]
    fn redirect_parsing() {
        let ok = "ms-xal-000000004c20a908://auth?code=M.C123&state=abc";
        assert_eq!(parse_redirect(ok, "abc"), Ok("M.C123".into()));
        assert!(parse_redirect(ok, "other").is_err());
        assert_eq!(
            parse_redirect(
                "ms-xal-000000004c20a908://auth?error=access_denied&error_description=x",
                "abc"
            ),
            Err("Sign-in was canceled.".into())
        );
        assert!(parse_redirect("https://evil.invalid/auth?code=1&state=abc", "abc").is_err());
        assert!(parse_redirect("ms-xal-000000004c20a908://auth?state=abc", "abc").is_err());
    }

    #[test]
    fn request_bodies() {
        let signer = RequestSigner::generate();
        let id = Uuid::parse_str("DECF45E4-945D-4379-B708-D4EE92C12D99").unwrap();
        let device = device_token_body(&id, &signer.proof_key());
        assert_eq!(
            device["Properties"]["Id"],
            "{decf45e4-945d-4379-b708-d4ee92c12d99}"
        );
        assert_eq!(device["Properties"]["AuthMethod"], "ProofOfPossession");
        assert_eq!(device["Properties"]["DeviceType"], "Android");
        assert_eq!(device["RelyingParty"], "http://auth.xboxlive.com");
        let auth = sisu_authorize_body("AT", "DT", &signer.proof_key(), Some("S1"));
        assert_eq!(auth["AccessToken"], "t=AT");
        assert_eq!(auth["SessionId"], "S1");
        assert!(sisu_authorize_body("AT", "DT", &json!({}), None)
            .get("SessionId")
            .is_none());
        let pkce = Pkce::from_verifier("v".into());
        let sisu = sisu_authenticate_body("DT", &pkce.challenge, "st");
        assert_eq!(sisu["AppId"], APP_ID);
        assert_eq!(sisu["TitleId"], TITLE_ID);
        assert_eq!(sisu["Query"]["state"], "st");
        assert_eq!(sisu["Query"]["code_challenge_method"], "S256");
        let xsts = xsts_body("D", "T", "U", WEB_RELYING_PARTY);
        assert_eq!(xsts["Properties"]["UserTokens"], json!(["U"]));
        assert!(code_form("c", "v").contains(&("redirect_uri", REDIRECT_URI.to_string())));
    }

    #[test]
    fn sisu_and_xsts_parsing() {
        let json = r#"{"DeviceToken":"dev","TitleToken":{"Token":"title","NotAfter":"2099-01-01T00:00:00.0000000Z","DisplayClaims":{"xti":{"tid":"328178078"}}},"UserToken":{"Token":"user","NotAfter":"2099-01-02T00:00:00Z","DisplayClaims":{"xui":[{"uhs":"123"}]}},"AuthorizationToken":{"Token":"auth","NotAfter":"2099-01-01T00:00:00Z","DisplayClaims":{"xui":[{"uhs":"123","xid":2535400000000000,"gtg":"Tag","mgt":"Tag#1"}]}},"WebPage":"x","Sandbox":"RETAIL"}"#;
        let sisu: SisuAuthorization = serde_json::from_str(json).unwrap();
        assert_eq!(sisu.device_token.as_deref(), Some("dev"));
        assert_eq!(
            sisu.user_token.as_ref().unwrap().user().unwrap().uhs.as_deref(),
            Some("123")
        );
        let auth = sisu.authorization_token.unwrap();
        assert_eq!(auth.user().unwrap().xid.as_deref(), Some("2535400000000000"));
        assert!(
            sisu.title_token.unwrap().expiry().is_some(),
            "7-digit fractions must parse"
        );
    }

    #[test]
    fn tolerant_shapes() {
        let odd = r#"{"DeviceToken":{"Token":"d"},"TitleToken":"nope","UserToken":{"Token":"u","DisplayClaims":{"xui":{"uhs":"1"}}}}"#;
        let sisu: SisuAuthorization = serde_json::from_str(odd).unwrap();
        assert_eq!(sisu.device_token.as_deref(), Some("d"));
        assert!(sisu.title_token.is_none());
        assert_eq!(sisu.user_token.unwrap().user().unwrap().uhs.as_deref(), Some("1"));
        let msa: MsaToken = serde_json::from_str(r#"{"access_token":"a","expires_in":"3600"}"#).unwrap();
        assert_eq!(msa.expires_in, Some(3600));
        assert!(msa.refresh_token.is_none());
        let empty: XToken = serde_json::from_str("{}").unwrap();
        assert!(empty.token.is_none() && empty.user().is_none());
    }

    #[test]
    fn xerr_messages() {
        assert!(describe_xerr(2148916233).contains("no Xbox profile"));
        assert!(describe_xerr(1).contains("XErr 1"));
    }

    #[test]
    fn device_identity_round_trip() {
        let identity = DeviceIdentity::generate();
        let text = serde_json::to_string(&identity).unwrap();
        let back: DeviceIdentity = serde_json::from_str(&text).unwrap();
        assert_eq!(
            back.signer().unwrap().proof_key(),
            identity.signer().unwrap().proof_key()
        );
    }
}
