//! Tauri commands shared by the Hub and the Agent.
//!
//! Register with `.manage(UpdateState::new(App::Hub, version))` and
//! `capydeploy_updater::tauri_commands::{check_for_update, install_update}`.
//! Progress is emitted as `update:progress` events.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Mutex;

use crate::{App, UpdateInfo, Updater};

/// Event carrying [`ProgressDto`] while an update downloads.
pub const PROGRESS_EVENT: &str = "update:progress";

/// Managed state holding the updater and the last update found.
pub struct UpdateState {
    updater: Updater,
    pending: Mutex<Option<UpdateInfo>>,
    installing: AtomicBool,
}

impl UpdateState {
    pub fn new(app: App, current_version: &str) -> Self {
        Self {
            updater: Updater::new(app, current_version),
            pending: Mutex::new(None),
            installing: AtomicBool::new(false),
        }
    }
}

/// Result of an update check, as seen by the frontend.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusDto {
    pub current_version: String,
    /// False when this build cannot update itself (dev build, unsupported
    /// OS, turned off by env var).
    pub supported: bool,
    pub install_method: Option<String>,
    pub unsupported_reason: Option<String>,
    pub update: Option<UpdateInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressDto {
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[tauri::command]
pub async fn check_for_update(state: State<'_, UpdateState>) -> Result<UpdateStatusDto, String> {
    let updater = &state.updater;
    let current_version = updater.current_version().to_owned();
    let target = match updater.target() {
        Ok(t) => t,
        Err(reason) => {
            return Ok(UpdateStatusDto {
                current_version,
                supported: false,
                install_method: None,
                unsupported_reason: Some(reason.to_owned()),
                update: None,
            });
        }
    };

    let update = updater.check().await.map_err(|e| {
        tracing::warn!("update check failed: {e}");
        e.to_string()
    })?;
    if let Some(info) = &update {
        tracing::info!(latest = %info.latest_version, "update available");
    }
    *state.pending.lock().await = update.clone();

    Ok(UpdateStatusDto {
        current_version,
        supported: true,
        install_method: Some(target.method().to_owned()),
        unsupported_reason: None,
        update,
    })
}

/// Installs the update found by the last check, then restarts the app.
#[tauri::command]
pub async fn install_update(app: AppHandle, state: State<'_, UpdateState>) -> Result<(), String> {
    if state.installing.swap(true, Ordering::SeqCst) {
        return Err("an update is already being installed".into());
    }
    let result = run_install(&app, &state).await;
    if result.is_err() {
        state.installing.store(false, Ordering::SeqCst);
    }
    result
}

async fn run_install(app: &AppHandle, state: &UpdateState) -> Result<(), String> {
    let info = state
        .pending
        .lock()
        .await
        .clone()
        .ok_or("no update available; check again first")?;

    tracing::info!(to = %info.latest_version, asset = %info.asset_name, "installing update");
    let emitter = app.clone();
    let last = std::sync::atomic::AtomicU64::new(0);
    let progress = move |downloaded: u64, total: Option<u64>| {
        // Emit at most every 256 KiB plus the final chunk.
        let prev = last.load(Ordering::Relaxed);
        if downloaded == 0 || downloaded - prev >= 256 * 1024 || Some(downloaded) == total {
            last.store(downloaded, Ordering::Relaxed);
            let _ = emitter.emit(PROGRESS_EVENT, ProgressDto { downloaded, total });
        }
    };

    state.updater.install(&info, &progress).await.map_err(|e| {
        tracing::error!("update failed: {e}");
        e.to_string()
    })?;

    tracing::info!("update installed, restarting");
    state.updater.relaunch().map_err(|e| {
        tracing::error!("relaunch failed: {e}");
        format!(
            "updated to {}, but could not restart: {e}. Please reopen the app.",
            info.latest_version
        )
    })?;
    app.exit(0);
    Ok(())
}
