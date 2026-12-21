//! In-app update check and self-update from GitHub Releases.
//!
//! Fits the existing release pipeline: release-please creates the `vX.Y.Z`
//! release on `master`, `release.yml` attaches the AppImages, archives and
//! `checksums-sha256.txt`. The app compares the latest tag with its own
//! `CAPYDEPLOY_VERSION`, downloads the asset that matches how it was
//! installed, verifies its SHA-256 and replaces itself.

pub mod install;
pub mod progress;
pub mod release;
pub mod target;
#[cfg(feature = "tauri")]
pub mod tauri_commands;

use std::time::Duration;

pub use release::{Release, UpdateInfo};
pub use target::{App, InstallTarget};

/// GitHub repository that publishes the desktop releases.
pub const REPO: &str = "lobinuxsoft/capydeploy";

/// Set to `1` to turn the updater off (e.g. distro or Flatpak packages).
pub const DISABLE_ENV: &str = "CAPYDEPLOY_DISABLE_UPDATER";

/// Set in debug builds to exercise the updater during development.
pub const DEV_ENV: &str = "CAPYDEPLOY_UPDATER_DEV";

const API_BASE: &str = "https://api.github.com";

/// Errors from checking or installing an update.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("GitHub answered HTTP {0}")]
    Status(u16),
    #[error("no checksum published for {0}")]
    MissingChecksum(String),
    #[error("checksum mismatch (expected {expected}, got {actual})")]
    Checksum { expected: String, actual: String },
    #[error("unexpected answer from GitHub: {0}")]
    Parse(String),
    #[error("archive error: {0}")]
    Archive(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

/// Builds the HTTP client used for API calls and downloads.
pub fn http_client(app: App, version: &str) -> Result<reqwest::Client, UpdateError> {
    let agent = match app {
        App::Hub => format!("CapyDeploy-Hub/{version}"),
        App::Agent => format!("CapyDeploy-Agent/{version}"),
    };
    Ok(reqwest::Client::builder()
        .user_agent(agent)
        .connect_timeout(Duration::from_secs(15))
        .build()?)
}

/// GET that turns non-2xx answers into [`UpdateError::Status`].
pub(crate) async fn get_checked(
    client: &reqwest::Client,
    url: &str,
) -> Result<reqwest::Response, UpdateError> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(UpdateError::Status(resp.status().as_u16()));
    }
    Ok(resp)
}

/// Fetches the latest published (non-draft, non-prerelease) release.
pub async fn fetch_latest_release(
    client: &reqwest::Client,
    repo: &str,
) -> Result<Release, UpdateError> {
    let url = format!("{API_BASE}/repos/{repo}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(UpdateError::Status(resp.status().as_u16()));
    }
    let body = resp.text().await?;
    serde_json::from_str(&body).map_err(|e| UpdateError::Parse(e.to_string()))
}

/// Long-lived updater for one app, kept in Tauri state.
pub struct Updater {
    app: App,
    current_version: String,
    target: Result<InstallTarget, String>,
    client: Result<reqwest::Client, String>,
}

impl Updater {
    /// Creates the updater. Detects the install method right away because
    /// it can no longer be read reliably once the binary is replaced.
    pub fn new(app: App, current_version: &str) -> Self {
        let target = if updater_disabled() {
            Err(format!("updates are turned off ({DISABLE_ENV})"))
        } else if cfg!(debug_assertions) && std::env::var_os(DEV_ENV).is_none() {
            Err(format!(
                "development build (set {DEV_ENV}=1 to test updates)"
            ))
        } else {
            InstallTarget::detect().map_err(|e| e.to_string())
        };
        Self {
            app,
            current_version: current_version.to_owned(),
            target,
            client: http_client(app, current_version).map_err(|e| e.to_string()),
        }
    }

    /// Install method (`appimage`, `linux-binary`, `windows-binary`) or why
    /// self-update is unavailable.
    pub fn target(&self) -> Result<&InstallTarget, &str> {
        self.target.as_ref().map_err(String::as_str)
    }

    pub fn current_version(&self) -> &str {
        &self.current_version
    }

    /// Asks GitHub for the latest release and returns it if it is newer
    /// and installable on this machine.
    pub async fn check(&self) -> Result<Option<UpdateInfo>, UpdateError> {
        let target = self
            .target()
            .map_err(|e| UpdateError::Unsupported(e.into()))?;
        let client = self.client()?;
        let latest = fetch_latest_release(client, REPO).await?;
        Ok(release::evaluate(
            &latest,
            &self.current_version,
            target.asset_name(self.app),
        ))
    }

    /// Downloads, verifies and installs `info`. Relaunch afterwards.
    pub async fn install(
        &self,
        info: &UpdateInfo,
        progress: install::Progress<'_>,
    ) -> Result<(), UpdateError> {
        let target = self
            .target()
            .map_err(|e| UpdateError::Unsupported(e.into()))?;
        install::install(self.client()?, self.app, target, info, progress).await
    }

    /// Starts the new version with the current command-line arguments.
    pub fn relaunch(&self) -> Result<(), UpdateError> {
        let target = self
            .target()
            .map_err(|e| UpdateError::Unsupported(e.into()))?;
        target.relaunch(std::env::args_os().skip(1))?;
        Ok(())
    }

    fn client(&self) -> Result<&reqwest::Client, UpdateError> {
        self.client
            .as_ref()
            .map_err(|e| UpdateError::Unsupported(e.clone()))
    }
}

fn updater_disabled() -> bool {
    std::env::var(DISABLE_ENV).is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

#[cfg(test)]
mod live_tests {
    use super::*;

    /// Hits the real GitHub API: `cargo test -p capydeploy-updater -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn latest_release_has_installable_assets() {
        // Behind a TLS-inspecting proxy, point CAPYDEPLOY_TEST_CA at its PEM bundle.
        let client = match std::env::var("CAPYDEPLOY_TEST_CA") {
            Ok(path) => {
                let pem = std::fs::read(path).unwrap();
                let mut builder = reqwest::Client::builder().user_agent("CapyDeploy-Test");
                for cert in reqwest::Certificate::from_pem_bundle(&pem).unwrap() {
                    builder = builder.add_root_certificate(cert);
                }
                builder.build().unwrap()
            }
            Err(_) => http_client(App::Hub, "0.0.0").unwrap(),
        };
        let latest = fetch_latest_release(&client, REPO).await.unwrap();
        for asset in [
            App::Hub.appimage_asset(),
            App::Agent.appimage_asset(),
            target::LINUX_ARCHIVE,
            target::WINDOWS_ARCHIVE,
        ] {
            let info = release::evaluate(&latest, "0.0.1", asset)
                .unwrap_or_else(|| panic!("{asset} not installable from {}", latest.tag_name));
            assert!(info.sha256.is_some() || info.checksums_url.is_some());
        }
    }
}
