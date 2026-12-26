//! "Report a problem" Tauri command.

use capydeploy_issue_report::{App, Report};
use capydeploy_updater::InstallTarget;

use crate::types::IssueReportDto;

/// Builds the prefilled issue. Nothing is sent: the frontend shows it and
/// opens its address in the browser.
#[tauri::command]
pub async fn get_issue_report() -> Result<IssueReportDto, String> {
    let install = InstallTarget::detect().ok();
    Ok(Report::new(
        App::Agent,
        env!("CAPYDEPLOY_VERSION"),
        install.as_ref().map(InstallTarget::method),
        None,
    )
    .into())
}
