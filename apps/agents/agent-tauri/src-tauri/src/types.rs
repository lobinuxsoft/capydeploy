//! DTOs for frontend communication.
//!
//! These structs use `#[serde(rename_all = "camelCase")]` to match
//! the JSON shapes that the Svelte frontend expects (originally from Go).

use serde::{Deserialize, Serialize};

/// Agent status sent to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatusDto {
    pub running: bool,
    pub name: String,
    pub platform: String,
    pub version: String,
    pub port: u16,
    pub ips: Vec<String>,
    pub accept_connections: bool,
    pub connected_hub: Option<ConnectedHubDto>,
    pub telemetry_enabled: bool,
    pub telemetry_interval: i32,
    pub console_log_enabled: bool,
}

/// Connected Hub info for the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectedHubDto {
    pub id: String,
    pub name: String,
    pub ip: String,
}

/// Authorized Hub info for the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizedHubDto {
    pub id: String,
    pub name: String,
    pub paired_at: String,
    pub last_seen: String,
}

/// Version info DTO.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfoDto {
    pub version: String,
    pub commit: String,
    pub build_date: String,
}

/// Prefilled GitHub issue shown by "Report a problem".
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueReportDto {
    /// What the form's "Environment" field will say.
    pub environment: String,
    /// Bug form with that text filled in; opened in the browser.
    pub url: String,
    /// How to report a vulnerability in private.
    pub security_url: String,
}

impl From<capydeploy_issue_report::Report> for IssueReportDto {
    fn from(report: capydeploy_issue_report::Report) -> Self {
        Self {
            environment: report.environment,
            url: report.url,
            security_url: capydeploy_issue_report::SECURITY_URL.into(),
        }
    }
}

/// Steam user info for the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteamUserDto {
    pub id: String,
    pub name: String,
}

/// Shortcut info for the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutDto {
    pub app_id: u32,
    pub name: String,
    pub exe: String,
    pub start_dir: String,
}

/// Operation event for the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationEventDto {
    #[serde(rename = "type")]
    pub event_type: String,
    pub status: String,
    pub game_name: String,
    pub progress: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}
