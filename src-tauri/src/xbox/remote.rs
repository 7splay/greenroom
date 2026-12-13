//! Remote control through the Xbox cloud (xccs.xboxlive.com), as the Xbox mobile app does it.
//!
//! Request shapes follow xbox-webapi-python's `SmartglassProvider`:
//! - `POST /commands` (contract 4, `skillplatform: RemoteManagement`) with a one-shot command body
//! - `GET /opStatus` (contract 3, `x-xbl-opId`, `x-xbl-deviceId`) for a command's outcome
//! - `GET /lists/installedApps?deviceId=…` (contract 4); we keep games only (no Spotify-style apps)
//!
//! Managing what's installed goes through the same `/commands` endpoint:
//! - `Shell` `UninstallPackage` with the list's `instanceId`, as in OpenXbox xcloud-python /
//!   xcloud-rs (`command_shell_uninstall_package`) and jetibox (`XccsController.deleteApplication`)
//! - `Shell` `InstallPackages` with a comma-separated `bigCatIdList` of Store product ids, as in
//!   OpenXbox xcloud-python / xcloud-rs (`command_shell_install_packages`)
//! - `GET /consoles/{id}/installEvents` (contract 4, `skillplatform: RemoteManagement`) for
//!   in-progress downloads and install status, as in jetibox (`XccsService.installEvents`)
//!
//! The console must have "Remote features" enabled, and be on or in Sleep mode to wake.

use super::consoles::XCCS_HEADERS;
use super::error::{Error, Result};
use super::http::decode;
use super::log;
use super::service::{ApiCall, XboxService};
use super::xal::{int, lenient, many, text};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// One remote session per app run, like the mobile app's SmartGlass session.
fn session_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

/// Buttons accepted by the Shell `InjectKey` command.
pub const KEYS: [&str; 12] = [
    "A", "B", "X", "Y", "Up", "Down", "Left", "Right", "View", "Menu", "Nexus", "Guide",
];

/// A whitelisted remote action from the UI, resolved to (type, command, parameters).
pub fn resolve(action: &str) -> Result<(&'static str, &'static str, Option<Value>)> {
    let resolved = match action {
        "power.wakeUp" => ("Power", "WakeUp", None),
        "power.turnOff" => ("Power", "TurnOff", None),
        "power.reboot" => ("Power", "Reboot", None),
        "audio.mute" => ("Audio", "Mute", None),
        "audio.unmute" => ("Audio", "Unmute", None),
        "audio.volumeUp" => (
            "Audio",
            "Volume",
            Some(json!([{"direction": "Up", "amount": "1"}])),
        ),
        "audio.volumeDown" => (
            "Audio",
            "Volume",
            Some(json!([{"direction": "Down", "amount": "1"}])),
        ),
        "media.play" => ("Media", "Play", None),
        "media.pause" => ("Media", "Pause", None),
        "media.next" => ("Media", "Next", None),
        "media.previous" => ("Media", "Previous", None),
        "shell.home" => ("Shell", "GoHome", None),
        "shell.back" => ("Shell", "GoBack", None),
        other => {
            let key = other
                .strip_prefix("key.")
                .and_then(|k| KEYS.iter().find(|known| **known == k))
                .ok_or_else(|| Error::msg("Unknown remote command."))?;
            ("Shell", "InjectKey", Some(json!([{"keyType": key}])))
        }
    };
    Ok(resolved)
}

/// Console ids from the device list are alphanumeric; refuse anything else.
pub fn valid_device_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Operation ids go into a request header; only GUID-like values are accepted.
pub fn valid_op_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Body of `POST xccs.xboxlive.com/commands`.
pub fn command_body(
    device_id: &str,
    session: &str,
    kind: &str,
    command: &str,
    params: Option<Value>,
) -> Value {
    json!({
        "destination": "Xbox",
        "type": kind,
        "command": command,
        "sessionId": session,
        "sourceId": "com.microsoft.smartglass",
        "parameters": params.unwrap_or_else(|| json!([{}])),
        "linkedXboxId": device_id,
    })
}

