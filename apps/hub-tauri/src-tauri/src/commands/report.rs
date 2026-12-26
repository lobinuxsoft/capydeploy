//! "Report a problem" Tauri command.

use capydeploy_issue_report::{App, RemoteDevice, Report};
use capydeploy_updater::InstallTarget;
use tauri::State;

use crate::state::HubState;
use crate::types::IssueReportDto;

/// Builds the prefilled issue. Nothing is sent: the frontend shows it and
/// opens its address in the browser.
#[tauri::command]
pub async fn get_issue_report(state: State<'_, HubState>) -> Result<IssueReportDto, String> {
    // SSH takes precedence over the Agent connection, as in deploys.
    let ssh_connected = state.ssh.lock().await.is_some();
    let remote = if ssh_connected {
        RemoteDevice::Ssh
    } else {
        match state.connection_mgr.get_connected().await {
            Some(agent) => RemoteDevice::Agent {
                version: agent.agent.info.version,
                platform: agent.agent.info.platform,
            },
            None => RemoteDevice::NotConnected,
        }
    };
    let install = InstallTarget::detect().ok();
    Ok(Report::new(
        App::Hub,
        env!("CAPYDEPLOY_VERSION"),
        install.as_ref().map(InstallTarget::method),
        Some(&remote),
    )
    .into())
}
