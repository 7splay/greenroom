//! Xbox sign-in and API client. All network state lives here; the UI only sees plain data.

use super::error::{Error, Result};
use super::http::{check, decode, Http, Response};
use super::log;
use super::signing::{random_token, Pkce, RequestSigner};
use super::storage::Store;
use super::xal::{
    self, DeviceIdentity, MsaFailure, MsaToken, Session, SisuAuthenticateResponse, SisuAuthorization, XToken,
};
use chrono::{Duration, Utc};
use serde::Serialize;
use tokio::sync::Mutex;
use url::Url;

pub const DEVICE_FILE: &str = "device.json";

/// Public account info for the UI.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub xuid: String,
    pub gamertag: Option<String>,
}

impl From<&Session> for Account {
    fn from(session: &Session) -> Self {
        Self {
            xuid: session.xuid.clone(),
            gamertag: session.gamertag.clone(),
        }
    }
}

struct Pending {
    pkce: Pkce,
    state: String,
    session_id: Option<String>,
    device: XToken,
}

#[derive(Default)]
struct State {
    session: Option<Session>,
    identity: Option<DeviceIdentity>,
    pending: Option<Pending>,
    generation: u64,
}

pub struct XboxService {
    http: Http,
    store: Store,
    state: Mutex<State>,
}