/// Store product ids (bigIds such as `9NBLGGH4R315`) are short and alphanumeric.
pub fn valid_product_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Body for launching an installed title by its Store product id.
pub fn launch_body(device_id: &str, session: &str, product_id: &str) -> Result<Value> {
    if !valid_product_id(product_id) {
        return Err(Error::msg("This app can't be launched remotely."));
    }
    Ok(command_body(
        device_id,
        session,
        "Shell",
        "ActivateApplicationWithOneStoreProductId",
        Some(json!([{"oneStoreProductId": product_id}])),
    ))
}

/// installedApps `instanceId` values look like `{storage-guid}#unique-id`.
pub fn valid_instance_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id.contains('#')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "{}#-._!".contains(c))
}

/// jetibox wraps the part after `#` in braces before sending (`{storage}#{unique}`), which is
/// the form the Xbox app sends; ids that already have braces pass through unchanged.
pub fn uninstall_instance(id: &str) -> String {
    match id.split_once('#') {
        Some((storage, unique)) if !unique.starts_with('{') => format!("{storage}#{{{unique}}}"),
        _ => id.to_string(),
    }
}

/// Body for uninstalling one installed package by its installedApps `instanceId`.
pub fn uninstall_body(device_id: &str, session: &str, instance_id: &str) -> Result<Value> {
    if !valid_instance_id(instance_id) {
        return Err(Error::msg("This game can't be uninstalled remotely."));
    }
    Ok(command_body(
        device_id,
        session,
        "Shell",
        "UninstallPackage",
        Some(json!([
            {"instanceId": uninstall_instance(instance_id)},
            {"installEvents": "true"}
        ])),
    ))
}

/// Body for queueing downloads of Store products on the console.
pub fn install_body(device_id: &str, session: &str, product_ids: &[&str]) -> Result<Value> {
    if product_ids.is_empty() || product_ids.len() > 25 || !product_ids.iter().all(|p| valid_product_id(p)) {
        return Err(Error::msg("This game can't be installed remotely."));
    }
    Ok(command_body(
        device_id,
        session,
        "Shell",
        "InstallPackages",
        Some(json!([{"bigCatIdList": product_ids.join(",")}])),
    ))
}

