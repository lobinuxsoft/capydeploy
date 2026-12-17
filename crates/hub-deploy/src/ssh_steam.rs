//! Steam on an SSH device: readiness checks, `shortcuts.vdf`, list and delete.

use std::time::Duration;

use capydeploy_hub_ssh::{Sftp, SshSession, SteamLayout, Tunnel, is_within};
use capydeploy_steam::CefClient;
use capydeploy_steam::vdf_tree;

use crate::DeployError;
use crate::ssh::{READY_TIMEOUT, ssh_err, steam_err};

/// Steam's CEF debugger port on the target; only ever reached through the tunnel.
const CEF_PORT: u16 = 8080;

/// Same backoff as the Decky plugin: Steam flushes new shortcuts to disk late.
const ICON_RETRIES: u32 = 5;
const ICON_RETRY_BASE: Duration = Duration::from_secs(1);

/// shortcuts.vdf is a few KB; anything huge is not one.
const MAX_VDF_BYTES: u64 = 16 * 1024 * 1024;

/// A live tunnel to a Steam whose `SteamClient.Apps` answers.
pub(crate) struct SteamReady {
    pub layout: SteamLayout,
    pub tunnel: Tunnel,
}

/// A shortcut CapyDeploy installed on an SSH device.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshGame {
    pub app_id: u32,
    pub name: String,
    pub path: String,
}

/// Checks Steam is open with its debugger on, then tunnels to it.
pub(crate) async fn connect_steam(session: &SshSession) -> Result<SteamReady, DeployError> {
    let layout = session.steam_layout().await.map_err(ssh_err)?;
    if !session.cef_debug_enabled(&layout).await.map_err(ssh_err)? {
        return Err(DeployError::CefDisabled);
    }
    if !session.steam_running().await.map_err(ssh_err)? {
        return Err(DeployError::SteamNotRunning);
    }

    let tunnel = session.forward(CEF_PORT).await.map_err(ssh_err)?;
    let cef = CefClient::with_endpoint(tunnel.local_addr().to_string());
    if cef.get_tabs().await.is_err() {
        // File present, Steam running, port closed: Steam predates the file.
        return Err(DeployError::CefNotListening);
    }
    cef.wait_ready(READY_TIMEOUT).await.map_err(steam_err)?;
    Ok(SteamReady { layout, tunnel })
}

/// Steam's cold start (update check, web UI) can take this long on a handheld.
const START_TIMEOUT: Duration = Duration::from_secs(90);
const START_POLL: Duration = Duration::from_secs(2);

/// Starts Steam on a desktop session if it is closed, with its debugger on.
/// Returns true when it was started. Gaming Mode's session owns Steam: never touched.
pub async fn ensure_steam_running(session: &SshSession) -> Result<bool, DeployError> {
    if session.steam_running().await.map_err(ssh_err)? || session.in_gaming_mode().await {
        return Ok(false);
    }
    let layout = session.steam_layout().await.map_err(ssh_err)?;
    // Steam is closed, so the debug file takes effect on this start: no restart needed.
    if !session.cef_debug_enabled(&layout).await.map_err(ssh_err)? {
        session.enable_cef_debug(&layout).await.map_err(ssh_err)?;
    }
    session.start_steam().await.map_err(ssh_err)?;

    let deadline = tokio::time::Instant::now() + START_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(START_POLL).await;
        if connect_steam(session).await.is_ok() {
            return Ok(true);
        }
    }
    Err(DeployError::SteamNotRunning)
}

/// Creates the CEF debug file. Steam must be restarted by the user afterwards.
pub async fn enable_cef_debug(session: &SshSession) -> Result<(), DeployError> {
    let layout = session.steam_layout().await.map_err(ssh_err)?;
    session.enable_cef_debug(&layout).await.map_err(ssh_err)
}

/// Sets the shortcut's icon in shortcuts.vdf, retrying until Steam has flushed it.
pub(crate) async fn patch_icon(
    sftp: &Sftp,
    layout: &SteamLayout,
    app_id: u32,
    icon_path: &str,
) -> Result<(), DeployError> {
    let vdf_path = layout.shortcuts_vdf();
    for attempt in 0..ICON_RETRIES {
        if sftp.exists(&vdf_path).await.map_err(ssh_err)? {
            let data = sftp.read(&vdf_path, MAX_VDF_BYTES).await.map_err(ssh_err)?;
            let mut tree = vdf_tree::parse_tree(&data).map_err(steam_err)?;
            if vdf_tree::set_shortcut_icon(&mut tree, app_id, icon_path) {
                let out = vdf_tree::write_tree(&tree);
                return sftp.write_atomic(&vdf_path, &out).await.map_err(ssh_err);
            }
        }
        tokio::time::sleep(ICON_RETRY_BASE * 2u32.pow(attempt)).await;
    }
    Err(DeployError::Artwork(format!(
        "shortcut {app_id} never reached shortcuts.vdf; icon applies after a Steam restart"
    )))
}

/// Lists shortcuts whose start dir lives under the install root.
pub async fn list_games(
    session: &SshSession,
    install_root: &str,
) -> Result<Vec<SshGame>, DeployError> {
    let layout = session.steam_layout().await.map_err(ssh_err)?;
    let root = layout.expand(install_root);
    let sftp = session.sftp().await.map_err(ssh_err)?;
    let vdf_path = layout.shortcuts_vdf();
    if !sftp.exists(&vdf_path).await.map_err(ssh_err)? {
        return Ok(Vec::new());
    }
    let data = sftp.read(&vdf_path, MAX_VDF_BYTES).await.map_err(ssh_err)?;
    let shortcuts = capydeploy_steam::parse_shortcuts_vdf(&data).map_err(steam_err)?;

    Ok(shortcuts
        .into_iter()
        .filter_map(|s| {
            let path = s.start_dir.trim_matches('"').to_owned();
            is_within(&root, &path).then_some(SshGame {
                app_id: s.app_id,
                name: s.name,
                path,
            })
        })
        .collect())
}

/// Removes the shortcut through Steam, then its files. Only games under the
/// install root can be deleted, whatever shortcuts.vdf claims. Returns the game removed.
pub async fn delete_game(
    session: &SshSession,
    install_root: &str,
    app_id: u32,
) -> Result<SshGame, DeployError> {
    let game = list_games(session, install_root)
        .await?
        .into_iter()
        .find(|g| g.app_id == app_id)
        .ok_or_else(|| DeployError::Agent(format!("game {app_id} is not managed by CapyDeploy")))?;

    let ready = connect_steam(session).await?;
    let cef = CefClient::with_endpoint(ready.tunnel.local_addr().to_string());
    cef.remove_shortcut(app_id).await.map_err(steam_err)?;

    let root = ready.layout.expand(install_root);
    session
        .remove_within(&root, &game.path)
        .await
        .map_err(ssh_err)?;
    Ok(game)
}
