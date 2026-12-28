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
pub const TOKENS_FILE: &str = "tokens.json";
/// Renew tokens this long before they expire.
const MARGIN_SECONDS: i64 = 300;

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
    capture_session: u64,
    captures: std::collections::HashMap<String, super::captures::Capture>,
    session: Option<Session>,
    identity: Option<DeviceIdentity>,
    pending: Option<Pending>,
    generation: u64,
}

impl State {
    fn replace_session(&mut self, session: Option<Session>) {
        self.capture_session += 1;
        self.captures.clear();
        self.session = session;
    }
}

pub struct XboxService {
    http: Http,
    store: Store,
    state: Mutex<State>,
    /// Serialises token renewal so parallel API calls share one refresh.
    refresh: Mutex<()>,
}

/// One authorized Xbox Live API call.
pub struct ApiCall<'a> {
    pub step: &'a str,
    pub method: reqwest::Method,
    pub version: &'a str,
    pub url: &'a (dyn Fn(&Session) -> String + Sync),
    pub body: Option<&'a (dyn Fn(&Session) -> serde_json::Value + Sync)>,
    pub extra_headers: &'a [(&'a str, &'a str)],
}

pub enum ServiceCall<'a> {
    Authorized(ApiCall<'a>),
    PublicCatalog {
        step: &'a str,
        request: reqwest::RequestBuilder,
    },
}

impl<'a> From<ApiCall<'a>> for ServiceCall<'a> {
    fn from(call: ApiCall<'a>) -> Self {
        Self::Authorized(call)
    }
}