/// Plain-English text for xccs `status.errorCode` values.
pub fn describe_xccs(code: &str) -> String {
    match code {
        "RemoteManagementDisabled" => "Remote features are off on this console. On the Xbox, open Settings › Devices & connections › Remote features and turn on “Enable remote features”.".into(),
        "XboxNotPaired" | "CurrentConsoleNotFound" | "XboxDataNotFound" => {
            "This console isn't reachable from your account. Check it's on, online and signed in to your profile.".into()
        }
        other => format!("The console reported an error ({other})."),
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct XccsStatus {
    #[serde(default, deserialize_with = "text")]
    error_code: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawCommandResponse {
    #[serde(default, deserialize_with = "text")]
    op_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    result: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    status: Option<XccsStatus>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommandSent {
    pub op_id: Option<String>,
}

pub fn parse_command_response(body: &[u8]) -> Result<CommandSent> {
    let raw: RawCommandResponse = decode(body, "xccs command", None)?;
    if let Some(code) = raw
        .status
        .and_then(|s| s.error_code)
        .filter(|c| !c.eq_ignore_ascii_case("OK"))
    {
        return Err(Error::Message(describe_xccs(&code)));
    }
    if raw
        .result
        .as_deref()
        .is_some_and(|r| r.eq_ignore_ascii_case("error"))
    {
        return Err(Error::msg("The console rejected the command."));
    }
    Ok(CommandSent { op_id: raw.op_id })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawOpStatus {
    #[serde(default, deserialize_with = "many")]
    op_status_list: Vec<RawOpNode>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawOpNode {
    #[serde(default, deserialize_with = "text")]
    operation_status: Option<String>,
    #[serde(default, deserialize_with = "text")]
    xccs_error_code: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OperationStatus {
    /// "pending", "succeeded" or "failed".
    pub state: String,
    pub message: Option<String>,
}

pub fn parse_op_status(body: &[u8]) -> Result<OperationStatus> {
    let raw: RawOpStatus = decode(body, "xccs opStatus", None)?;
    let Some(node) = raw.op_status_list.into_iter().next() else {
        return Ok(OperationStatus {
            state: "pending".into(),
            message: None,
        });
    };
    let (state, message) = match node.operation_status.as_deref().unwrap_or("Pending") {
        "Succeeded" => ("succeeded", None),
        "Pending" | "Paused" => ("pending", None),
        "OffConsoleError" => (
            "failed",
            Some(
                "The console is offline. Wake-up only works when it's in Sleep mode, not fully off."
                    .to_string(),
            ),
        ),
        "TimedOut" => ("failed", Some("The console didn't respond in time.".to_string())),
        _ => (
            "failed",
            Some(
                node.xccs_error_code
                    .as_deref()
                    .map(describe_xccs)
                    .unwrap_or_else(|| "The console couldn't run the command.".into()),
            ),
        ),
    };
    Ok(OperationStatus {
        state: state.into(),
        message,
    })
}

#[derive(Deserialize, Default)]
struct RawAppList {
    #[serde(default, deserialize_with = "many")]
    result: Vec<RawApp>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawApp {
    #[serde(default, deserialize_with = "text")]
    one_store_product_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    title_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    name: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    is_game: Option<bool>,
    /// xccs often sends this instead of `isGame` (e.g. "Game", "App", "Durable").
    #[serde(default, deserialize_with = "text")]
    content_type: Option<String>,
    #[serde(default, deserialize_with = "int")]
    size_in_bytes: Option<i64>,
    #[serde(default, deserialize_with = "text")]
    last_active_time: Option<String>,
    #[serde(default, deserialize_with = "text")]
    parent_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    instance_id: Option<String>,
    /// Current xccs responses have no `instanceId`; it's built from these two (as jetibox does).
    #[serde(default, deserialize_with = "text")]
    storage_device_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    unique_id: Option<String>,
}

fn braced(id: &str) -> String {
    if id.starts_with('{') {
        id.to_string()
    } else {
        format!("{{{id}}}")
    }
}

/// `instanceId` when the list sends it, else `{storageDeviceId}#{uniqueId}`.
fn app_instance_id(a: &RawApp) -> Option<String> {
    a.instance_id
        .clone()
        .or_else(|| match (&a.storage_device_id, &a.unique_id) {
            (Some(s), Some(u)) if !s.is_empty() && !u.is_empty() => {
                Some(format!("{}#{}", braced(s), braced(u)))
            }
            _ => None,
        })
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    pub product_id: Option<String>,
    pub title_id: Option<String>,
    pub name: String,
    pub is_game: bool,
    pub size_bytes: Option<i64>,
    pub last_active: Option<String>,
    /// Needed to uninstall; None when the console didn't report one.
    pub instance_id: Option<String>,
}

fn raw_is_game(a: &RawApp) -> bool {
    a.is_game.unwrap_or_else(|| {
        a.content_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("Game"))
    })
}

pub fn parse_installed(body: &[u8]) -> Result<Vec<InstalledApp>> {
    let list: RawAppList = decode(body, "xccs installedApps", None)?;
    let mut apps: Vec<InstalledApp> = list
        .result
        .into_iter()
        // Add-ons/DLC and non-games (YouTube, Spotify, …) stay off the list.
        .filter(|a| a.parent_id.as_deref().is_none_or(str::is_empty) && raw_is_game(a))
        .map(|a| {
            let instance_id = app_instance_id(&a).filter(|i| valid_instance_id(i));
            InstalledApp {
                product_id: a.one_store_product_id.filter(|p| !p.is_empty()),
                title_id: a.title_id,
                name: a
                    .name
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "Unknown".into()),
                is_game: true,
                size_bytes: a.size_in_bytes,
                last_active: a.last_active_time,
                instance_id,
            }
        })
        .collect();
    apps.sort_by(|a, b| {
        b.last_active
            .cmp(&a.last_active)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(apps)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawInstallEventsResponse {
    #[serde(default, alias = "result", deserialize_with = "many")]
    install_events: Vec<RawInstallEvent>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawInstallEvent {
    #[serde(
        default,
        alias = "type",
        alias = "eventType",
        alias = "installEventType",
        deserialize_with = "text"
    )]
    event_type: Option<String>,
    #[serde(default, deserialize_with = "text")]
    event_time: Option<String>,
    #[serde(default, deserialize_with = "text")]
    one_store_product_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    instance_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    title_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    product_name: Option<String>,
    #[serde(default, deserialize_with = "int")]
    total_bytes: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    streamed_bytes: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    ready_to_play_bytes: Option<i64>,
    #[serde(default, deserialize_with = "text")]
    transfer_state: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstallEvent {
    pub event_type: String,
    pub event_time: Option<String>,
    pub product_id: Option<String>,
    pub instance_id: Option<String>,
    pub title_id: Option<String>,
    pub name: String,
    pub total_bytes: Option<i64>,
    pub streamed_bytes: Option<i64>,
    pub ready_to_play_bytes: Option<i64>,
    pub transfer_state: Option<String>,
    pub progress: Option<f64>,
}

pub fn parse_install_events(body: &[u8]) -> Result<Vec<InstallEvent>> {
    let raw: RawInstallEventsResponse = decode(body, "xccs installEvents", None)?;
    let mut events: Vec<InstallEvent> = raw
        .install_events
        .into_iter()
        .filter_map(|e| {
            let name = e.product_name.filter(|n| !n.is_empty())?;
            let total = e.total_bytes.filter(|&b| b > 0);
            let streamed = e.streamed_bytes.filter(|&b| b >= 0);
            let ready = e.ready_to_play_bytes.filter(|&b| b > 0);
            let progress = match (streamed, total) {
                (Some(done), Some(all)) => Some((done as f64 / all as f64).clamp(0.0, 1.0)),
                _ => None,
            };
            let event_type = e
                .event_type
                .filter(|t| !t.is_empty())
                .or_else(|| e.transfer_state.clone().filter(|t| !t.is_empty()))
                .unwrap_or_else(|| "InstallStarted".into());
            Some(InstallEvent {
                event_type,
                event_time: e.event_time.filter(|t| !t.is_empty()),
                product_id: e.one_store_product_id.filter(|p| !p.is_empty()),
                instance_id: e.instance_id.filter(|i| valid_instance_id(i)),
                title_id: e.title_id.filter(|t| !t.is_empty()),
                name,
                total_bytes: total,
                streamed_bytes: streamed,
                ready_to_play_bytes: ready,
                transfer_state: e.transfer_state.filter(|t| !t.is_empty()),
                progress,
            })
        })
        .collect();
    events.sort_by(|a, b| b.event_time.cmp(&a.event_time));
    Ok(events)
}

impl XboxService {
    pub async fn remote_command(&self, device_id: &str, action: &str) -> Result<CommandSent> {
        if !valid_device_id(device_id) {
            return Err(Error::msg("Unknown console."));
        }
        let (kind, command, params) = resolve(action)?;
        let body = command_body(device_id, session_id(), kind, command, params);
        self.send_command(&body, &format!("xccs {kind}.{command}")).await
    }

    pub async fn launch_app(&self, device_id: &str, product_id: &str) -> Result<CommandSent> {
        if !valid_device_id(device_id) {
            return Err(Error::msg("Unknown console."));
        }
        let body = launch_body(device_id, session_id(), product_id)?;
        self.send_command(&body, "xccs Shell.Activate").await
    }

    pub async fn uninstall_app(&self, device_id: &str, instance_id: &str) -> Result<CommandSent> {
        if !valid_device_id(device_id) {
            return Err(Error::msg("Unknown console."));
        }
        let body = uninstall_body(device_id, session_id(), instance_id)?;
        self.send_command(&body, "xccs Shell.UninstallPackage").await
    }

    pub async fn install_app(&self, device_id: &str, product_id: &str) -> Result<CommandSent> {
        if !valid_device_id(device_id) {
            return Err(Error::msg("Unknown console."));
        }
        let body = install_body(device_id, session_id(), &[product_id])?;
        self.send_command(&body, "xccs Shell.InstallPackages").await
    }

    async fn send_command(&self, body: &Value, step: &str) -> Result<CommandSent> {
        let make = |_: &super::xal::Session| body.clone();
        let data = self
            .api(ApiCall {
                step,
                method: reqwest::Method::POST,
                version: "4",
                url: &|_| "https://xccs.xboxlive.com/commands".into(),
                body: Some(&make),
                extra_headers: &XCCS_HEADERS,
            })
            .await?;
        let sent = parse_command_response(&data)?;
        log::write(format!("{step}: accepted opId={}", sent.op_id.is_some()));
        Ok(sent)
    }

    pub async fn op_status(&self, device_id: &str, op_id: &str) -> Result<OperationStatus> {
        if !valid_device_id(device_id) || !valid_op_id(op_id) {
            return Err(Error::msg("Unknown operation."));
        }
        let headers = [("x-xbl-opId", op_id), ("x-xbl-deviceId", device_id)];
        let data = self
            .api(ApiCall {
                step: "xccs opStatus",
                method: reqwest::Method::GET,
                version: "3",
                url: &|_| "https://xccs.xboxlive.com/opStatus".into(),
                body: None,
                extra_headers: &headers,
            })
            .await?;
        parse_op_status(&data)
    }

    pub async fn installed_apps(&self, device_id: &str) -> Result<Vec<InstalledApp>> {
        if !valid_device_id(device_id) {
            return Err(Error::msg("Unknown console."));
        }
        let data = self
            .api(ApiCall {
                step: "xccs installedApps",
                method: reqwest::Method::GET,
                version: "4",
                url: &|_| format!("https://xccs.xboxlive.com/lists/installedApps?deviceId={device_id}"),
                body: None,
                extra_headers: &XCCS_HEADERS,
            })
            .await?;
        let apps = parse_installed(&data)?;
        log::write(format!("xccs installedApps: count={}", apps.len()));
        Ok(apps)
    }

    pub async fn install_events(&self, device_id: &str) -> Result<Vec<InstallEvent>> {
        if !valid_device_id(device_id) {
            return Err(Error::msg("Unknown console."));
        }
        let data = self
            .api(ApiCall {
                step: "xccs installEvents",
                method: reqwest::Method::GET,
                version: "4",
                url: &|_| format!("https://xccs.xboxlive.com/consoles/{device_id}/installEvents"),
                body: None,
                extra_headers: &XCCS_HEADERS,
            })
            .await?;
        let events = parse_install_events(&data)?;
        log::write(format!("xccs installEvents: count={}", events.len()));
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_body_matches_smartglass_provider() {
        let body = command_body("F4001", "sess", "Power", "WakeUp", None);
        assert_eq!(
            body,
            json!({
                "destination": "Xbox",
                "type": "Power",
                "command": "WakeUp",
                "sessionId": "sess",
                "sourceId": "com.microsoft.smartglass",
                "parameters": [{}],
                "linkedXboxId": "F4001",
            })
        );
    }

    #[test]
    fn resolves_whitelisted_actions_only() {
        assert_eq!(resolve("power.turnOff").unwrap().1, "TurnOff");
        let (kind, command, params) = resolve("key.A").unwrap();
        assert_eq!((kind, command), ("Shell", "InjectKey"));
        assert_eq!(params.unwrap(), json!([{"keyType": "A"}]));
        assert_eq!(resolve("key.Nexus").unwrap().2.unwrap()[0]["keyType"], "Nexus");
        let (_, command, params) = resolve("audio.volumeDown").unwrap();
        assert_eq!(command, "Volume");
        assert_eq!(params.unwrap(), json!([{"direction": "Down", "amount": "1"}]));
        assert_eq!(resolve("media.play").unwrap().1, "Play");
        assert!(resolve("key.Start").is_err());
        assert!(resolve("Power.WakeUp").is_err());
        assert!(resolve("").is_err());
    }

    #[test]
    fn launch_body_and_ids_are_validated() {
        let body = launch_body("F4001", "s", "9NBLGGH4R315").unwrap();
        assert_eq!(body["command"], "ActivateApplicationWithOneStoreProductId");
        assert_eq!(body["parameters"][0]["oneStoreProductId"], "9NBLGGH4R315");
        assert!(launch_body("F4001", "s", "../x").is_err());
        assert!(valid_device_id("FD00ABC123"));
        assert!(!valid_device_id("abc/def"));
        assert!(!valid_device_id(""));
        assert!(valid_op_id("0f1e2d3c-aaaa-bbbb-cccc-1234567890ab"));
        assert!(!valid_op_id(""));
        assert!(!valid_op_id("op\r\nx-evil: 1"));
    }

    #[test]
    fn uninstall_body_matches_xbox_app() {
        let body = uninstall_body(
            "F4001",
            "s",
            "{A89ECE52-7E8E-444F-BBD0-C68B76C2ECA4}#AC093B66-C37C-4F95-BD9B-1817C789E41F",
        )
        .unwrap();
        assert_eq!(body["type"], "Shell");
        assert_eq!(body["command"], "UninstallPackage");
        assert_eq!(body["linkedXboxId"], "F4001");
        assert_eq!(
            body["parameters"],
            json!([
                {"instanceId": "{A89ECE52-7E8E-444F-BBD0-C68B76C2ECA4}#{AC093B66-C37C-4F95-BD9B-1817C789E41F}"},
                {"installEvents": "true"}
            ])
        );
        assert_eq!(uninstall_instance("{A}#{B}"), "{A}#{B}");
        assert!(uninstall_body("F4001", "s", "").is_err());
        assert!(uninstall_body("F4001", "s", "no-hash").is_err());
        assert!(uninstall_body("F4001", "s", "{A}#B\r\nx").is_err());
    }

    #[test]
    fn install_body_lists_product_ids() {
        let body = install_body("F4001", "s", &["9NBLGGH4R315"]).unwrap();
        assert_eq!(body["type"], "Shell");
        assert_eq!(body["command"], "InstallPackages");
        assert_eq!(body["parameters"], json!([{"bigCatIdList": "9NBLGGH4R315"}]));
        let two = install_body("F4001", "s", &["9A", "9B"]).unwrap();
        assert_eq!(two["parameters"][0]["bigCatIdList"], "9A,9B");
        assert!(install_body("F4001", "s", &[]).is_err());
        assert!(install_body("F4001", "s", &["9A,9B"]).is_err());
        assert!(install_body("F4001", "s", &["../x"]).is_err());
    }

    #[test]
    fn command_responses_and_errors() {
        let ok = br#"{"result":null,"uiText":null,"destination":{"id":"F4"},"userInfo":null,"opId":"op-1","status":{"errorCode":"OK","errorMessage":null}}"#;
        assert_eq!(parse_command_response(ok).unwrap().op_id.as_deref(), Some("op-1"));
        let disabled = br#"{"status":{"errorCode":"RemoteManagementDisabled"}}"#;
        assert!(parse_command_response(disabled)
            .unwrap_err()
            .to_string()
            .contains("Enable remote features"));
    }

    #[test]
    fn op_status_states() {
        let done = br#"{"opStatusList":[{"operationStatus":"Succeeded","opId":"o","succeeded":true}],"status":{"errorCode":"OK"}}"#;
        assert_eq!(parse_op_status(done).unwrap().state, "succeeded");
        let off = br#"{"opStatusList":[{"operationStatus":"OffConsoleError"}]}"#;
        let status = parse_op_status(off).unwrap();
        assert_eq!(status.state, "failed");
        assert!(status.message.unwrap().contains("offline"));
        assert_eq!(parse_op_status(b"{}").unwrap().state, "pending");
    }

    #[test]
    fn installed_apps_skip_addons_and_sort_recent_first() {
        let body = br#"{"result":[
            {"oneStoreProductId":"9A","titleId":1,"name":"Old","contentType":"Game","lastActiveTime":"2026-01-01T00:00:00Z","sizeInBytes":"1000","instanceId":"{A89ECE52-7E8E-444F-BBD0-C68B76C2ECA4}#AC093B66-C37C-4F95-BD9B-1817C789E41F"},
            {"oneStoreProductId":"9B","titleId":2,"name":"New","isGame":true,"contentType":"Game","lastActiveTime":"2026-06-01T00:00:00Z"},
            {"oneStoreProductId":"9D","titleId":3,"name":"YouTube","contentType":"App","lastActiveTime":"2026-03-01T00:00:00Z"},
            {"oneStoreProductId":"9C","name":"DLC","contentType":"Durable","parentId":"9A"}
        ],"status":{"errorCode":"OK"}}"#;
        let apps = parse_installed(body).unwrap();
        assert_eq!(
            apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["New", "Old"]
        );
        assert!(apps.iter().all(|a| a.is_game));
        assert_eq!(apps[1].size_bytes, Some(1000));
        assert_eq!(
            apps[1].instance_id.as_deref(),
            Some("{A89ECE52-7E8E-444F-BBD0-C68B76C2ECA4}#AC093B66-C37C-4F95-BD9B-1817C789E41F")
        );
        assert_eq!(apps[0].instance_id, None);
    }

    #[test]
    fn instance_id_from_storage_and_unique() {
        let a: RawApp = serde_json::from_value(serde_json::json!({
            "storageDeviceId": "A89ECE52-7E8E-444F-BBD0-C68B76C2ECA4",
            "uniqueId": "AC093B66-C37C-4F95-BD9B-1817C789E41F"
        }))
        .unwrap();
        let id = app_instance_id(&a).unwrap();
        assert_eq!(
            id,
            "{A89ECE52-7E8E-444F-BBD0-C68B76C2ECA4}#{AC093B66-C37C-4F95-BD9B-1817C789E41F}"
        );
        assert!(valid_instance_id(&id));
    }

    #[test]
    fn install_events_parse_progress_and_uninstall_entries() {
        // Trimmed live xccs /consoles/{id}/installEvents response shape.
        let body = br#"{"status":{"errorCode":"OK","errorMessage":null},"installEvents":[
            {
                "eventType":"InstallStarted",
                "eventTime":"2026-12-13T04:00:00Z",
                "hResult":0,
                "oneStoreProductId":"9NP1P1WFS0LB",
                "instanceId":"{S}#{U1}",
                "titleId":2043073184,
                "productName":"Halo Infinite",
                "totalBytes":50000000000,
                "streamedBytes":25000000000,
                "readyToPlayBytes":15000000000,
                "streamedReadyToPlayBytes":15000000000,
                "transferState":"Downloading"
            },
            {
                "eventType":"UninstallCompleted",
                "eventTime":"2026-12-13T03:00:00Z",
                "oneStoreProductId":"9NOLD",
                "instanceId":"{S}#{U2}",
                "titleId":"12345",
                "productName":"Old Game"
            },
            {
                "productName":""
            }
        ]}"#;
        let events = parse_install_events(body).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].name, "Halo Infinite");
        assert_eq!(events[0].event_type, "InstallStarted");
        assert_eq!(events[0].product_id.as_deref(), Some("9NP1P1WFS0LB"));
        assert_eq!(events[0].title_id.as_deref(), Some("2043073184"));
        assert_eq!(events[0].transfer_state.as_deref(), Some("Downloading"));
        assert_eq!(events[0].progress, Some(0.5));
        assert_eq!(events[1].name, "Old Game");
        assert_eq!(events[1].event_type, "UninstallCompleted");
        assert_eq!(events[1].progress, None);
        // Also accept legacy "result" wrapper.
        let legacy = br#"{"result":[{"type":"InstallStarted","productName":"Legacy"}]}"#;
        assert_eq!(parse_install_events(legacy).unwrap().len(), 1);
    }
}
