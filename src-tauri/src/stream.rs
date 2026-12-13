//! Dedicated Remote Play streaming window (`https://xbox.com/remoteplay`).
//!
//! Security boundary:
//! - Window labels use `stream-<id>`, so `capabilities/default.json` ("main" only) grants zero IPC.
//! - Uses the webview's own persistent cookie store (not incognito) for Microsoft sign-in; never
//!   injects Greenroom's own Xbox tokens.
//! - Restricts in-window navigation to the Xbox Remote Play and Microsoft login hosts; anything
//!   else opens in the user's default browser.

use crate::commands::AppState;
use crate::config::WindowBounds;
use crate::xbox::{log, Error, Result};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    webview::NewWindowResponse, AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_opener::OpenerExt;
use url::Url;

const STREAM_INIT_TEMPLATE: &str = include_str!("stream_gamepad.js");
/// Official web Remote Play entry point (resolves to `https://play.xbox.com/remoteplay`).
/// Source: https://support.xbox.com/en-US/help/games-apps/game-setup-and-play/how-to-set-up-remote-play
pub const STREAM_URL: &str = "https://xbox.com/remoteplay";
const BOUNDS_SAVE_INTERVAL: Duration = Duration::from_millis(300);
/// Test only: WKWebView's default user agent has no `Version/… Safari/…` part, and Remote Play
/// drops the stream right after it starts. This checks whether a Safari user agent fixes that.
const STREAM_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15";

pub fn window_label(console_id: &str) -> String {
    let clean: String = console_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if clean.is_empty() {
        "stream-console".to_string()
    } else {
        format!("stream-{clean}")
    }
}

pub fn stream_url() -> Result<Url> {
    Url::parse(STREAM_URL).map_err(|_| Error::msg("Invalid stream URL."))
}

/// Hosts allowed inside the Remote Play webview; all other http(s) links open externally.
///
/// - `xbox.com`, `www.xbox.com`: official entry route (`xbox.com/remoteplay` -> locale redirect)
/// - `play.xbox.com`, `*.play.xbox.com`: Remote Play web client (`play.xbox.com/remoteplay`)
/// - `account.xbox.com`, `social.xbox.com`: Xbox account and web auth callback endpoints
/// - `*.xboxlive.com`: SISU / Xbox Live auth and streaming session hosts
/// - `login.live.com`, `account.live.com`: Microsoft Account (MSA) sign-in and 2FA/passkey flow
/// - `login.microsoftonline.com`, `*.microsoftonline.com`, `login.microsoft.com`,
///   `account.microsoft.com`: Microsoft identity OAuth redirects and account selection
/// - `fpt.microsoft.com`, `fpt.dfp.microsoft.com`, `*.cfp.microsoft.com`, `fpt.live.com`:
///   Microsoft sign-in fraud-protection / device-fingerprinting frames used during MSA auth
/// - `hip.live.com`, `*.hip.live.com`: Microsoft Human Interactive Proof (CAPTCHA) frame if shown
/// - `*.msauth.net`, `*.msftauth.net`: Microsoft sign-in auth helper/redirect hosts
pub fn is_allowed_stream_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    matches!(
        h.as_str(),
        "play.xbox.com"
            | "xbox.com"
            | "www.xbox.com"
            | "account.xbox.com"
            | "social.xbox.com"
            | "login.live.com"
            | "account.live.com"
            | "fpt.live.com"
            | "hip.live.com"
            | "login.microsoftonline.com"
            | "login.microsoft.com"
            | "account.microsoft.com"
            | "fpt.microsoft.com"
            | "fpt.dfp.microsoft.com"
    ) || h.ends_with(".play.xbox.com")
        || h.ends_with(".xboxlive.com")
        || h.ends_with(".microsoftonline.com")
        || h.ends_with(".cfp.microsoft.com")
        || h.ends_with(".hip.live.com")
        || h.ends_with(".msauth.net")
        || h.ends_with(".msftauth.net")
}

