//! SSH device Tauri commands: saved devices, host trust, connection.

use serde::Serialize;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use capydeploy_hub_ssh::{SshError, SshSession};

use crate::ssh_devices::{self, SshDevice};
use crate::state::{ActiveSsh, HubState};

/// Outcome of a connect attempt the UI must react to.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum SshConnectDto {
    Connected,
    /// First contact: show the fingerprint and ask the user to confirm it.
    UnknownHost {
        fingerprint: String,
    },
    /// The key changed since it was trusted: refuse and warn.
    HostKeyChanged {
        fingerprint: String,
    },
}

/// Currently selected SSH device, if any.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshStatusDto {
    pub id: String,
    pub name: String,
    pub host: String,
}

#[tauri::command]
pub async fn get_ssh_devices() -> Result<Vec<SshDevice>, String> {
    Ok(ssh_devices::load())
}

#[tauri::command]
pub async fn save_ssh_device(mut device: SshDevice) -> Result<SshDevice, String> {
    device.validate()?;
    if device.id.is_empty() {
        device.id = uuid::Uuid::new_v4().to_string();
    }
    let mut devices = ssh_devices::load();
    match devices.iter_mut().find(|d| d.id == device.id) {
        Some(existing) => *existing = device.clone(),
        None => devices.push(device.clone()),
    }
    ssh_devices::save(&devices)?;
    Ok(device)
}

#[tauri::command]
pub async fn remove_ssh_device(state: State<'_, HubState>, id: String) -> Result<(), String> {
    let mut active = state.ssh.lock().await;
    if active.as_ref().is_some_and(|a| a.device.id == id)
        && let Some(a) = active.take()
    {
        a.close().await;
    }
    drop(active);
    let mut devices = ssh_devices::load();
    devices.retain(|d| d.id != id);
    ssh_devices::save(&devices)
}

#[tauri::command]
pub async fn connect_ssh_device(
    app: AppHandle,
    state: State<'_, HubState>,
    id: String,
    passphrase: Option<String>,
) -> Result<SshConnectDto, String> {
    open(&app, &state, &id, passphrase, None).await
}

/// Records the host key the user confirmed, then connects.
#[tauri::command]
pub async fn trust_ssh_host(
    app: AppHandle,
    state: State<'_, HubState>,
    id: String,
    fingerprint: String,
    passphrase: Option<String>,
) -> Result<SshConnectDto, String> {
    open(&app, &state, &id, passphrase, Some(fingerprint)).await
}

#[tauri::command]
pub async fn disconnect_ssh_device(state: State<'_, HubState>) -> Result<(), String> {
    if let Some(active) = state.ssh.lock().await.take() {
        active.close().await;
    }
    Ok(())
}

#[tauri::command]
pub async fn get_ssh_status(state: State<'_, HubState>) -> Result<Option<SshStatusDto>, String> {
    Ok(state.ssh.lock().await.as_ref().map(|a| SshStatusDto {
        id: a.device.id.clone(),
        name: a.device.name.clone(),
        host: a.device.host.clone(),
    }))
}

/// What the device's Steam needs before a deploy can create shortcuts.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshSteamStateDto {
    pub steam_running: bool,
    pub debugger_enabled: bool,
}

#[tauri::command]
pub async fn get_ssh_steam_state(state: State<'_, HubState>) -> Result<SshSteamStateDto, String> {
    let session = active(&state).await?.session;
    let layout = session.steam_layout().await.map_err(|e| e.to_string())?;
    Ok(SshSteamStateDto {
        steam_running: session.steam_running().await.map_err(|e| e.to_string())?,
        debugger_enabled: session
            .cef_debug_enabled(&layout)
            .await
            .map_err(|e| e.to_string())?,
    })
}

/// Creates Steam's debug file on the device. The user restarts Steam afterwards.
#[tauri::command]
pub async fn enable_ssh_cef_debug(state: State<'_, HubState>) -> Result<(), String> {
    let active = active(&state).await?;
    capydeploy_hub_deploy::enable_cef_debug(&active.session)
        .await
        .map_err(|e| e.to_string())
}

/// The selected SSH device, or an error when none is connected.
pub async fn active(state: &HubState) -> Result<ActiveSsh, String> {
    state
        .ssh
        .lock()
        .await
        .clone()
        .ok_or_else(|| "no SSH device connected".to_string())
}

async fn open(
    app: &AppHandle,
    state: &HubState,
    id: &str,
    passphrase: Option<String>,
    fingerprint: Option<String>,
) -> Result<SshConnectDto, String> {
    let device = ssh_devices::load()
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| format!("SSH device '{id}' not found"))?;
    let known_hosts = ssh_devices::known_hosts_path()?;
    let target = device.target();
    let pass = passphrase.as_deref().filter(|p| !p.is_empty());

    let result = match fingerprint {
        Some(fp) => SshSession::trust(&target, &known_hosts, pass, &fp).await,
        None => SshSession::connect(&target, &known_hosts, pass).await,
    };
    let session = match result {
        Ok(s) => s,
        Err(SshError::UnknownHost { fingerprint, .. }) => {
            return Ok(SshConnectDto::UnknownHost { fingerprint });
        }
        Err(SshError::HostKeyChanged { fingerprint, .. }) => {
            return Ok(SshConnectDto::HostKeyChanged { fingerprint });
        }
        Err(e) => return Err(e.to_string()),
    };

    // One deploy target at a time: SSH replaces any Agent connection.
    state.connection_mgr.disconnect_agent().await;
    let hub_name = state.config.lock().await.name.clone();
    let notifier = session.clone();
    tokio::spawn(async move {
        capydeploy_hub_deploy::ssh_notify(
            &notifier,
            &format!("Connected from {hub_name} over SSH"),
        )
        .await;
    });
    let streams = crate::ssh_streams::spawn(app.clone(), device.id.clone(), session.clone()).await;
    tokio::spawn(start_steam(
        app.clone(),
        session.clone(),
        Arc::clone(&streams.console),
    ));
    let active = ActiveSsh {
        device,
        session,
        streams,
    };
    if let Some(previous) = state.ssh.lock().await.replace(active) {
        previous.close().await;
    }
    Ok(SshConnectDto::Connected)
}

/// Starts a closed Steam (desktop sessions only) so the device is usable
/// without touching it, then restarts the console stream that gave up waiting.
async fn start_steam(
    app: AppHandle,
    session: SshSession,
    console: Arc<capydeploy_console_log::Collector>,
) {
    match capydeploy_hub_deploy::ensure_steam_running(&session).await {
        Ok(false) => return,
        Ok(true) => {
            console.start().await;
            let _ = app.emit(
                "consolelog:status",
                crate::ssh_streams::console_status(&console, true),
            );
        }
        Err(e) => tracing::warn!("failed to start Steam on the SSH device: {e}"),
    }
    let _ = app.emit("ssh:steam-changed", ());
}
