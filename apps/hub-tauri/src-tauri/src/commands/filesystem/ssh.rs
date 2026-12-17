//! File browser over SFTP for SSH devices. Same sandbox as the Agent: the
//! user's home and removable media, nothing else.

use capydeploy_hub_ssh::{Sftp, SshError, SshSession};
use capydeploy_protocol::constants::FS_MAX_LIST_ENTRIES;
use capydeploy_protocol::messages::{FsEntry, FsListResponse};
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

use crate::state::HubState;

use super::{emit_progress, format_bytes};

const MEDIA_ROOT: &str = "/run/media";

/// The connected SSH session, if the target is an SSH device.
pub(super) async fn session(state: &State<'_, HubState>) -> Option<SshSession> {
    state.ssh.lock().await.as_ref().map(|a| a.session.clone())
}

/// An SFTP channel plus the sandbox it is held to.
pub(super) struct Remote {
    sftp: Sftp,
    home: String,
}

impl Remote {
    pub(super) async fn open(session: &SshSession) -> Result<Self, String> {
        let sftp = session.sftp().await.map_err(err)?;
        let home = sftp.home().await.map_err(err)?;
        Ok(Self { sftp, home })
    }

    /// Resolves `~` and checks `raw` against the sandbox. `strict` excludes the roots themselves.
    pub(super) fn resolve(&self, raw: &str, strict: bool) -> Result<String, String> {
        let path = match raw.strip_prefix('~') {
            Some(rest) => format!("{}{rest}", self.home),
            None => raw.to_owned(),
        };
        let path = path.trim_end_matches('/').to_owned();
        let inside =
            |root: &str| capydeploy_hub_ssh::is_within(root, &path) || (!strict && path == root);
        if path.split('/').any(|p| p == "..") || !(inside(&self.home) || inside(MEDIA_ROOT)) {
            return Err(format!("path outside the allowed folders: {raw}"));
        }
        Ok(path)
    }

    pub(super) async fn list(
        &self,
        raw: &str,
        show_hidden: bool,
    ) -> Result<FsListResponse, String> {
        let path = self.resolve(raw, false)?;
        let (entries, truncated) = self
            .sftp
            .list(&path, show_hidden, FS_MAX_LIST_ENTRIES)
            .await
            .map_err(err)?;
        Ok(FsListResponse {
            path,
            entries: entries
                .into_iter()
                .map(|e| FsEntry {
                    name: e.name,
                    path: e.path,
                    is_dir: e.is_dir,
                    size: i64::try_from(e.size).unwrap_or(i64::MAX),
                    mod_time: i64::from(e.mod_time),
                    is_symlink: e.is_symlink,
                })
                .collect(),
            truncated,
        })
    }

    pub(super) async fn mkdir(&self, raw: &str) -> Result<(), String> {
        let path = self.resolve(raw, true)?;
        self.sftp.ensure_dir(&path).await.map_err(err)
    }

    pub(super) async fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        let (from, to) = (self.resolve(from, true)?, self.resolve(to, true)?);
        self.sftp.rename(&from, &to).await.map_err(err)
    }

    /// Copies one remote file, emitting `filebrowser:progress` against `total`.
    pub(super) async fn download(
        &self,
        app: &AppHandle,
        remote: &str,
        local: &std::path::Path,
        base: i64,
        total: i64,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let remote = self.resolve(remote, true)?;
        let total = if total > 0 {
            total
        } else {
            self.size(&remote).await
        };
        let name = file_name(&remote);
        let mut on_bytes = |n: u64| report(app, "Downloading", &name, base, n, total);
        let result = self
            .sftp
            .download(&remote, local, cancel, &mut on_bytes)
            .await;
        if result.is_err() {
            let _ = std::fs::remove_file(local);
        }
        result.map(|_| ()).map_err(err)
    }

    /// Copies one local file into `remote_dir` as `name`.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn upload(
        &self,
        app: &AppHandle,
        local: &std::path::Path,
        remote_dir: &str,
        name: &str,
        base: i64,
        total: i64,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        if name.is_empty() || name.contains(['/', '\0']) || name == ".." {
            return Err(format!("unusable file name: {name:?}"));
        }
        let dir = self.resolve(remote_dir, false)?;
        let total = if total > 0 {
            total
        } else {
            std::fs::metadata(local)
                .map(|m| i64::try_from(m.len()).unwrap_or(i64::MAX))
                .unwrap_or(0)
        };
        let mut on_bytes = |n: u64| report(app, "Uploading", name, base, n, total);
        self.sftp
            .upload_file(local, &format!("{dir}/{name}"), cancel, &mut on_bytes)
            .await
            .map(|_| ())
            .map_err(err)
    }

    pub(super) async fn size(&self, remote: &str) -> i64 {
        self.sftp
            .size(remote)
            .await
            .map(|s| i64::try_from(s).unwrap_or(i64::MAX))
            .unwrap_or(0)
    }
}

/// Deletes a file or folder strictly inside the sandbox.
pub(super) async fn delete(session: &SshSession, raw: &str) -> Result<(), String> {
    let path = Remote::open(session).await?.resolve(raw, true)?;
    session.remove_path(&path).await.map_err(err)
}

fn report(app: &AppHandle, verb: &str, name: &str, base: i64, bytes: u64, total: i64) {
    let done = base.saturating_add(i64::try_from(bytes).unwrap_or(i64::MAX));
    let pct = if total > 0 {
        (done as f64 / total as f64).min(0.99)
    } else {
        0.0
    };
    let status = format!(
        "{verb} {name}... {} / {}",
        format_bytes(done),
        format_bytes(total.max(done))
    );
    emit_progress(app, &status, pct, false, None);
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn err(e: SshError) -> String {
    match e {
        SshError::Cancelled => "cancelled".into(),
        other => other.to_string(),
    }
}
