//! Settings and hub info Tauri commands.

use tauri::State;

use crate::state::HubState;
use crate::types::{HubInfoDto, VersionInfoDto};

#[tauri::command]
pub async fn get_version() -> Result<VersionInfoDto, String> {
    Ok(VersionInfoDto {
        version: env!("CAPYDEPLOY_VERSION").into(),
        commit: option_env!("CAPYDEPLOY_COMMIT").unwrap_or("dev").into(),
        build_date: option_env!("CAPYDEPLOY_BUILD_DATE").unwrap_or("").into(),
    })
}

#[tauri::command]
pub async fn get_hub_info(state: State<'_, HubState>) -> Result<HubInfoDto, String> {
    let cfg = state.config.lock().await;
    Ok(HubInfoDto {
        id: cfg.hub_id.clone(),
        name: cfg.name.clone(),
        platform: std::env::consts::OS.into(),
    })
}

#[tauri::command]
pub async fn set_hub_name(state: State<'_, HubState>, name: String) -> Result<(), String> {
    let mut cfg = state.config.lock().await;
    cfg.name = name;
    cfg.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_steamgriddb_api_key(state: State<'_, HubState>) -> Result<String, String> {
    let cfg = state.config.lock().await;
    Ok(cfg.steamgriddb_api_key.clone())
}

#[tauri::command]
pub async fn set_steamgriddb_api_key(
    state: State<'_, HubState>,
    key: String,
) -> Result<(), String> {
    let mut cfg = state.config.lock().await;
    cfg.steamgriddb_api_key = key;
    cfg.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_game_log_directory(state: State<'_, HubState>) -> Result<String, String> {
    let cfg = state.config.lock().await;
    Ok(cfg.game_log_dir.clone())
}

#[tauri::command]
pub async fn set_game_log_directory(
    state: State<'_, HubState>,
    path: String,
) -> Result<(), String> {
    let mut cfg = state.config.lock().await;
    cfg.game_log_dir = path;
    cfg.save().map_err(|e| e.to_string())
}
