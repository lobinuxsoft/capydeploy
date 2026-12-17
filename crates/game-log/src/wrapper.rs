//! Wrapper script injection/removal in Steam launch options.
//!
//! Manages the lifecycle of wrapper scripts for individual games,
//! tracks which games have wrappers enabled, and manipulates
//! Steam launch options via CEF.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use capydeploy_protocol::telemetry::{GameLogWrapperStatusEvent, SetGameLogWrapperResponse};
use capydeploy_steam::CefClient;
use tokio::sync::Mutex;

use crate::WRAPPER_SCRIPT;
use crate::launch::{inject_wrapper, strip_wrapper};

/// Manages game log wrapper scripts and their Steam launch option injection.
pub struct WrapperManager {
    inner: Arc<Mutex<WrapperState>>,
}

struct WrapperState {
    /// Map of appID → enabled state.
    wrappers: HashMap<u32, bool>,
    /// Path to the installed wrapper script.
    script_path: PathBuf,
}

impl WrapperManager {
    /// Creates a new wrapper manager.
    ///
    /// The wrapper script is installed to `base_dir/capydeploy-game-wrapper.sh`.
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(Mutex::new(WrapperState {
                wrappers: HashMap::new(),
                script_path: base_dir.join("capydeploy-game-wrapper.sh"),
            })),
        }
    }

    /// Ensures the wrapper script is installed and executable.
    pub async fn ensure_script_installed(&self) -> Result<PathBuf, String> {
        let state = self.inner.lock().await;
        let path = &state.script_path;

        if !path.exists() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create script directory: {e}"))?;
            }
            let mut file = std::fs::File::create(path)
                .map_err(|e| format!("failed to create wrapper script: {e}"))?;
            file.write_all(WRAPPER_SCRIPT.as_bytes())
                .map_err(|e| format!("failed to write wrapper script: {e}"))?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("failed to set script permissions: {e}"))?;
            }

            tracing::info!(path = %path.display(), "wrapper script installed");
        }

        Ok(path.clone())
    }

    /// Enables or disables the wrapper for a game.
    ///
    /// Returns the response confirming the new state.
    pub async fn set_wrapper(
        &self,
        app_id: u32,
        enabled: bool,
    ) -> Result<SetGameLogWrapperResponse, String> {
        let script_path = self.ensure_script_installed().await?;

        let client = CefClient::new();
        let script = script_path.display().to_string();
        if enabled {
            inject_wrapper(&client, app_id, &script).await?;
        } else {
            strip_wrapper(&client, app_id, &script).await?;
        }

        let mut state = self.inner.lock().await;
        if enabled {
            state.wrappers.insert(app_id, true);
        } else {
            state.wrappers.remove(&app_id);
        }

        tracing::info!(app_id, enabled, "game log wrapper updated");

        Ok(SetGameLogWrapperResponse { app_id, enabled })
    }

    /// Returns the current wrapper status for all games.
    pub async fn status(&self) -> GameLogWrapperStatusEvent {
        let state = self.inner.lock().await;
        GameLogWrapperStatusEvent {
            wrappers: state.wrappers.clone(),
        }
    }

    /// Returns whether the wrapper is enabled for a specific game.
    pub async fn is_enabled(&self, app_id: u32) -> bool {
        let state = self.inner.lock().await;
        state.wrappers.get(&app_id).copied().unwrap_or(false)
    }
}

/// Returns the log directory path.
pub fn log_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home)
        .join(".local/share")
        .join(crate::LOG_DIR_NAME)
}

/// Returns the expected log file pattern for a given appID.
pub fn log_file_pattern(app_id: u32) -> String {
    format!("game_{app_id}_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_prefix_format() {
        let prefix =
            crate::launch::wrapper_prefix("/opt/capydeploy/capydeploy-game-wrapper.sh", 12345);
        assert_eq!(prefix, "/opt/capydeploy/capydeploy-game-wrapper.sh 12345 ");
    }

    #[test]
    fn log_dir_uses_home() {
        // SAFETY: Test-only, single-threaded context.
        unsafe { std::env::set_var("HOME", "/test/home") };
        let dir = log_dir();
        assert_eq!(
            dir,
            PathBuf::from("/test/home/.local/share/capydeploy/logs")
        );
    }

    #[test]
    fn log_file_pattern_format() {
        assert_eq!(log_file_pattern(12345), "game_12345_");
        assert_eq!(log_file_pattern(0), "game_0_");
    }

    #[tokio::test]
    async fn wrapper_manager_status_empty() {
        let manager = WrapperManager::new(PathBuf::from("/tmp/test-capydeploy"));
        let status = manager.status().await;
        assert!(status.wrappers.is_empty());
    }

    #[tokio::test]
    async fn wrapper_manager_is_enabled_default() {
        let manager = WrapperManager::new(PathBuf::from("/tmp/test-capydeploy"));
        assert!(!manager.is_enabled(12345).await);
    }

    #[tokio::test]
    async fn ensure_script_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let manager = WrapperManager::new(tmp.path().to_path_buf());
        let path = manager.ensure_script_installed().await.unwrap();

        assert!(path.exists());
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("exec \"$@\""));
        assert!(content.contains("capydeploy/logs"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o755, 0o755);
        }
    }

    #[tokio::test]
    async fn ensure_script_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let manager = WrapperManager::new(tmp.path().to_path_buf());

        let path1 = manager.ensure_script_installed().await.unwrap();
        let path2 = manager.ensure_script_installed().await.unwrap();
        assert_eq!(path1, path2);
    }
}
