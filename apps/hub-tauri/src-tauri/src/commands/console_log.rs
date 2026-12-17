//! Console log Tauri commands.

use tauri::{AppHandle, Emitter, State};

use capydeploy_protocol::constants::MessageType;
use capydeploy_protocol::messages::{SetConsoleLogEnabledRequest, SetConsoleLogFilterRequest};

use crate::state::HubState;

#[tauri::command]
pub async fn set_console_log_filter(
    state: State<'_, HubState>,
    level_mask: u32,
) -> Result<(), String> {
    if let Some(active) = state.ssh.lock().await.as_ref() {
        active.streams.console.set_level_mask(level_mask);
        return Ok(());
    }
    let payload = SetConsoleLogFilterRequest { level_mask };
    state
        .connection_mgr
        .send_request(MessageType::SetConsoleLogFilter, Some(&payload))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_console_log_enabled(
    app: AppHandle,
    state: State<'_, HubState>,
    enabled: bool,
) -> Result<(), String> {
    let ssh_console = state
        .ssh
        .lock()
        .await
        .as_ref()
        .map(|a| std::sync::Arc::clone(&a.streams.console));
    if let Some(console) = ssh_console {
        if enabled {
            console.start().await;
        } else {
            console.stop().await;
        }
        let status = crate::ssh_streams::console_status(&console, console.is_running().await);
        let _ = app.emit("consolelog:status", &status);
        return Ok(());
    }
    let payload = SetConsoleLogEnabledRequest { enabled };
    state
        .connection_mgr
        .send_request(MessageType::SetConsoleLogEnabled, Some(&payload))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}