impl XboxService {
    pub fn new(store: Store) -> Self {
        Self {
            http: Http::new(),
            store,
            state: Mutex::new(State::default()),
            refresh: Mutex::new(()),
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub async fn account(&self) -> Option<Account> {
        self.state.lock().await.session.as_ref().map(Account::from)
    }

    pub async fn capture_session(&self) -> Result<u64> {
        Ok(self.capture_account().await?.0)
    }

    /// The capture session and the account it belongs to.
    pub async fn capture_account(&self) -> Result<(u64, String)> {
        let state = self.state.lock().await;
        let session = state.session.as_ref().ok_or(Error::Canceled)?;
        Ok((state.capture_session, session.xuid.clone()))
    }

    /// Keep a synchronous publication in the same session as the fetch.
    pub async fn in_capture_session<T>(
        &self,
        session: u64,
        publish: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let state = self.state.lock().await;
        if state.session.is_none() || state.capture_session != session {
            return Err(Error::Canceled);
        }
        publish()
    }

    pub(super) async fn remember_captures(
        &self,
        session: u64,
        items: &[super::captures::Capture],
    ) -> Result<()> {
        let mut state = self.state.lock().await;
        if session != state.capture_session {
            return Err(Error::Canceled);
        }
        for item in items {
            state.captures.insert(item.id.clone(), item.clone());
        }
        Ok(())
    }

    pub(super) async fn cached_capture(&self, id: &str) -> Option<super::captures::Capture> {
        self.state.lock().await.captures.get(id).cloned()
    }

    pub(super) async fn forget_capture(&self, id: &str) {
        self.state.lock().await.captures.remove(id);
    }

    pub fn http(&self) -> &Http {
        &self.http
    }

    /// Loads tokens.json unless a session is active already, so a window can open while
    /// downloads run. An unreadable file (older format, corruption) is removed: sign in again.
    pub async fn restore(&self) -> Option<Account> {
        let mut state = self.state.lock().await;
        if let Some(session) = &state.session {
            return Some(Account::from(session));
        }
        let session = match self.store.load::<Session>(TOKENS_FILE) {
            Ok(session) => session,
            Err(error) => {
                log::write(format!("restore: tokens.json unreadable ({error}); removed"));
                let _ = self.store.remove(TOKENS_FILE);
                None
            }
        };
        match &session {
            Some(s) => log::write(format!(
                "restore: saved session found, xstsValidFor={}s",
                (s.expires_at - Utc::now()).num_seconds()
            )),
            None => log::write("restore: saved session none"),
        }
        let account = session.as_ref().map(Account::from);
        state.replace_session(session);
        account
    }

    pub async fn sign_out(&self) -> Result<()> {
        log::write("sign out");
        let mut state = self.state.lock().await;
        state.generation += 1;
        state.replace_session(None);
        state.pending = None;
        // Still locked, so a window that opens now can't restore the account from the file.
        self.store.remove(TOKENS_FILE)?;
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
        let generation = {
            let mut state = self.state.lock().await;
            state.generation += 1;
            state.pending = None;
            state.generation
        };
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
        let mut state = self.state.lock().await;
        if state.generation != generation {
            return Err(Error::Canceled);
        }
        state.pending = Some(Pending {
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
        self.store.save(TOKENS_FILE, &session)?;
        let account = Account::from(&session);
        state.replace_session(Some(session));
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

impl XboxService {
    /// The account of this capture session with valid tokens, renewing them silently: XSTS only
    /// while the SISU tokens last, otherwise refresh token → device token → SISU authorize → XSTS.
    async fn authorized(&self, capture_session: u64) -> Result<Session> {
        let _renewal = self.refresh.lock().await;
        let saved = {
            let state = self.state.lock().await;
            let saved = state.session.clone();
            let saved = saved.ok_or_else(|| Error::SignInRequired("Sign in first.".into()))?;
            // Someone else may have signed in while this waited for its turn.
            if state.capture_session != capture_session {
                return Err(Error::Canceled);
            }
            saved
        };
        let now = Utc::now();
        let margin = Duration::seconds(MARGIN_SECONDS);
        if !saved.xsts.is_empty() && saved.expires_at - now > margin {
            return Ok(saved);
        }
        log::write(format!(
            "refresh: xstsExpiresIn={}s sisuExpiresIn={}s deviceExpiresIn={}s",
            (saved.expires_at - now).num_seconds(),
            (saved.sisu_expires_at - now).num_seconds(),
            (saved.device_expires_at - now).num_seconds()
        ));
        let renewed = if saved.sisu_expires_at - now > margin {
            log::write("refresh: renewing XSTS only");
            self.xsts(saved.clone()).await
        } else {
            log::write("refresh: full chain (MSA refresh → device → SISU authorize → XSTS)");
            self.full_refresh(&saved).await
        };
        let next = match renewed {
            Ok(next) => next,
            Err(error) => {
                log::write(format!("refresh: FAILED {error}"));
                return Err(error);
            }
        };
        self.keep_renewed(capture_session, next).await
    }

    /// Saves a renewed session, unless someone signed in or out meanwhile.
    async fn keep_renewed(&self, capture_session: u64, next: Session) -> Result<Session> {
        let mut state = self.state.lock().await;
        if state.capture_session != capture_session {
            return Err(Error::Canceled);
        }
        self.store.save(TOKENS_FILE, &next)?;
        log::write(format!(
            "refresh: ok, xstsValidFor={}s",
            (next.expires_at - Utc::now()).num_seconds()
        ));
        state.session = Some(next.clone());
        Ok(next)
    }

    async fn full_refresh(&self, saved: &Session) -> Result<Session> {
        let msa = self.msa_token(&xal::refresh_form(&saved.refresh_token)).await?;
        let access = msa.access_token.clone().ok_or_else(|| {
            Error::msg("MSA token refresh: response lacked access_token. Details in debug.log.")
        })?;
        let device = self.device_token(Some(saved)).await?;
        let refresh = msa
            .refresh_token
            .clone()
            .unwrap_or_else(|| saved.refresh_token.clone());
        self.authorize(&access, &refresh, &device, None).await
    }

    async fn expire_xsts(&self, capture_session: u64) {
        let mut state = self.state.lock().await;
        let current = state.capture_session == capture_session;
        if let Some(session) = state.session.as_mut().filter(|_| current) {
            session.expires_at = chrono::DateTime::<Utc>::UNIX_EPOCH;
        }
    }

    /// Only authenticated Xbox Live requests may receive credentials or trigger renewal.
    pub async fn api<'a>(&self, call: impl Into<ServiceCall<'a>>) -> Result<Vec<u8>> {
        let session = self.state.lock().await.capture_session;
        self.api_in(session, call).await
    }

    /// Like `api`, but sends nothing once the account isn't the one of this capture session.
    pub async fn api_in<'a>(&self, session: u64, call: impl Into<ServiceCall<'a>>) -> Result<Vec<u8>> {
        let call = match call.into() {
            ServiceCall::Authorized(call) => call,
            ServiceCall::PublicCatalog { step, request } => {
                let response = self.http.send(request, step).await?;
                if !response.ok() {
                    return Err(Error::msg(format!(
                        "Couldn't load Game Pass dates (HTTP {}).",
                        response.status
                    )));
                }
                return Ok(response.body);
            }
        };
        for attempt in 0..2 {
            let auth = self.authorized(session).await?;
            let url = Url::parse(&(call.url)(&auth)).map_err(|_| Error::msg("Invalid service URL."))?;
            let authorization = auth.authorization();
            let mut builder = self.http.request(
                call.method.clone(),
                &url,
                Some(&authorization),
                Some(call.version),
            );
            if let Some(body) = call.body {
                builder = builder
                    .header("Content-Type", "application/json")
                    .body(body(&auth).to_string());
            }
            for (name, value) in call.extra_headers {
                builder = builder.header(*name, *value);
            }
            let response = self.http.send(builder, call.step).await?;
            if response.status == 401 && attempt == 0 {
                log::write(format!(
                    "step={} 401, forcing token refresh and retrying once",
                    call.step
                ));
                self.expire_xsts(session).await;
                continue;
            }
            check(&response, url.host_str().unwrap_or("Xbox"))?;
            return Ok(response.body);
        }
        Err(Error::SignInRequired(
            "Xbox session expired. Sign in again.".into(),
        ))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xbox::storage::temp_dir;

    fn session(valid_for: Duration) -> Session {
        let now = Utc::now();
        Session {
            refresh_token: "r".into(),
            device_token: "d".into(),
            device_expires_at: now + Duration::days(1),
            title_token: "t".into(),
            user_token: "u".into(),
            sisu_expires_at: now + Duration::days(1),
            xsts: "x".into(),
            user_hash: "h".into(),
            xuid: "2535400000000000".into(),
            gamertag: Some("Tag".into()),
            expires_at: now + valid_for,
        }
    }

    #[tokio::test]
    async fn capture_metadata_is_native_and_expires_on_same_account_sign_in() {
        use crate::xbox::captures::{CaptureKind, RawCapture};
        let store = Store::new(temp_dir("capture-session"));
        let service = XboxService::new(store.clone());
        store.save(TOKENS_FILE, &session(Duration::hours(2))).unwrap();
        service.restore().await.unwrap();
        let original = service.capture_session().await.unwrap();
        let raw: RawCapture = serde_json::from_str(r#"{"contentId":"test"}"#).unwrap();
        let mut item = raw.into_capture(CaptureKind::Clip);
        item.media = Some("https://example.invalid/original".into());
        service
            .remember_captures(original, std::slice::from_ref(&item))
            .await
            .unwrap();
        let mut supplied = item.clone();
        supplied.media = Some("https://example.invalid/unrelated".into());
        supplied.uploaded_at = Some("2099-01-01T00:00:00Z".into());
        assert_eq!(service.fresh_capture(&supplied).await.unwrap(), item);
        service.sign_out().await.unwrap();
        store.save(TOKENS_FILE, &session(Duration::hours(2))).unwrap();
        service.restore().await.unwrap();
        assert_ne!(service.capture_session().await.unwrap(), original);
        assert_eq!(
            service
                .in_capture_session(original, || -> Result<()> { panic!("stale publication") })
                .await,
            Err(Error::Canceled)
        );
        assert!(service.cached_capture(&item.id).await.is_none());
        assert!(service.remember_captures(original, &[item]).await.is_err());
    }

    #[tokio::test]
    async fn a_waiting_request_is_not_sent_for_the_next_account() {
        let store = Store::new(temp_dir("next-account"));
        let service = XboxService::new(store.clone());
        store.save(TOKENS_FILE, &session(Duration::hours(2))).unwrap();
        service.restore().await.unwrap();
        let renewal = service.refresh.lock().await;
        let request = service.api(ApiCall {
            step: "test",
            method: reqwest::Method::GET,
            version: "1",
            url: &|_| "https://127.0.0.1:1/".into(),
            body: None,
            extra_headers: &[],
        });
        let next_account = async {
            service.sign_out().await.unwrap();
            store.save(TOKENS_FILE, &session(Duration::hours(2))).unwrap();
            service.restore().await.unwrap();
            drop(renewal);
        };
        assert_eq!(tokio::join!(request, next_account).0, Err(Error::Canceled));
    }

    #[tokio::test]
    async fn a_late_renewal_does_not_replace_the_next_account() {
        let store = Store::new(temp_dir("late-renewal"));
        let service = XboxService::new(store.clone());
        let old = session(Duration::hours(2));
        store.save(TOKENS_FILE, &old).unwrap();
        service.restore().await.unwrap();
        let started = service.capture_session().await.unwrap();
        let next = Session {
            xuid: "2535400000000001".into(),
            ..session(Duration::hours(2))
        };
        // What `complete_sign_in` does at the end.
        service.state.lock().await.replace_session(Some(next));
        assert!(service.keep_renewed(started, old.clone()).await.is_err());
        assert_eq!(service.account().await.unwrap().xuid, "2535400000000001");
        let started = service.capture_session().await.unwrap();
        assert!(service.keep_renewed(started, old).await.is_ok());
    }

    #[tokio::test]
    async fn a_late_answer_does_not_disturb_the_next_account() {
        let store = Store::new(temp_dir("late-answer"));
        let service = XboxService::new(store.clone());
        store.save(TOKENS_FILE, &session(Duration::hours(2))).unwrap();
        service.restore().await.unwrap();
        let old = service.capture_session().await.unwrap();
        let next = session(Duration::hours(2));
        service.state.lock().await.replace_session(Some(next));
        let current = service.capture_session().await.unwrap();
        // Xbox no longer accepts the old account's token.
        service.expire_xsts(old).await;
        assert!(service.authorized(current).await.is_ok());
        // Even if the new one has to be renewed, it isn't for the old account's sake.
        service.expire_xsts(current).await;
        assert_eq!(service.authorized(old).await.unwrap_err(), Error::Canceled);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn opening_a_window_does_not_undo_signing_out() {
        let store = Store::new(temp_dir("sign-out"));
        store.ensure_dir().unwrap();
        let service = std::sync::Arc::new(XboxService::new(store.clone()));
        let tokens = serde_json::to_vec(&session(Duration::hours(2))).unwrap();
        for _ in 0..500 {
            std::fs::write(store.path(TOKENS_FILE), &tokens).unwrap();
            service.restore().await.unwrap();
            let window = tokio::spawn({
                let service = service.clone();
                async move { service.restore().await }
            });
            service.sign_out().await.unwrap();
            window.await.unwrap();
            assert!(service.account().await.is_none());
        }
    }

    #[tokio::test]
    async fn restore_removes_unreadable_tokens() {
        let store = Store::new(temp_dir("restore-bad"));
        store.ensure_dir().unwrap();
        std::fs::write(store.path(TOKENS_FILE), b"{\"old\":true}").unwrap();
        let service = XboxService::new(store.clone());
        assert!(service.restore().await.is_none());
        assert!(!store.path(TOKENS_FILE).exists());
    }

    #[tokio::test]
    async fn restore_and_reuse_valid_session_without_network() {
        let store = Store::new(temp_dir("restore-ok"));
        store.save(TOKENS_FILE, &session(Duration::hours(2))).unwrap();
        let service = XboxService::new(store.clone());
        let account = service.restore().await.unwrap();
        assert_eq!(account.gamertag.as_deref(), Some("Tag"));
        // Opening the window again must not disturb downloads that use this session.
        let capture_session = service.capture_session().await.unwrap();
        assert_eq!(service.restore().await.unwrap().xuid, account.xuid);
        assert_eq!(service.capture_session().await.unwrap(), capture_session);
        let auth = service.authorized(capture_session).await.unwrap();
        assert_eq!(auth.authorization(), "XBL3.0 x=h;x");
        service.sign_out().await.unwrap();
        assert!(!store.path(TOKENS_FILE).exists());
        assert_eq!(
            service.authorized(capture_session).await.unwrap_err(),
            Error::SignInRequired("Sign in first.".into())
        );
    }
}