pub fn is_allowed_stream_url(url: &Url) -> bool {
    match url.scheme() {
        "about" | "blob" | "data" => true,
        "https" => url.host_str().is_some_and(is_allowed_stream_host),
        _ => false,
    }
}

/// WKWebView fires `on_navigation` for hidden background `<iframe>` loads as well as top-level
/// links. Never pop open the user's browser for blocked Microsoft/telemetry/ad subframes; user
/// clicks on external links with `target="_blank"` still open externally via `on_new_window`.
pub fn is_silently_blocked_url(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    matches!(
        host.as_str(),
        "microsoft.com" | "live.com" | "msn.com" | "bing.com" | "clarity.ms" | "doubleclick.net"
    ) || host.ends_with(".microsoft.com")
        || host.ends_with(".live.com")
        || host.ends_with(".msn.com")
        || host.ends_with(".bing.com")
        || host.ends_with(".clarity.ms")
        || host.ends_with(".doubleclick.net")
}

pub fn build_init_script(bindings: &BTreeMap<String, Option<String>>) -> String {
    let json = serde_json::to_string(bindings)
        .unwrap_or_else(|_| "{}".to_string())
        .replace('<', "\\u003c");
    STREAM_INIT_TEMPLATE.replace("__BINDINGS_JSON__", &json)
}

