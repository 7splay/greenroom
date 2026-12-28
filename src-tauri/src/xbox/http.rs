//! HTTP plumbing: request builders, per-step logging and status checks.

use super::error::{Error, Result};
use super::log;
use super::signing::RequestSigner;
use super::xal;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Clone)]
pub struct Http {
    client: reqwest::Client,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    /// No cookie store and no cache: bearer tokens are never persisted by the HTTP layer.
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("Greenroom/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(45))
            .connect_timeout(Duration::from_secs(15))
            // A download whose connection died, for example during sleep, shouldn't hang.
            .read_timeout(Duration::from_secs(60))
            .https_only(true)
            .build()
            .expect("HTTP client");
        Self { client }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn request(
        &self,
        method: reqwest::Method,
        url: &Url,
        authorization: Option<&str>,
        version: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let mut builder = self
            .client
            .request(method, url.clone())
            .header("Accept", "application/json")
            .header("Accept-Language", "en-US")
            .header("Cache-Control", "no-store, must-revalidate, no-cache");
        if let Some(auth) = authorization {
            builder = builder.header("Authorization", auth);
        }
        if let Some(version) = version {
            builder = builder.header("x-xbl-contract-version", version);
        }
        builder
    }

    /// JSON POST signed with the device proof key. The signed bytes are exactly the bytes sent.
    pub fn signed(&self, url: &str, json: &Value, signer: &RequestSigner) -> Result<reqwest::RequestBuilder> {
        let url = Url::parse(url).map_err(|_| Error::msg("Invalid service URL."))?;
        let body = serde_json::to_vec(json).map_err(|e| Error::msg(e.to_string()))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        let signature = signer.signature("POST", &url, "", &body, now);
        Ok(self
            .request(reqwest::Method::POST, &url, None, Some("1"))
            .header("Content-Type", "application/json")
            .header("Signature", signature)
            .body(body))
    }

    pub fn form(&self, url: &str, fields: &[(&str, String)]) -> Result<reqwest::RequestBuilder> {
        let url = Url::parse(url).map_err(|_| Error::msg("Invalid service URL."))?;
        Ok(self.request(reqwest::Method::POST, &url, None, None).form(fields))
    }

    /// Sends and logs one step. Network failures are logged with their kind, never with URLs' queries.
    pub async fn send(&self, builder: reqwest::RequestBuilder, step: &str) -> Result<Response> {
        let request = builder
            .build()
            .map_err(|_| Error::msg(format!("{step}: invalid request.")))?;
        let method = request.method().to_string();
        let url = request.url().to_string();
        let started = Instant::now();
        let failed = |error: reqwest::Error| {
            let kind = if error.is_timeout() {
                "timeout"
            } else if error.is_connect() {
                "connect"
            } else {
                "request"
            };
            log::write(format!(
                "step={step} {method} {} NETWORK-ERROR kind={kind} elapsed={}",
                log::safe_url(&url),
                log::ms(started)
            ));
            Error::Network(format!("{step}: network error ({kind}). Check your connection."))
        };
        let response = self.client.execute(request).await.map_err(&failed)?;
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        let body = response.bytes().await.map_err(&failed)?.to_vec();
        log::log_response(step, &method, &url, status, &headers, &body, started);
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

/// Maps failed statuses to readable errors (XErr codes first).
pub fn check(response: &Response, service: &str) -> Result<()> {
    if response.ok() {
        return Ok(());
    }
    if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&response.body) {
        if let Some(code) = map.get("XErr").and_then(Value::as_i64) {
            return Err(Error::Message(xal::describe_xerr(code)));
        }
        // xccs (consoles, remote) explains failures in status.errorCode.
        if let Some(code) = map
            .get("status")
            .and_then(|s| s.get("errorCode"))
            .and_then(Value::as_str)
            .filter(|c| !c.eq_ignore_ascii_case("OK"))
        {
            return Err(Error::Message(super::remote::describe_xccs(code)));
        }
    }
    let status = response.status;
    Err(Error::Message(match status {
        429 => format!("{service} is rate-limiting requests. Wait a minute and retry."),
        401 => format!(
            "{service} rejected the Xbox token (HTTP 401). Try Refresh; if it persists, sign out and sign in again."
        ),
        403 => format!("{service} denied access for this token (HTTP 403)."),
        _ => format!("{service} returned HTTP {status}."),
    }))
}

/// Decodes JSON; on failure logs the key path and structure (never values) and names the step.
pub fn decode<T: DeserializeOwned>(body: &[u8], step: &str, status: Option<u16>) -> Result<T> {
    let mut deserializer = serde_json::Deserializer::from_slice(body);
    serde_path_to_error::deserialize(&mut deserializer).map_err(|error| {
        let path = error.path().to_string();
        let category = match error.inner().classify() {
            serde_json::error::Category::Data => "wrong or missing value",
            serde_json::error::Category::Syntax => "invalid JSON",
            serde_json::error::Category::Eof => "truncated JSON",
            serde_json::error::Category::Io => "read error",
        };
        log::write(format!(
            "DECODE FAIL step={step} status={} {category} at '{path}' shape={}",
            status.map(|s| s.to_string()).unwrap_or_else(|| "-".into()),
            log::shape(body)
        ));
        Error::Message(format!(
            "{step}: unexpected response ({category} at '{path}'). Details in debug.log."
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16, body: &str) -> Response {
        Response {
            status,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }
    }

    #[tokio::test]
    async fn an_answer_that_breaks_off_is_a_network_error() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut request, _) = server.accept().unwrap();
            let _ = request.read(&mut [0; 4096]);
            let _ = request.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n{\"values\"");
        });
        let client = reqwest::Client::new();
        let request = client.get(url);
        let answer = Http { client }.send(request, "test").await;
        assert!(matches!(answer.err(), Some(Error::Network(_))));
    }

    #[test]
    fn check_maps_xccs_status() {
        let err = check(
            &response(403, r#"{"status":{"errorCode":"RemoteManagementDisabled"}}"#),
            "xccs",
        )
        .unwrap_err();
        assert!(err.to_string().contains("Remote features are off"));
    }

    #[test]
    fn check_maps_xerr_and_statuses() {
        let err = check(&response(401, r#"{"XErr":2148916233}"#), "XSTS").unwrap_err();
        assert!(err.to_string().contains("no Xbox profile"));
        assert!(check(&response(429, ""), "S")
            .unwrap_err()
            .to_string()
            .contains("rate-limiting"));
        assert!(check(&response(500, "x"), "S")
            .unwrap_err()
            .to_string()
            .contains("HTTP 500"));
        assert!(check(&response(204, ""), "S").is_ok());
    }

    #[test]
    fn decode_names_step_and_path() {
        #[derive(serde::Deserialize, Debug)]
        #[allow(dead_code)]
        struct Needs {
            inner: Inner,
        }
        #[derive(serde::Deserialize, Debug)]
        #[allow(dead_code)]
        struct Inner {
            must: u32,
        }
        let err = decode::<Needs>(br#"{"inner":{"must":"secret-value"}}"#, "unit", None).unwrap_err();
        let text = err.to_string();
        assert!(text.starts_with("unit:"));
        assert!(text.contains("inner.must"));
        assert!(!text.contains("secret-value"));
    }
}
