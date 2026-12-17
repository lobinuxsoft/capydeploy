//! Remote file browsing over SFTP, for the Hub's file browser.

use std::path::Path;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::exec::sh_quote;
use crate::{Sftp, SshError, SshSession};

/// Transfer buffer size.
const CHUNK: usize = 256 * 1024;

/// One entry of a remote directory listing.
#[derive(Debug, Clone)]
pub struct RemoteEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mod_time: u32,
    pub is_symlink: bool,
}

impl Sftp {
    /// Lists `dir`, directories first, at most `max` entries (the bool says truncated).
    pub async fn list(
        &self,
        dir: &str,
        show_hidden: bool,
        max: usize,
    ) -> Result<(Vec<RemoteEntry>, bool), SshError> {
        let base = dir.trim_end_matches('/');
        let mut entries = Vec::new();
        let mut truncated = false;
        for e in self.inner.read_dir(dir.to_owned()).await? {
            let name = e.file_name();
            if name == "."
                || name == ".."
                || name.contains('/')
                || (!show_hidden && name.starts_with('.'))
            {
                continue;
            }
            if entries.len() >= max {
                truncated = true;
                break;
            }
            let meta = e.metadata();
            entries.push(RemoteEntry {
                path: format!("{base}/{name}"),
                name,
                is_dir: meta.is_dir(),
                size: if meta.is_dir() {
                    0
                } else {
                    meta.size.unwrap_or(0)
                },
                mod_time: meta.mtime.unwrap_or(0),
                is_symlink: meta.is_symlink(),
            });
        }
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok((entries, truncated))
    }

    /// Renames a remote path; refuses to overwrite.
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), SshError> {
        if self.exists(to).await? {
            return Err(SshError::Invalid(format!("{to} already exists")));
        }
        Ok(self.inner.rename(from.to_owned(), to.to_owned()).await?)
    }

    /// Whether `path` is a directory (symlinks followed).
    pub async fn is_dir(&self, path: &str) -> Result<bool, SshError> {
        Ok(self.inner.metadata(path.to_owned()).await?.is_dir())
    }

    /// Size of a remote file.
    pub async fn size(&self, path: &str) -> Result<u64, SshError> {
        Ok(self
            .inner
            .metadata(path.to_owned())
            .await?
            .size
            .unwrap_or(0))
    }

    /// Copies a remote file to `local`, reporting bytes copied so far.
    pub async fn download(
        &self,
        remote: &str,
        local: &Path,
        cancel: &CancellationToken,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<u64, SshError> {
        let mut src = self.inner.open(remote.to_owned()).await?;
        if let Some(parent) = local.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut dst = tokio::fs::File::create(local).await?;
        let mut buf = vec![0u8; CHUNK];
        let mut done = 0u64;
        loop {
            if cancel.is_cancelled() {
                return Err(SshError::Cancelled);
            }
            let n = src.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            dst.write_all(buf.get(..n).unwrap_or_default()).await?;
            done += n as u64;
            progress(done);
        }
        dst.flush().await?;
        Ok(done)
    }
}

impl SshSession {
    /// Deletes a file or a directory tree. Refuses `/` and relative paths.
    pub async fn remove_path(&self, path: &str) -> Result<(), SshError> {
        let trimmed = path.trim_end_matches('/');
        if !trimmed.starts_with('/')
            || trimmed.split('/').any(|p| p == "..")
            || trimmed.matches('/').count() < 2
        {
            return Err(SshError::Invalid(format!("refusing to delete {path}")));
        }
        self.exec_ok(&format!("rm -rf -- {}", sh_quote(trimmed)))
            .await?;
        Ok(())
    }
}

impl Sftp {
    /// The login directory, symlinks resolved (SFTP sessions start there).
    pub async fn home(&self) -> Result<String, SshError> {
        Ok(self.inner.canonicalize(".".to_owned()).await?)
    }

    /// Copies a local file to `remote`, reporting bytes copied so far.
    pub async fn upload_file(
        &self,
        local: &Path,
        remote: &str,
        cancel: &CancellationToken,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<u64, SshError> {
        let mut src = tokio::fs::File::open(local).await?;
        let mut dst = self.inner.create(remote.to_owned()).await?;
        let mut buf = vec![0u8; CHUNK];
        let mut done = 0u64;
        loop {
            if cancel.is_cancelled() {
                return Err(SshError::Cancelled);
            }
            let n = src.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            dst.write_all(buf.get(..n).unwrap_or_default()).await?;
            done += n as u64;
            progress(done);
        }
        dst.shutdown().await?;
        Ok(done)
    }
}