impl XboxService {
    pub fn new(store: Store) -> Self {
        Self {
            http: Http::new(),
            store,
            state: Mutex::new(State::default()),
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub async fn account(&self) -> Option<Account> {
        self.state.lock().await.session.as_ref().map(Account::from)
    }

    pub async fn sign_out(&self) -> Result<()> {
        log::write("sign out");
        let mut state = self.state.lock().await;
        state.generation += 1;
        state.session = None;
        state.pending = None;
        Ok(())
    }

    async fn signer(&self) -> Result<RequestSigner> {
        let mut state = self.state.lock().await;
        if state.identity.is_none() {
            let saved = self.store.load::<DeviceIdentity>(DEVICE_FILE).ok().flatten();
            let identity = match saved.filter(|id| id.signer().is_ok()) {
                Some(identity) => identity,
                None => {
                    let fresh = DeviceIdentity::generate();
                    self.store.save(DEVICE_FILE, &fresh)?;
                    log::write("device identity created");
                    fresh
                }
            };
            state.identity = Some(identity);
        }
        state
            .identity
            .as_ref()
            .map(|i| i.signer())
            .unwrap_or_else(|| Err("Device identity missing.".into()))
            .map_err(Error::Message)
    }

    async fn device_id(&self) -> Result<uuid::Uuid> {
        self.signer().await?;
        let state = self.state.lock().await;
        state
            .identity
            .as_ref()
            .map(|i| i.device_id)
            .ok_or_else(|| Error::msg("Device identity missing."))
    }

    async fn device_token(&self, reuse: Option<&Session>) -> Result<XToken> {
        if let Some(saved) = reuse.filter(|s| s.device_expires_at - Utc::now() > Duration::hours(1)) {
            return Ok(XToken {
                token: Some(saved.device_token.clone()),
                not_after: Some(saved.device_expires_at.to_rfc3339()),
                display_claims: None,
            });
        }
        let signer = self.signer().await?;
        let device_id = self.device_id().await?;
        let body = xal::device_token_body(&device_id, &signer.proof_key());
        let response = self
            .http
            .send(self.http.signed(xal::DEVICE_URL, &body, &signer)?, "device token")
            .await?;
        check(&response, "Xbox device sign-in")?;
        let token: XToken = decode(&response.body, "device token", Some(response.status))?;
        if token.token.is_none() {
            return Err(incomplete("device token", "Token", &response));
        }
        Ok(token)
    }

    /// Step 1: device token + SISU authenticate. Returns the Microsoft login page URL.
    pub async fn begin_sign_in(&self) -> Result<Url> {
        {
            let mut state = self.state.lock().await;
            state.generation += 1;
            state.pending = None;
        }
        let device = self.device_token(None).await?;
        let signer = self.signer().await?;
        let pkce = Pkce::new();
        let oauth_state = random_token(48);
        let body = xal::sisu_authenticate_body(
            device.token.as_deref().unwrap_or_default(),
            &pkce.challenge,
            &oauth_state,
        );
        let response = self
            .http
            .send(
                self.http.signed(xal::SISU_AUTHENTICATE_URL, &body, &signer)?,
                "SISU authenticate",
            )
            .await?;
        check(&response, "Xbox sign-in (SISU)")?;
        let parsed: SisuAuthenticateResponse =
            decode(&response.body, "SISU authenticate", Some(response.status))?;
        let url = parsed
            .msa_oauth_redirect
            .as_deref()
            .and_then(|r| Url::parse(r).ok())
            .filter(|u| u.scheme() == "https")
            .ok_or_else(|| Error::msg("Xbox sign-in returned an invalid login page."))?;
        let session_id = response.header("X-SessionId").map(str::to_string);
        self.state.lock().await.pending = Some(Pending {
            pkce,
            state: oauth_state,
            session_id,
            device,
        });
        Ok(url)
    }

    /// Step 2: the login page redirected to `ms-xal-…://auth`. Exchange the code and finish the chain.
    pub async fn complete_sign_in(&self, redirect: &str) -> Result<Account> {
        let (pending, generation) = {
            let mut state = self.state.lock().await;
            (state.pending.take(), state.generation)
        };
        let Some(pending) = pending else {
            log::write("step=redirect no pending sign-in");
            return Err(Error::msg("Sign-in expired. Start again."));
        };
        if let Ok(url) = Url::parse(redirect) {
            let mut keys: Vec<String> = url.query_pairs().map(|(k, _)| k.into_owned()).collect();
            keys.sort();
            log::write(format!(
                "step=login redirect caught scheme={} host={} queryKeys={keys:?}",
                url.scheme(),
                url.host_str().unwrap_or("-")
            ));
        }
        let code = xal::parse_redirect(redirect, &pending.state).map_err(Error::Message)?;
        let msa = self
            .msa_token(&xal::code_form(&code, &pending.pkce.verifier))
            .await?;
        let (Some(access), Some(refresh)) = (msa.access_token.as_deref(), msa.refresh_token.as_deref())
        else {
            log::write(format!(
                "step=MSA code exchange incomplete hasAccess={} hasRefresh={}",
                msa.access_token.is_some(),
                msa.refresh_token.is_some()
            ));
            return Err(Error::msg(
                "Microsoft code exchange: response lacked a token. Details in debug.log.",
            ));
        };
        let session = self
            .authorize(access, refresh, &pending.device, pending.session_id.as_deref())
            .await?;
        let mut state = self.state.lock().await;
        if state.generation != generation {
            return Err(Error::Canceled);
        }
        let account = Account::from(&session);
        state.session = Some(session);
        Ok(account)
    }

    pub async fn cancel_sign_in(&self) {
        let mut state = self.state.lock().await;
        state.pending = None;
        state.generation += 1;
    }

    async fn msa_token(&self, form: &[(&str, String)]) -> Result<MsaToken> {
        let refreshing = form
            .iter()
            .any(|(k, v)| *k == "grant_type" && v == "refresh_token");
        let step = if refreshing {
            "MSA token refresh"
        } else {
            "MSA code exchange"
        };
        let response = self
            .http
            .send(self.http.form(xal::TOKEN_URL, form)?, step)
            .await?;
        if response.status != 200 {
            if let Ok(MsaFailure { error: Some(error) }) =
                serde_json::from_slice::<MsaFailure>(&response.body)
            {
                if error == "invalid_grant" {
                    return Err(Error::SignInRequired(
                        "Your Microsoft sign-in expired. Sign in again.".into(),
                    ));
                }
                return Err(Error::Message(format!(
                    "{step}: Microsoft returned {error} (HTTP {}).",
                    response.status
                )));
            }
            check(&response, step)?;
        }
        decode(&response.body, step, Some(response.status))
    }

    async fn authorize(
        &self,
        access: &str,
        refresh: &str,
        device: &XToken,
        session_id: Option<&str>,
    ) -> Result<Session> {
        let signer = self.signer().await?;
        let device_token = device.token.clone().unwrap_or_default();
        let body = xal::sisu_authorize_body(access, &device_token, &signer.proof_key(), session_id);
        let response = self
            .http
            .send(
                self.http.signed(xal::SISU_AUTHORIZE_URL, &body, &signer)?,
                "SISU authorize",
            )
            .await?;
        check(&response, "Xbox sign-in (SISU authorize)")?;
        let sisu: SisuAuthorization = decode(&response.body, "SISU authorize", Some(response.status))?;
        let step = "SISU authorize";
        let title = sisu
            .title_token
            .as_ref()
            .and_then(|t| t.token.clone())
            .ok_or_else(|| incomplete(step, "TitleToken.Token", &response))?;
        let user = sisu
            .user_token
            .as_ref()
            .and_then(|t| t.token.clone())
            .ok_or_else(|| incomplete(step, "UserToken.Token", &response))?;
        let user_hash = sisu
            .user_token
            .as_ref()
            .and_then(|t| t.user()?.uhs.clone())
            .or_else(|| {
                sisu.authorization_token
                    .as_ref()
                    .and_then(|t| t.user()?.uhs.clone())
            })
            .ok_or_else(|| incomplete(step, "UserToken.DisplayClaims.xui[0].uhs", &response))?;
        let now = Utc::now();
        let sisu_expiry = [
            sisu.title_token.as_ref().and_then(XToken::expiry),
            sisu.user_token.as_ref().and_then(XToken::expiry),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(now + Duration::hours(1));
        let partial = Session {
            refresh_token: refresh.to_string(),
            device_token: sisu.device_token.clone().unwrap_or(device_token),
            device_expires_at: device.expiry().unwrap_or(now + Duration::hours(1)),
            title_token: title,
            user_token: user,
            sisu_expires_at: sisu_expiry,
            xsts: String::new(),
            user_hash,
            xuid: String::new(),
            gamertag: None,
            expires_at: now,
        };
        self.xsts(partial).await
    }

    async fn xsts(&self, saved: Session) -> Result<Session> {
        let signer = self.signer().await?;
        let body = xal::xsts_body(
            &saved.device_token,
            &saved.title_token,
            &saved.user_token,
            xal::WEB_RELYING_PARTY,
        );
        let response = self
            .http
            .send(self.http.signed(xal::XSTS_URL, &body, &signer)?, "XSTS")
            .await?;
        check(&response, "Xbox authorization (XSTS)")?;
        let token: XToken = decode(&response.body, "XSTS", Some(response.status))?;
        let value = token
            .token
            .clone()
            .ok_or_else(|| incomplete("XSTS", "Token", &response))?;
        let claim = token
            .user()
            .cloned()
            .ok_or_else(|| incomplete("XSTS", "DisplayClaims.xui[0]", &response))?;
        let xuid = claim
            .xid
            .clone()
            .filter(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()))
            .ok_or_else(|| incomplete("XSTS", "DisplayClaims.xui[0].xid", &response))?;
        log::write(format!(
            "identity: xuid from XSTS claim (digits={}), gamertag claim present={}",
            xuid.len(),
            claim.mgt.is_some() || claim.gtg.is_some()
        ));
        Ok(Session {
            xsts: value,
            user_hash: claim.uhs.clone().unwrap_or(saved.user_hash.clone()),
            gamertag: claim.mgt.clone().or(claim.gtg.clone()),
            expires_at: token.expiry().unwrap_or(Utc::now() + Duration::hours(1)),
            xuid,
            ..saved
        })
    }
}

fn incomplete(step: &str, key: &str, response: &Response) -> Error {
    log::write(format!(
        "INCOMPLETE step={step} status={} missing={key} shape={}",
        response.status,
        log::shape(&response.body)
    ));
    Error::Message(format!("{step}: response lacked {key}. Details in debug.log."))
}
