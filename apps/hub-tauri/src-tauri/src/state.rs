use std::sync::Arc;

use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use capydeploy_hub_connection::ConnectionManager;
use capydeploy_hub_console_log::ConsoleLogHub;
use capydeploy_hub_telemetry::TelemetryHub;

use crate::config::HubConfig;
use crate::ssh_devices::SshDevice;

/// The SSH device currently selected as deploy target.
#[derive(Clone)]
pub struct ActiveSsh {
    pub device: SshDevice,
    pub session: capydeploy_hub_ssh::SshSession,
    /// Stops the device's telemetry and console streams.
    pub streams: tokio_util::sync::CancellationToken,
}

impl ActiveSsh {
    pub async fn close(self) {
        self.streams.cancel();
        self.session.close().await;
    }
}

/// Shared application state managed by Tauri.
pub struct HubState {
    pub connection_mgr: Arc<ConnectionManager>,
    pub telemetry_hub: Arc<Mutex<TelemetryHub>>,
    pub console_hub: Arc<Mutex<ConsoleLogHub>>,
    pub config: Arc<Mutex<HubConfig>>,
    /// Active deploy cancellation token (set during upload, cleared after).
    pub deploy_cancel: Arc<Mutex<Option<CancellationToken>>>,
    /// SSH target; when set it takes precedence over the Agent connection.
    pub ssh: Arc<Mutex<Option<ActiveSsh>>>,
}
