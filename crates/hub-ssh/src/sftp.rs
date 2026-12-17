//! SFTP transfer with resume.

use std::collections::HashSet;
use std::path::PathBuf;

use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::{SshError, SshSession};

const COPY_BUFFER: usize = 256 * 1024;

/// One local file and where it goes, relative to the remote root.
#[derive(Debug, Clone)]
pub struct UploadItem {
    pub local: PathBuf,
    pub relative: String,
    pub size: u64,
}

/// An open SFTP subsystem on a session.
pub struct Sftp {
    pub(crate) inner: SftpSession,
}

impl SshSession {
    /// Opens the SFTP subsystem.
    pub async fn sftp(&self) -> Result<Sftp, SshError> {
        let channel = self.handle().channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        let inner = SftpSession::new(channel.into_stream()).await?;
        Ok(Sftp { inner })
    }
}

impl Sftp {
    /// Uploads `items` under `root`, skipping complete files and resuming partial ones.
    ///
    /// `progress` gets the running byte total, already-present bytes included,
    /// so a resumed transfer starts where the last one stopped.
    pub async fn upload(
        &self,
        root: &str,
        items: &[UploadItem],
        cancel: &CancellationToken,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<(), SshError> {
        let mut made_dirs = HashSet::new();
        let mut done = 0u64;

        for item in items {
            if cancel.is_cancelled() {
                return Err(SshError::Cancelled);
            }
            let relative = clean_relative(&item.relative)?;
            let remote = format!("{root}/{relative}");
            if let Some((parent, _)) = remote.rsplit_once('/') {
                self.create_dirs(parent, &mut made_dirs).await?;
            }

            let present = self.remote_size(&remote).await;
            // A remote file larger than the source is stale: start it over.
            let offset = if present <= item.size { present } else { 0 };
            done += offset;
            progress(done);
            if offset == item.size {
                continue;
            }

            let base = done;
            done += self
                .copy_from(item, &remote, offset, cancel, &mut |n| progress(base + n))
                .await?;
        }
        Ok(())
    }

    async fn copy_from(
        &self,
        item: &UploadItem,
        remote: &str,
        offset: u64,
        cancel: &CancellationToken,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<u64, SshError> {
        let mut flags = OpenFlags::WRITE | OpenFlags::CREATE;
        if offset == 0 {
            flags |= OpenFlags::TRUNCATE;
        }
        let mut dst = self.inner.open_with_flags(remote.to_owned(), flags).await?;
        dst.seek(std::io::SeekFrom::Start(offset)).await?;

        let mut src = tokio::fs::File::open(&item.local).await.map_err(|e| {
            SshError::Io(std::io::Error::new(
                e.kind(),
                format!("failed to open source file: {e}"),
            ))
        })?;
        src.seek(std::io::SeekFrom::Start(offset)).await?;

        let mut buf = vec![0u8; COPY_BUFFER];
        let mut copied = 0u64;
        loop {
            if cancel.is_cancelled() {
                return Err(SshError::Cancelled);
            }
            let n = src.read(&mut buf).await?;
            let Some(chunk) = buf.get(..n).filter(|c| !c.is_empty()) else {
                break;
            };
            dst.write_all(chunk).await?;
            copied += n as u64;
            progress(copied);
        }
        dst.close().await?;
        Ok(copied)
    }

    async fn create_dirs(&self, dir: &str, made: &mut HashSet<String>) -> Result<(), SshError> {
        let mut path = String::new();
        for part in dir.split('/') {
            if part.is_empty() {
                path.push('/');
                continue;
            }
            if !path.is_empty() && !path.ends_with('/') {
                path.push('/');
            }
            path.push_str(part);
            if made.contains(&path) {
                continue;
            }
            if !self.inner.try_exists(path.clone()).await? {
                self.inner.create_dir(path.clone()).await?;
            }
            made.insert(path.clone());
        }
        Ok(())
    }

    /// Size of a remote file, 0 when it does not exist.
    async fn remote_size(&self, path: &str) -> u64 {
        match self.inner.metadata(path.to_owned()).await {
            Ok(meta) => meta.size.unwrap_or(0),
            Err(_) => 0,
        }
    }

    /// Reads a whole remote file, refusing anything larger than `max` bytes.
    pub async fn read(&self, path: &str, max: u64) -> Result<Vec<u8>, SshError> {
        let size = self.remote_size(path).await;
        if size > max {
            return Err(SshError::Invalid(format!(
                "remote file too large ({size} bytes)"
            )));
        }
        Ok(self.inner.read(path.to_owned()).await?)
    }

    /// Replaces a remote file through a temp file + rename, so a dropped link
    /// never leaves it half-written.
    pub async fn write_atomic(&self, path: &str, data: &[u8]) -> Result<(), SshError> {
        let tmp = format!("{path}.capydeploy.tmp");
        self.inner.write(tmp.clone(), data).await?;
        if !self
            .inner
            .posix_rename(tmp.clone(), path.to_owned())
            .await?
        {
            // Plain SFTP rename refuses to overwrite.
            let _ = self.inner.remove_file(path.to_owned()).await;
            self.inner.rename(tmp, path.to_owned()).await?;
        }
        Ok(())
    }

    /// Writes a whole remote file in place.
    pub async fn write(&self, path: &str, data: &[u8]) -> Result<(), SshError> {
        Ok(self.inner.write(path.to_owned(), data).await?)
    }

    /// Creates `dir` and its parents.
    pub async fn ensure_dir(&self, dir: &str) -> Result<(), SshError> {
        self.create_dirs(dir, &mut HashSet::new()).await
    }

    /// Whether a remote path exists.
    pub async fn exists(&self, path: &str) -> Result<bool, SshError> {
        Ok(self.inner.try_exists(path.to_owned()).await?)
    }
}

/// Normalizes a relative path to `/` separators and rejects escapes.
fn clean_relative(relative: &str) -> Result<String, SshError> {
    let parts: Vec<&str> = relative
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty() || parts.contains(&"..") {
        return Err(SshError::Invalid(format!(
            "unsafe relative path: {relative}"
        )));
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_are_contained() {
        assert_eq!(clean_relative(r"bin\game.exe").unwrap(), "bin/game.exe");
        assert_eq!(clean_relative("./a//b").unwrap(), "a/b");
        assert!(clean_relative("../etc/passwd").is_err());
        assert!(clean_relative("a/../../b").is_err());
        assert!(clean_relative("").is_err());
    }
}
