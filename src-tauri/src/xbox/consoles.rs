//! Consoles linked to the account (xccs device list, contract 4, `skillplatform: RemoteManagement`;
//! xbox-webapi-python `SmartglassProvider.get_console_list`).

use super::error::Result;
use super::http::decode;
use super::log;
use super::service::{ApiCall, XboxService};
use super::xal::{int, lenient, many, text};
use serde::{Deserialize, Serialize};

pub(crate) const XCCS_HEADERS: [(&str, &str); 1] = [("skillplatform", "RemoteManagement")];

#[derive(Deserialize, Default)]
struct DeviceList {
    #[serde(default, deserialize_with = "many")]
    result: Vec<RawConsole>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawConsole {
    #[serde(default, deserialize_with = "text")]
    id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    console_type: Option<String>,
    #[serde(default, deserialize_with = "text")]
    power_state: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    console_streaming_enabled: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    remote_management_enabled: Option<bool>,
    #[serde(default, deserialize_with = "many")]
    storage_devices: Vec<RawStorage>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawStorage {
    #[serde(default, deserialize_with = "text")]
    storage_device_name: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    is_default: Option<bool>,
    #[serde(default, deserialize_with = "int")]
    free_space_bytes: Option<i64>,
    #[serde(default, deserialize_with = "int")]
    total_space_bytes: Option<i64>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    pub name: String,
    pub is_default: bool,
    pub free_bytes: Option<i64>,
    pub total_bytes: Option<i64>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Console {
    pub id: String,
    pub name: String,
    pub model: String,
    pub power_state: Option<String>,
    pub streaming_enabled: bool,
    pub remote_management_enabled: bool,
    pub storage: Vec<Storage>,
}

/// Friendly model name for xccs consoleType values.
pub fn model_name(kind: Option<&str>) -> String {
    match kind.unwrap_or_default() {
        "XboxSeriesX" => "Xbox Series X",
        "XboxSeriesS" => "Xbox Series S",
        "XboxOneX" => "Xbox One X",
        "XboxOneS" => "Xbox One S",
        "XboxOne" => "Xbox One",
        "" => "Xbox",
        other => return other.to_string(),
    }
    .to_string()
}

pub fn parse_consoles(body: &[u8]) -> Result<Vec<Console>> {
    let list: DeviceList = decode(body, "xccs devices", None)?;
    Ok(list
        .result
        .into_iter()
        .filter_map(|c| {
            Some(Console {
                id: c.id?,
                name: c.name.filter(|n| !n.is_empty()).unwrap_or_else(|| "Xbox".into()),
                model: model_name(c.console_type.as_deref()),
                power_state: c.power_state,
                streaming_enabled: c.console_streaming_enabled.unwrap_or(false),
                remote_management_enabled: c.remote_management_enabled.unwrap_or(false),
                storage: c
                    .storage_devices
                    .into_iter()
                    .map(|s| Storage {
                        name: s.storage_device_name.unwrap_or_else(|| "Storage".into()),
                        is_default: s.is_default.unwrap_or(false),
                        free_bytes: s.free_space_bytes,
                        total_bytes: s.total_space_bytes,
                    })
                    .collect(),
            })
        })
        .collect())
}

impl XboxService {
    pub async fn consoles(&self) -> Result<Vec<Console>> {
        let data = self
            .api(ApiCall {
                step: "xccs devices",
                method: reqwest::Method::GET,
                version: "4",
                url: &|_| {
                    "https://xccs.xboxlive.com/lists/devices?queryCurrentDevice=false&includeStorageDevices=true"
                        .into()
                },
                body: None,
                extra_headers: &XCCS_HEADERS,
            })
            .await?;
        let consoles = parse_consoles(&data)?;
        log::write(format!(
            "xccs: consoles={} models={:?}",
            consoles.len(),
            consoles.iter().map(|c| c.model.as_str()).collect::<Vec<_>>()
        ));
        Ok(consoles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_device_list() {
        let body = br#"{"status":{"errorCode":"OK"},"result":[
            {"id":"F4000000000000","name":"Living room","consoleType":"XboxSeriesX","powerState":"ConnectedStandby",
             "consoleStreamingEnabled":true,"remoteManagementEnabled":true,
             "storageDevices":[{"storageDeviceName":"Internal","isDefault":true,"freeSpaceBytes":1000,"totalSpaceBytes":"4000"}]},
            {"name":"no id"},
            {"id":"F5","consoleType":"XboxOneS"}
        ]}"#;
        let consoles = parse_consoles(body).unwrap();
        assert_eq!(consoles.len(), 2);
        assert_eq!(consoles[0].model, "Xbox Series X");
        assert_eq!(consoles[0].storage[0].total_bytes, Some(4000));
        assert!(consoles[0].streaming_enabled);
        assert_eq!(consoles[1].name, "Xbox");
        assert_eq!(consoles[1].model, "Xbox One S");
        assert!(parse_consoles(b"{}").unwrap().is_empty());
    }
}