pub fn open_or_focus(app: &AppHandle, state: &AppState, console_id: &str, name: &str) -> Result<()> {
    let id = console_id.trim();
    if id.is_empty() {
        return Err(Error::msg("Missing console id."));
    }
    let label = window_label(id);
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let url = stream_url()?;
    let bounds = state.config().stream_bounds(id);
    let bindings = state.keymap().bindings;
    let init_script = build_init_script(&bindings);

    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(format!("Remote Play — {name}"))
        .resizable(true)
        .maximizable(true)
        .inner_size(bounds.width, bounds.height)
        .min_inner_size(800.0, 500.0)
        .user_agent(STREAM_USER_AGENT)
        .initialization_script(&init_script);

    if let (Some(x), Some(y)) = (bounds.x, bounds.y) {
        builder = builder.position(x, y);
    }

    let nav_app = app.clone();
    let new_win_app = app.clone();
    let window = builder
        .on_navigation(move |target| {
            if is_allowed_stream_url(target) {
                return true;
            }
            if is_silently_blocked_url(target) {
                log::write(format!(
                    "stream: silently blocked subframe host={}",
                    target.host_str().unwrap_or("-")
                ));
                return false;
            }
            if matches!(target.scheme(), "http" | "https") {
                let _ = nav_app.opener().open_url(target.as_str(), None::<&str>);
            }
            log::write(format!(
                "stream: blocked external navigation host={}",
                target.host_str().unwrap_or("-")
            ));
            false
        })
        .on_new_window(move |target, _features| {
            if is_allowed_stream_url(&target) {
                return NewWindowResponse::Allow;
            }
            if matches!(target.scheme(), "http" | "https") {
                let _ = new_win_app.opener().open_url(target.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()
        .map_err(|e| Error::Message(format!("Could not open Remote Play window: {e}")))?;

    log::write(format!("stream: window opened label={label}"));

    let track_app = app.clone();
    let track_win = window.clone();
    let console_key = id.to_string();
    let last_saved: Mutex<Option<(Instant, WindowBounds)>> = Mutex::new(None);
    window.on_window_event(move |event| {
        let force = matches!(event, WindowEvent::CloseRequested { .. });
        if force || matches!(event, WindowEvent::Resized(_) | WindowEvent::Moved(_)) {
            persist_bounds(&track_app, &track_win, &console_key, &last_saved, force);
        }
    });

    Ok(())
}

fn persist_bounds(
    app: &AppHandle,
    window: &WebviewWindow,
    console_id: &str,
    last_saved: &Mutex<Option<(Instant, WindowBounds)>>,
    force: bool,
) {
    if window.is_fullscreen().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return;
    }
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    let Ok(size) = window.inner_size() else {
        return;
    };
    let logical_size: LogicalSize<f64> = size.to_logical(scale);
    if logical_size.width < 480.0 || logical_size.height < 360.0 {
        return;
    }
    let pos = window
        .outer_position()
        .ok()
        .map(|p| p.to_logical::<f64>(scale))
        .map(|LogicalPosition { x, y }| (x, y));

    let next = WindowBounds {
        width: logical_size.width,
        height: logical_size.height,
        x: pos.map(|(x, _)| x),
        y: pos.map(|(_, y)| y),
    };
    if let Ok(mut guard) = last_saved.lock() {
        if let Some((at, prev)) = *guard {
            if prev == next || (!force && at.elapsed() < BOUNDS_SAVE_INTERVAL) {
                return;
            }
        }
        *guard = Some((Instant::now(), next));
    }
    let state = app.state::<AppState>();
    let mut cfg = state.config();
    cfg.set_stream_bounds(console_id, next);
    let _ = state.save_config(cfg);
}

pub fn update_open_windows_keymap(app: &AppHandle, bindings: &BTreeMap<String, Option<String>>) {
    let Ok(json) = serde_json::to_string(bindings) else {
        return;
    };
    let safe = json.replace('<', "\\u003c");
    let script = format!("window.__greenroomUpdateKeymap?.({safe});");
    for (label, window) in app.webview_windows() {
        if label.starts_with("stream-") {
            let _ = window.eval(&script);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_verified_xbox_and_microsoft_auth_hosts() {
        assert!(is_allowed_stream_url(
            &Url::parse("https://xbox.com/remoteplay").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://www.xbox.com/en-US/remoteplay").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://play.xbox.com/remoteplay").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://login.live.com/oauth20_authorize.srf").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://login.microsoftonline.com/common/oauth2/v2.0/authorize").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://sisu.xboxlive.com/connect/XboxLive").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://fpt.microsoft.com/tags").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://fpt.live.com/?PageId=SI").unwrap()
        ));
        assert!(is_allowed_stream_url(
            &Url::parse("https://df.cfp.microsoft.com/Clear.HTML").unwrap()
        ));
        assert!(is_allowed_stream_url(&Url::parse("about:blank").unwrap()));

        // Support/marketing/external links must open in the system browser instead.
        assert!(!is_allowed_stream_url(
            &Url::parse("https://support.xbox.com/en-US/help").unwrap()
        ));
        assert!(!is_allowed_stream_url(
            &Url::parse("https://www.microsoft.com/en-us").unwrap()
        ));
        assert!(!is_allowed_stream_url(
            &Url::parse("https://example.com/").unwrap()
        ));
        assert!(!is_allowed_stream_url(
            &Url::parse("http://play.xbox.com/remoteplay").unwrap()
        ));

        // Background cookie-sync / store-header / telemetry iframes must be blocked silently.
        assert!(is_silently_blocked_url(
            &Url::parse("https://www.microsoft.com/store/XboxComMsCom3PAdsOptOutCookieSync.html").unwrap()
        ));
        assert!(is_silently_blocked_url(
            &Url::parse("https://www.microsoft.com/store/buy/cartcount").unwrap()
        ));
        assert!(!is_silently_blocked_url(
            &Url::parse("https://support.xbox.com/en-US/help").unwrap()
        ));
    }

    #[test]
    fn builds_safe_labels_and_stream_urls() {
        assert_eq!(window_label("F4000000000000"), "stream-F4000000000000");
        assert_eq!(window_label("abc/def:1"), "stream-abc-def-1");
        assert_eq!(stream_url().unwrap().as_str(), "https://xbox.com/remoteplay");
    }

    #[test]
    fn embeds_bindings_into_init_script() {
        let bindings = BTreeMap::from([("a".into(), Some("Space".into()))]);
        let script = build_init_script(&bindings);
        assert!(script.contains("\"a\":\"Space\""));
        assert!(!script.contains("__BINDINGS_JSON__"));
    }
}
