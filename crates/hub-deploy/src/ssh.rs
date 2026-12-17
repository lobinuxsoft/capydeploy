//! Agentless deploy over SSH: SFTP for the files, CDP through an SSH tunnel
//! for the shortcut. Call order is ported from the Decky plugin
//! (`eventPoller.tsx::handleCreateShortcut`, `upload.py::handle_complete_upload`).

use std::path::Path;
use std::time::Duration;

use base64::Engine;
use capydeploy_hub_ssh::{SshSession, SteamLayout, UploadItem};
use capydeploy_steam::CefClient;
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

use crate::ssh_steam::{self, SteamReady};
use crate::{
    ArtworkAssignment, ArtworkSource, CompleteUploadResult, DeployConfig, DeployError, DeployEvent,
};

/// Default install root on the target when the device sets none.
pub const DEFAULT_INSTALL_ROOT: &str = "~/Games";

/// Real artwork slots of `SetCustomArtworkForApp`. 4 is not the icon: it overwrites 3.
const SLOT_PORTRAIT: i32 = 0;
const SLOT_HERO: i32 = 1;
const SLOT_LOGO: i32 = 2;
const SLOT_LANDSCAPE: i32 = 3;

/// Deploys one game to one SSH device.
pub struct SshDeploy<'a> {
    session: &'a SshSession,
    device_id: &'a str,
    install_root: &'a str,
    http: reqwest::Client,
    cancel: CancellationToken,
}

impl<'a> SshDeploy<'a> {
    pub fn new(
        session: &'a SshSession,
        device_id: &'a str,
        install_root: &'a str,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            session,
            device_id,
            install_root,
            http: reqwest::Client::new(),
            cancel,
        }
    }

    /// Runs scan → Steam checks → transfer → shortcut → artwork → icon.
    pub async fn deploy(
        &self,
        config: &DeployConfig,
        events: &Sender<DeployEvent>,
    ) -> Result<CompleteUploadResult, DeployError> {
        let setup = &config.setup;
        let game_dir_name = safe_dir_name(&setup.name)?;
        self.progress(events, 0.0, "Scanning files...").await;
        let (files, total) = crate::scanner::scan_files_for_upload(Path::new(&setup.local_path))?;

        // Check Steam before moving gigabytes, so a closed Steam fails in seconds.
        self.progress(events, 0.03, "Checking Steam on the device...")
            .await;
        let SteamReady { layout, tunnel } = ssh_steam::connect_steam(self.session).await?;
        let cef = CefClient::with_endpoint(tunnel.local_addr().to_string());

        let root = layout
            .expand(self.install_root)
            .trim_end_matches('/')
            .to_owned();
        let game_dir = format!("{root}/{game_dir_name}");
        let items: Vec<UploadItem> = files
            .iter()
            .map(|f| UploadItem {
                local: Path::new(&setup.local_path).join(&f.relative_path),
                relative: f.relative_path.clone(),
                size: u64::try_from(f.size).unwrap_or(0),
            })
            .collect();

        self.progress(events, 0.1, "Transferring files...").await;
        let sftp = self.session.sftp().await.map_err(ssh_err)?;
        let total = u64::try_from(total).unwrap_or(0).max(1);
        let (tx, ui) = (events.clone(), self.device_id.to_owned());
        let mut on_bytes = move |done: u64| {
            let p = 0.1 + 0.75 * (done as f64 / total as f64).min(1.0);
            // try_send: dropping a progress tick is fine, blocking the copy is not.
            let _ = tx.try_send(DeployEvent::Progress {
                agent_id: ui.clone(),
                progress: p,
                status: "Transferring files...".into(),
            });
        };
        sftp.upload(&game_dir, &items, &self.cancel, &mut on_bytes)
            .await
            .map_err(ssh_err)?;

        self.check_cancelled()?;
        self.progress(events, 0.86, "Creating Steam shortcut...")
            .await;
        let exe_name = setup
            .executable
            .rsplit(['/', '\\'])
            .next()
            .filter(|n| !n.is_empty())
            .ok_or_else(|| DeployError::Upload("no executable configured".into()))?;
        let exe_path = format!("{game_dir}/{exe_name}");
        self.session
            .make_executable(&exe_path)
            .await
            .map_err(ssh_err)?;

        let start_dir = format!("\"{game_dir}\"");
        let app_id = cef
            .add_shortcut(&setup.name, &exe_path, &start_dir, "")
            .await
            .map_err(steam_err)?;
        cef.set_shortcut_name(app_id, &setup.name)
            .await
            .map_err(steam_err)?;
        if exe_name.to_ascii_lowercase().ends_with(".exe")
            && let Err(e) = cef.specify_compat_tool(app_id, "proton_experimental").await
        {
            tracing::warn!("failed to set Proton for appID {app_id}: {e}");
        }
        if !setup.launch_options.is_empty() {
            cef.set_app_launch_options(app_id, &setup.launch_options)
                .await
                .map_err(steam_err)?;
        }

        self.progress(events, 0.9, "Applying artwork...").await;
        apply_artwork(&self.http, &cef, app_id, &config.artwork).await;

        if !matches!(config.artwork.icon, ArtworkSource::None) {
            self.progress(events, 0.96, "Setting icon...").await;
            if let Err(e) = apply_icon(
                &self.http,
                self.session,
                &layout,
                app_id,
                &config.artwork.icon,
            )
            .await
            {
                tracing::warn!("failed to set icon for appID {app_id}: {e}");
            }
        }

        Ok(CompleteUploadResult {
            success: true,
            path: game_dir,
            app_id,
        })
    }

    async fn progress(&self, events: &Sender<DeployEvent>, progress: f64, status: &str) {
        let _ = events
            .send(DeployEvent::Progress {
                agent_id: self.device_id.to_owned(),
                progress,
                status: status.into(),
            })
            .await;
    }

    fn check_cancelled(&self) -> Result<(), DeployError> {
        if self.cancel.is_cancelled() {
            return Err(DeployError::Cancelled);
        }
        Ok(())
    }
}

