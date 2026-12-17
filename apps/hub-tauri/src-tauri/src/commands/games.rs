//! Installed games Tauri commands.

use tauri::State;

use capydeploy_protocol::constants::MessageType;
use capydeploy_protocol::messages::ConfigResponse;

use crate::agent_adapter::GamesAdapter;
use crate::state::HubState;
use crate::types::InstalledGameDto;

#[tauri::command]
pub async fn get_installed_games(
    state: State<'_, HubState>,
    _agent_id: String,
) -> Result<Vec<InstalledGameDto>, String> {
    if let Ok(active) = crate::commands::ssh::active(&state).await {
        let games =
            capydeploy_hub_deploy::ssh_list_games(&active.session, &active.device.install_path)
                .await
                .map_err(|e| e.to_string())?;
        return Ok(games
            .into_iter()
            .map(|g| InstalledGameDto {
                name: g.name,
                path: g.path,
                size: String::new(),
                app_id: Some(g.app_id),
            })
            .collect());
    }

    let connected = state
        .connection_mgr
        .get_connected()
        .await
        .ok_or_else(|| "not connected".to_string())?;

    let mgr = state.connection_mgr.clone();
    let agent_id = connected.agent.info.id.clone();
    let adapter = GamesAdapter::new(mgr, agent_id);

    let games_mgr = capydeploy_hub_games::GamesManager::new(reqwest::Client::new());
    let games = games_mgr
        .get_installed_games(&adapter)
        .await
        .map_err(|e| e.to_string())?;

    Ok(games
        .into_iter()
        .map(|g| InstalledGameDto {
            name: g.name,
            path: g.path,
            size: g.size,
            app_id: if g.app_id == 0 { None } else { Some(g.app_id) },
        })
        .collect())
}

#[tauri::command]
pub async fn delete_game(
    state: State<'_, HubState>,
    _agent_id: String,
    app_id: u32,
) -> Result<(), String> {
    if let Ok(active) = crate::commands::ssh::active(&state).await {
        let game = capydeploy_hub_deploy::ssh_delete_game(
            &active.session,
            &active.device.install_path,
            app_id,
        )
        .await
        .map_err(|e| e.to_string())?;
        capydeploy_hub_deploy::ssh_notify(&active.session, &format!("Removed {}", game.name)).await;
        return Ok(());
    }

    let connected = state
        .connection_mgr
        .get_connected()
        .await
        .ok_or_else(|| "not connected".to_string())?;

    let mgr = state.connection_mgr.clone();
    let agent_id = connected.agent.info.id.clone();
    let adapter = GamesAdapter::new(mgr, agent_id);

    let games_mgr = capydeploy_hub_games::GamesManager::new(reqwest::Client::new());
    games_mgr
        .delete_game(&adapter, app_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn update_game_artwork(
    state: State<'_, HubState>,
    app_id: u32,
    grid: String,
    hero: String,
    logo: String,
    icon: String,
    _game_id: i32,
) -> Result<(), String> {
    if let Ok(active) = crate::commands::ssh::active(&state).await {
        let art = capydeploy_hub_deploy::ArtworkAssignment {
            grid: artwork_source(&grid),
            banner: capydeploy_hub_deploy::ArtworkSource::None,
            hero: artwork_source(&hero),
            logo: artwork_source(&logo),
            icon: artwork_source(&icon),
        };
        return capydeploy_hub_deploy::ssh_update_artwork(&active.session, app_id, &art)
            .await
            .map_err(|e| e.to_string());
    }
    let connected = state
        .connection_mgr
        .get_connected()
        .await
        .ok_or_else(|| "not connected".to_string())?;

    let mgr = state.connection_mgr.clone();
    let agent_id = connected.agent.info.id.clone();
    let adapter = GamesAdapter::new(mgr, agent_id);

    let artwork = capydeploy_hub_games::ArtworkUpdate {
        grid,
        banner: String::new(),
        hero,
        logo,
        icon,
    };

    let games_mgr = capydeploy_hub_games::GamesManager::new(reqwest::Client::new());
    games_mgr
        .update_game_artwork(&adapter, app_id, &artwork)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_agent_install_path(state: State<'_, HubState>) -> Result<String, String> {
    if let Ok(active) = crate::commands::ssh::active(&state).await {
        return Ok(active.device.install_path);
    }
    let mgr = state.connection_mgr.clone();
    let resp = mgr
        .send_request::<()>(MessageType::GetConfig, None)
        .await
        .map_err(|e| e.to_string())?;

    let config: ConfigResponse = resp
        .parse_payload::<ConfigResponse>()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "empty config response".to_string())?;

    Ok(config.install_path)
}

#[tauri::command]
pub async fn set_game_log_wrapper(
    app: tauri::AppHandle,
    state: State<'_, HubState>,
    app_id: u32,
    enabled: bool,
) -> Result<(), String> {
    if let Ok(active) = crate::commands::ssh::active(&state).await {
        capydeploy_hub_deploy::ssh_set_wrapper(&active.session, app_id, enabled)
            .await
            .map_err(|e| e.to_string())?;
        crate::ssh_streams::set_game_log(&app, &active.streams, &active.session, app_id, enabled)
            .await;
        return Ok(());
    }
    let connected = state
        .connection_mgr
        .get_connected()
        .await
        .ok_or_else(|| "not connected".to_string())?;

    let mgr = state.connection_mgr.clone();
    let agent_id = connected.agent.info.id.clone();
    let adapter = GamesAdapter::new(mgr, agent_id);

    let games_mgr = capydeploy_hub_games::GamesManager::new(reqwest::Client::new());
    games_mgr
        .set_game_log_wrapper(&adapter, app_id, enabled)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The frontend's artwork strings: `file://` paths, http(s) URLs, or empty.
fn artwork_source(src: &str) -> capydeploy_hub_deploy::ArtworkSource {
    use capydeploy_hub_deploy::ArtworkSource;
    if let Some(path) = src.strip_prefix("file://") {
        ArtworkSource::Local(path.to_owned())
    } else if src.starts_with("http://") || src.starts_with("https://") {
        ArtworkSource::Remote(src.to_owned())
    } else {
        ArtworkSource::None
    }
}
