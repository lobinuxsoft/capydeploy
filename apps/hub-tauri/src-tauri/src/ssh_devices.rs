//! Saved SSH devices (`capydeploy-hub/ssh_devices.json`, 0600).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::{hub_file, set_permissions_0600};

/// A handheld reached over SSH instead of through an Agent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SshDevice {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub user: String,
    /// Private key path; the key itself is never copied or stored.
    pub key_path: String,
    /// Install root on the device; `~` is the device user's real home.
    #[serde(default = "default_install_root")]
    pub install_path: String,
}

fn default_port() -> u16 {
    22
}

fn default_install_root() -> String {
    capydeploy_hub_deploy::DEFAULT_INSTALL_ROOT.into()
}

impl SshDevice {
    pub fn target(&self) -> capydeploy_hub_ssh::SshTarget {
        capydeploy_hub_ssh::SshTarget {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            key_path: expand_home(&self.key_path),
        }
    }

    /// Rejects values that would break the SSH target or the install root.
    pub fn validate(&self) -> Result<(), String> {
        if self.host.trim().is_empty() || self.host.contains(char::is_whitespace) {
            return Err("host is required".into());
        }
        if self.user.trim().is_empty() || self.user.contains(char::is_whitespace) {
            return Err("user is required".into());
        }
        if self.key_path.trim().is_empty() {
            return Err("an SSH private key is required".into());
        }
        let root = self.install_path.trim();
        if !(root.starts_with('/') || root.starts_with("~/")) || root.split('/').any(|p| p == "..")
        {
            return Err("install path must be absolute or start with ~/".into());
        }
        Ok(())
    }
}

/// Expands a leading `~` on the Hub machine (the key lives here, not on the device).
fn expand_home(path: &str) -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    match (path.strip_prefix("~/").or(path.strip_prefix("~\\")), home) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

fn devices_path() -> Result<PathBuf, String> {
    hub_file("ssh_devices.json").ok_or_else(|| "config directory not found".to_string())
}

/// Hub-owned known_hosts: we never write the user's `~/.ssh/known_hosts`.
pub fn known_hosts_path() -> Result<PathBuf, String> {
    hub_file("known_hosts").ok_or_else(|| "config directory not found".to_string())
}

pub fn load() -> Vec<SshDevice> {
    let Ok(path) = devices_path() else {
        return Vec::new();
    };
    match std::fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|e| {
            tracing::warn!("ignoring unreadable ssh_devices.json: {e}");
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

pub fn save(devices: &[SshDevice]) -> Result<(), String> {
    let path = devices_path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("failed to create config dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(devices)
        .map_err(|e| format!("failed to serialize SSH devices: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("failed to save SSH devices: {e}"))?;
    set_permissions_0600(&path);
    Ok(())
}