/// Replaces artwork of an installed game, like the Agent's artwork update.
pub async fn update_artwork(
    session: &SshSession,
    app_id: u32,
    art: &ArtworkAssignment,
) -> Result<(), DeployError> {
    let SteamReady { layout, tunnel } = ssh_steam::connect_steam(session).await?;
    let cef = CefClient::with_endpoint(tunnel.local_addr().to_string());
    let http = reqwest::Client::new();
    apply_artwork(&http, &cef, app_id, art).await;
    apply_icon(&http, session, &layout, app_id, &art.icon).await
}

/// Applies each slot independently: one bad image must not lose the others.
async fn apply_artwork(
    http: &reqwest::Client,
    cef: &CefClient,
    app_id: u32,
    art: &ArtworkAssignment,
) {
    let slots = [
        (&art.grid, SLOT_PORTRAIT),
        (&art.hero, SLOT_HERO),
        (&art.logo, SLOT_LOGO),
        (&art.banner, SLOT_LANDSCAPE),
    ];
    for (source, slot) in slots {
        let data = match fetch(http, source).await {
            Ok(Some((data, _))) => data,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!("artwork slot {slot}: {e}");
                continue;
            }
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&data);
        if let Err(e) = cef.set_custom_artwork(app_id, &b64, slot).await {
            tracing::warn!("artwork slot {slot} failed: {e}");
            continue;
        }
        if slot == SLOT_LOGO
            && let Err(e) = cef.pin_logo(app_id).await
        {
            tracing::warn!("failed to pin logo position: {e}");
        }
    }
}

/// Icon = `{appid}_icon.<ext>` in the grid dir + `icon` in shortcuts.vdf.
async fn apply_icon(
    http: &reqwest::Client,
    session: &SshSession,
    layout: &SteamLayout,
    app_id: u32,
    source: &ArtworkSource,
) -> Result<(), DeployError> {
    let Some((data, ext)) = fetch(http, source).await? else {
        return Ok(());
    };
    let sftp = session.sftp().await.map_err(ssh_err)?;
    let grid = layout.grid_dir();
    sftp.ensure_dir(&grid).await.map_err(ssh_err)?;
    let icon_path = format!("{grid}/{app_id}_icon.{ext}");
    sftp.write(&icon_path, &data).await.map_err(ssh_err)?;
    ssh_steam::patch_icon(&sftp, layout, app_id, &icon_path).await
}

/// Loads artwork bytes and their file extension, `None` if the slot is empty.
async fn fetch(
    http: &reqwest::Client,
    source: &ArtworkSource,
) -> Result<Option<(Vec<u8>, &'static str)>, DeployError> {
    match source {
        ArtworkSource::None => Ok(None),
        ArtworkSource::Local(path) => {
            let data = tokio::fs::read(path).await?;
            Ok(Some((data, image_ext(path))))
        }
        ArtworkSource::Remote(url) => {
            let resp = http
                .get(url)
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| DeployError::Artwork(format!("failed to download artwork: {e}")))?;
            let data = resp
                .bytes()
                .await
                .map_err(|e| DeployError::Artwork(format!("failed to read artwork: {e}")))?;
            Ok(Some((data.to_vec(), image_ext(url))))
        }
    }
}

/// The game name becomes a directory: no separators, no dot-only names.
fn safe_dir_name(name: &str) -> Result<&str, DeployError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.chars().all(|c| c == '.')
        || trimmed.contains(['/', '\\', '\0', '\n'])
    {
        return Err(DeployError::Upload(format!("unusable game name: {name:?}")));
    }
    Ok(trimmed)
}

fn image_ext(path: &str) -> &'static str {
    let lower = path
        .split(['?', '#'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "jpg"
    } else if lower.ends_with(".ico") {
        "ico"
    } else if lower.ends_with(".webp") {
        "webp"
    } else {
        "png"
    }
}

pub(crate) fn ssh_err(e: capydeploy_hub_ssh::SshError) -> DeployError {
    match e {
        capydeploy_hub_ssh::SshError::Cancelled => DeployError::Cancelled,
        other => DeployError::Agent(other.to_string()),
    }
}

pub(crate) fn steam_err(e: capydeploy_steam::SteamError) -> DeployError {
    DeployError::Agent(format!("Steam call failed: {e}"))
}

/// Upper bound for `wait_ready`: CEF is up but SteamClient may still be loading.
pub(crate) const READY_TIMEOUT: Duration = Duration::from_secs(20);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_names_cannot_escape() {
        assert_eq!(safe_dir_name(" Hollow Knight ").unwrap(), "Hollow Knight");
        assert!(safe_dir_name("../x").is_err());
        assert!(safe_dir_name("..").is_err());
        assert!(safe_dir_name("").is_err());
    }

    #[test]
    fn ext_follows_the_url_path() {
        assert_eq!(image_ext("https://cdn/x.JPG?v=2"), "jpg");
        assert_eq!(image_ext("/a/icon.ico"), "ico");
        assert_eq!(image_ext("https://cdn/x"), "png");
    }
}
