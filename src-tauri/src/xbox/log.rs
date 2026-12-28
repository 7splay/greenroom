//! Redacted diagnostics in `debug.log` (0600) next to the other app-data files.
//!
//! Only step names, HTTP statuses, timings, key names and JSON value *types* are logged.
//! Every line also passes through [`redact`] as defence in depth.

use regex::{Captures, Regex};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;
use url::Url;

pub const MAX_BYTES: u64 = 256 * 1024;
pub const FILE: &str = "debug.log";
pub const PREVIOUS: &str = "debug.log.1";

static DIR: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

/// Sets the log directory once at startup. Until then [`write`] is a no-op.
pub fn init(dir: PathBuf) {
    let _ = DIR.set(dir);
}

pub fn dir() -> Option<&'static Path> {
    DIR.get().map(PathBuf::as_path)
}

/// Current log file, when logging is set up.
pub fn file() -> Option<PathBuf> {
    DIR.get().map(|dir| dir.join(FILE))
}

pub fn write(line: impl AsRef<str>) {
    if let Some(dir) = DIR.get() {
        write_to(dir, line.as_ref());
    }
}

pub(crate) fn write_to(dir: &Path, line: &str) {
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let _ = super::storage::restrict(dir, 0o700);
    let file = dir.join(FILE);
    if fs::metadata(&file).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        // Keep one previous log.
        let old = dir.join(PREVIOUS);
        let _ = fs::remove_file(&old);
        let _ = fs::rename(&file, &old);
        let _ = super::storage::restrict(&old, 0o600);
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut handle) = options.open(&file) {
        let _ = super::storage::restrict(&file, 0o600);
        let stamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let _ = writeln!(handle, "{stamp} {}", redact(line));
    }
}

/// Run header: app version, OS and CPU architecture.
pub fn start_run(version: &str) {
    write(format!(
        "===== run start: Greenroom {version}, {} {}, {} =====",
        std::env::consts::OS,
        os_version(),
        std::env::consts::ARCH
    ));
}

fn os_version() -> String {
    #[cfg(target_os = "macos")]
    let command = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output();
    #[cfg(not(target_os = "macos"))]
    let command = std::process::Command::new("uname").arg("-r").output();
    command
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

pub fn ms(started: Instant) -> String {
    format!("{}ms", started.elapsed().as_millis())
}

/// URL without user info, query or fragment (query strings can carry signatures).
pub fn safe_url(raw: &str) -> String {
    match Url::parse(raw) {
        Ok(mut url) => {
            let had_query = url.query().is_some();
            url.set_query(None);
            url.set_fragment(None);
            let _ = url.set_username("");
            let _ = url.set_password(None);
            format!("{url}{}", if had_query { "?…" } else { "" })
        }
        Err(_) => "-".into(),
    }
}

/// Error-detail keys that carry codes or short messages, never secrets.
const ERROR_KEYS: [&str; 9] = [
    "XErr",
    "Message",
    "Redirect",
    "error",
    "error_description",
    "code",
    "description",
    "Description",
    "ErrorType",
];
const ERROR_HEADERS: [&str; 8] = [
    "x-err",
    "x-xbl-error",
    "www-authenticate",
    "retry-after",
    "x-xbl-failure-reason",
    "ms-cv",
    "x-requestid",
    "x-ms-request-id",
];

/// One line per HTTP step: method, safe URL, status, timing, size and response shape.
/// Failed responses add error codes, selected headers and all header names.
pub fn log_response(
    step: &str,
    method: &str,
    url: &str,
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
    started: Instant,
) {
    let mut line = format!(
        "step={step} {method} {} status={status} elapsed={} bytes={} shape={}",
        safe_url(url),
        ms(started),
        body.len(),
        match step {
            // The catalog is keyed by product ID. Expanding every key here can
            // produce megabytes of redundant diagnostics on the request path.
            "gamepass entry dates" => "catalog".into(),
            // Backups list captures around the clock, which would push everything else out of
            // the log. `decode` still logs the shape when a list can't be read.
            _ if step.starts_with("captures ") && (200..300).contains(&status) => "captures".into(),
            _ => shape(body),
        }
    );
    if !(200..300).contains(&status) {
        line.push_str(" ERROR");
        if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) {
            for key in ERROR_KEYS {
                if let Some(value) = map.get(key) {
                    let text = match value {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    line.push_str(&format!(" body.{key}={}", truncate(&text, 200)));
                }
            }
        }
        for name in ERROR_HEADERS {
            if let Some((_, value)) = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
                line.push_str(&format!(" header.{name}={}", truncate(value, 200)));
            }
        }
        let mut names: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        line.push_str(&format!(" headerNames={names:?}"));
    }
    write(line);
}

fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

static JWT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"eyJ[A-Za-z0-9_\-]{8,}(\.[A-Za-z0-9_\-]+){0,2}").unwrap());
static KEY_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(token|code|signature|cookie|refresh_token|access_token|authorization|code_verifier|rpsticket|password)(=|:)(\s*)([^\s,;}]{6,})").unwrap()
});
static TYPE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(string|number|bool|null)\b|^[\[{]").unwrap());
static XBL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"XBL3\.0 x=\S+").unwrap());
static LONG_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9+_\-]{40,}={0,2}").unwrap());

/// Masks JWTs, `key=value` secrets, Xbox authorization headers and long token-like runs.
/// Shape descriptions such as `Token:string` are kept.
pub fn redact(text: &str) -> String {
    let text = JWT.replace_all(text, "‹jwt›");
    let text = KEY_VALUE.replace_all(&text, |c: &Captures| {
        if TYPE_NAME.is_match(&c[4]) {
            c[0].to_string()
        } else {
            format!("{}{}{}‹redacted›", &c[1], &c[2], &c[3])
        }
    });
    let text = XBL.replace_all(&text, "XBL3.0 ‹redacted›");
    LONG_RUN.replace_all(&text, "‹redacted›").into_owned()
}

/// Previous and current log, redacted again, for copying.
pub fn redacted_contents() -> String {
    let Some(dir) = DIR.get() else {
        return String::new();
    };
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut text = String::new();
    for name in [PREVIOUS, FILE] {
        if let Ok(part) = fs::read_to_string(dir.join(name)) {
            text.push_str(&part);
        }
    }
    redact(&text)
}

/// JSON structure with keys and value types only, e.g. `{Token:string,DisplayClaims:{xui:[{uhs:string}×1]}}`.
pub fn shape(body: &[u8]) -> String {
    match serde_json::from_slice::<Value>(body) {
        Ok(value) => describe(&value, 0),
        Err(_) => format!("non-JSON({} bytes)", body.len()),
    }
}

pub fn describe(value: &Value, depth: usize) -> String {
    if depth > 5 {
        return "…".into();
    }
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let inner: Vec<String> = keys
                .iter()
                .map(|k| format!("{k}:{}", describe(&map[*k], depth + 1)))
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        Value::Array(items) => match items.first() {
            None => "[]".into(),
            Some(first) => format!("[{}×{}]", describe(first, depth + 1), items.len()),
        },
        Value::Null => "null".into(),
        Value::Bool(_) => "bool".into(),
        Value::Number(_) => "number".into(),
        Value::String(_) => "string".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_but_keeps_shapes() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.c2lnbmF0dXJl";
        let line = format!("Authorization: {jwt} code=M.C123_abcdef refresh_token=abc123456 shape={{Token:string,DisplayClaims:{{xui:[]}}}} XBL3.0 x=123;tok");
        let out = redact(&line);
        assert!(!out.contains("eyJ"));
        assert!(!out.contains("M.C123_abcdef"));
        assert!(!out.contains("abc123456"));
        assert!(!out.contains(";tok"));
        assert!(out.contains("Token:string"));
        assert!(out.contains("code=‹redacted›"));
    }

    #[test]
    fn redacts_long_runs_but_keeps_url_paths() {
        let out = redact(&format!(
            "x {} /users/xuid(2535400000000000)/titles",
            "A".repeat(64)
        ));
        assert!(out.contains("‹redacted›"));
        assert!(out.contains("/users/xuid(2535400000000000)/titles"));
    }

    #[test]
    fn safe_url_strips_query_and_credentials() {
        assert_eq!(
            safe_url("https://user:pw@example.invalid/a/b?sig=secret#frag"),
            "https://example.invalid/a/b?…"
        );
        assert_eq!(safe_url("https://example.invalid/a"), "https://example.invalid/a");
        assert_eq!(safe_url("not a url"), "-");
    }

    #[test]
    fn shape_lists_keys_and_types_only() {
        let body = br#"{"b":[{"x":1},{"x":2}],"a":"secret","c":null,"d":true}"#;
        assert_eq!(shape(body), "{a:string,b:[{x:number}×2],c:null,d:bool}");
        assert_eq!(shape(b"<html>"), "non-JSON(6 bytes)");
    }

    #[test]
    fn rotates_at_cap() {
        let dir = super::super::storage::temp_dir("log");
        fs::write(dir.join(FILE), vec![b'x'; (MAX_BYTES + 1) as usize]).unwrap();
        write_to(&dir, "after rotation");
        assert!(fs::metadata(dir.join(PREVIOUS)).unwrap().len() > MAX_BYTES);
        let current = fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(current.ends_with("after rotation\n"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
