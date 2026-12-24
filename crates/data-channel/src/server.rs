//! TCP data server (agent side).
//!
//! Binds an ephemeral port, accepts a single connection, validates the
//! token, and receives files streamed by the Hub.

use std::path::{Path, PathBuf};

use md5::{Digest, Md5};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::error::DataChannelError;
use crate::wire::{
    read_file_checksum, read_file_header, read_token, write_auth_response, write_transfer_ack,
};
use crate::{TCP_AUTH_TIMEOUT, TCP_BUFFER_SIZE, TCP_CONNECT_TIMEOUT, TCP_IDLE_TIMEOUT};

/// Info returned after binding the listener (sent to Hub via WS).
#[derive(Debug, Clone)]
pub struct DataChannelInfo {
    pub port: u16,
    pub token: String,
}

/// TCP data server for receiving file transfers.
pub struct TcpDataServer {
    base_path: PathBuf,
    cancel: CancellationToken,
}

impl TcpDataServer {
    pub fn new(base_path: PathBuf, cancel: CancellationToken) -> Self {
        Self { base_path, cancel }
    }

    /// Binds an ephemeral TCP listener and generates a token.
    ///
    /// Returns the channel info (port + token) and the listener.
    /// The caller should send the info to the Hub via WS, then call
    /// [`accept_and_receive`](Self::accept_and_receive).
    pub async fn listen(&self) -> Result<(DataChannelInfo, TcpListener), DataChannelError> {
        let listener = TcpListener::bind("0.0.0.0:0").await?;
        let port = listener.local_addr()?.port();
        let token = crate::token::generate_token();

        info!(port, "TCP data channel listener bound");

        Ok((DataChannelInfo { port, token }, listener))
    }

    /// Accepts a single connection, validates the token, and receives files.
    ///
    /// Returns the total bytes received across all files.
    pub async fn accept_and_receive(
        &self,
        listener: TcpListener,
        expected_token: &str,
        progress_tx: mpsc::Sender<(i64, String)>,
    ) -> Result<i64, DataChannelError> {
        // Wait for connection with timeout + cancellation.
        let stream = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => {
                return Err(DataChannelError::Cancelled);
            }
            result = tokio::time::timeout(TCP_CONNECT_TIMEOUT, listener.accept()) => {
                match result {
                    Ok(Ok((stream, addr))) => {
                        info!(%addr, "TCP data channel connection accepted");
                        stream
                    }
                    Ok(Err(e)) => return Err(e.into()),
                    Err(_) => return Err(DataChannelError::Timeout),
                }
            }
        };

        // Drop listener — only one connection per session.
        drop(listener);

        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::with_capacity(TCP_BUFFER_SIZE, reader);

        // Authenticate with timeout.
        let received_token = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => {
                return Err(DataChannelError::Cancelled);
            }
            result = tokio::time::timeout(TCP_AUTH_TIMEOUT, read_token(&mut reader)) => {
                match result {
                    Ok(Ok(t)) => t,
                    Ok(Err(e)) => return Err(e),
                    Err(_) => return Err(DataChannelError::Timeout),
                }
            }
        };

        if !crate::token::validate_token(&received_token, expected_token) {
            warn!("TCP data channel: invalid token");
            write_auth_response(&mut writer, false).await?;
            return Err(DataChannelError::AuthFailed("invalid token".into()));
        }

        write_auth_response(&mut writer, true).await?;
        info!("TCP data channel: authenticated");

        // Receive files.
        let mut total_bytes: i64 = 0;
        let mut buf = vec![0u8; TCP_BUFFER_SIZE];

        loop {
            if self.cancel.is_cancelled() {
                return Err(DataChannelError::Cancelled);
            }

            let header = match guarded(&self.cancel, read_file_header(&mut reader)).await? {
                Some(h) => h,
                None => {
                    debug!("TCP data channel: end marker received");
                    break;
                }
            };

            // Validate path (same rules as transfer crate).
            validate_upload_path(&header.relative_path)?;

            let file_path = self.base_path.join(&header.relative_path);
            if let Some(parent) = file_path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }

            let mut file = tokio::fs::File::create(&file_path).await?;
            let mut remaining = header.file_size;
            let mut hasher = Md5::new();

            while remaining > 0 {
                if self.cancel.is_cancelled() {
                    return Err(DataChannelError::Cancelled);
                }

                let to_read = (remaining as usize).min(buf.len());
                let n = guarded(&self.cancel, async {
                    Ok::<_, DataChannelError>(reader.read(&mut buf[..to_read]).await?)
                })
                .await?;
                if n == 0 {
                    return Err(DataChannelError::Protocol(
                        "unexpected EOF during file data".into(),
                    ));
                }

                hasher.update(&buf[..n]);
                file.write_all(&buf[..n]).await?;
                remaining -= n as u64;
                total_bytes += n as i64;

                // Report progress (non-blocking).
                let _ = progress_tx.try_send((total_bytes, header.relative_path.clone()));
            }

            // Flush and sync to guarantee data reaches disk before reporting success.
            file.flush().await?;
            file.sync_all().await?;

            // Verify MD5 checksum.
            let expected = guarded(&self.cancel, read_file_checksum(&mut reader)).await?;
            let actual: [u8; 16] = hasher.finalize().into();
            if expected != actual {
                return Err(DataChannelError::ChecksumMismatch {
                    file: header.relative_path.clone(),
                    expected: hex::encode(expected),
                    actual: hex::encode(actual),
                });
            }

            debug!(
                path = %header.relative_path,
                size = header.file_size,
                md5 = hex::encode(actual),
                "TCP data channel: file received, checksum OK"
            );
        }

        // Send transfer ACK to Hub.
        write_transfer_ack(&mut writer).await?;

        info!(total_bytes, "TCP data channel: transfer complete, ACK sent");
        Ok(total_bytes)
    }

    /// Accepts a single connection, validates the token, and SENDS files.
    /// (Reverse direction: agent → hub, used by fs_download.)
    #[expect(
        clippy::cognitive_complexity,
        reason = "pre-existing; split it when this function is next changed (#260)"
    )]
    pub async fn accept_and_send(
        listener: TcpListener,
        expected_token: &str,
        files: &[(PathBuf, String)],
        cancel: CancellationToken,
        progress_tx: mpsc::Sender<(i64, String)>,
    ) -> Result<i64, DataChannelError> {
        // Wait for connection with timeout + cancellation.
        let stream = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(DataChannelError::Cancelled);
            }
            result = tokio::time::timeout(TCP_CONNECT_TIMEOUT, listener.accept()) => {
                match result {
                    Ok(Ok((stream, addr))) => {
                        info!(%addr, "TCP download channel: connection accepted");
                        stream
                    }
                    Ok(Err(e)) => return Err(e.into()),
                    Err(_) => return Err(DataChannelError::Timeout),
                }
            }
        };

        drop(listener);

        let (reader, writer) = stream.into_split();
        let mut reader = reader;
        let mut writer = tokio::io::BufWriter::with_capacity(TCP_BUFFER_SIZE, writer);

        // Authenticate with timeout.
        let received_token = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(DataChannelError::Cancelled);
            }
            result = tokio::time::timeout(TCP_AUTH_TIMEOUT, read_token(&mut reader)) => {
                match result {
                    Ok(Ok(t)) => t,
                    Ok(Err(e)) => return Err(e),
                    Err(_) => return Err(DataChannelError::Timeout),
                }
            }
        };

        if !crate::token::validate_token(&received_token, expected_token) {
            warn!("TCP download channel: invalid token");
            write_auth_response(&mut writer, false).await?;
            tokio::io::AsyncWriteExt::flush(&mut writer).await?;
            return Err(DataChannelError::AuthFailed("invalid token".into()));
        }

        write_auth_response(&mut writer, true).await?;
        tokio::io::AsyncWriteExt::flush(&mut writer).await?;
        info!("TCP download channel: authenticated, sending files");

        // Send files (same logic as TcpDataClient::connect_and_send).
        let mut total_bytes: i64 = 0;
        let mut buf = vec![0u8; TCP_BUFFER_SIZE];

        for (local_path, relative_path) in files {
            if cancel.is_cancelled() {
                return Err(DataChannelError::Cancelled);
            }

            let metadata = tokio::fs::metadata(local_path).await?;
            let file_size = metadata.len();

            let header = crate::wire::FileHeader {
                relative_path: relative_path.clone(),
                file_size,
            };
            crate::wire::write_file_header(&mut writer, &header).await?;

            let mut file = tokio::fs::File::open(local_path).await?;
            let mut remaining = file_size;
            let mut hasher = Md5::new();

            while remaining > 0 {
                if cancel.is_cancelled() {
                    return Err(DataChannelError::Cancelled);
                }

                let to_read = (remaining as usize).min(buf.len());
                let n = tokio::io::AsyncReadExt::read(&mut file, &mut buf[..to_read]).await?;
                if n == 0 {
                    return Err(DataChannelError::Protocol(
                        "unexpected EOF reading local file".into(),
                    ));
                }

                hasher.update(&buf[..n]);
                tokio::io::AsyncWriteExt::write_all(&mut writer, &buf[..n]).await?;
                remaining -= n as u64;
                total_bytes += n as i64;

                let _ = progress_tx.try_send((total_bytes, relative_path.clone()));
            }

            let digest: [u8; 16] = hasher.finalize_reset().into();
            crate::wire::write_file_checksum(&mut writer, &digest).await?;

            debug!(
                path = %relative_path,
                size = file_size,
                "TCP download channel: file sent"
            );
        }

        // End marker + flush.
        crate::wire::write_end_marker(&mut writer).await?;
        tokio::io::AsyncWriteExt::flush(&mut writer).await?;

        // Wait for ACK.
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(DataChannelError::Cancelled);
            }
            result = crate::wire::read_transfer_ack(&mut reader) => {
                result?;
            }
        };

        info!(total_bytes, "TCP download channel: transfer complete");
        Ok(total_bytes)
    }
}

/// Validates a relative file path for safety (no traversal, no absolute paths).
fn validate_upload_path(path: &str) -> Result<(), DataChannelError> {
    if path.is_empty() {
        return Err(DataChannelError::InvalidPath("empty path".into()));
    }

    if Path::new(path).is_absolute() {
        return Err(DataChannelError::InvalidPath(format!(
            "absolute path not allowed: {path}"
        )));
    }

    // Reject parent traversal.
    for component in Path::new(path).components() {
        if matches!(component, std::path::Component::ParentDir) {
            return Err(DataChannelError::InvalidPath(format!(
                "parent traversal not allowed: {path}"
            )));
        }
    }

    // Reject Windows-style prefixes.
    if path.len() >= 2 && path.as_bytes()[1] == b':' {
        return Err(DataChannelError::InvalidPath(format!(
            "Windows drive prefix not allowed: {path}"
        )));
    }
    if path.starts_with("\\\\") {
        return Err(DataChannelError::InvalidPath(format!(
            "UNC path not allowed: {path}"
        )));
    }

    Ok(())
}

/// Runs one read of an incoming transfer, stopping on cancel or when the Hub
/// sends nothing for [`TCP_IDLE_TIMEOUT`].
async fn guarded<T>(
    cancel: &CancellationToken,
    read: impl Future<Output = Result<T, DataChannelError>>,
) -> Result<T, DataChannelError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(DataChannelError::Cancelled),
        result = tokio::time::timeout(TCP_IDLE_TIMEOUT, read) => {
            result.unwrap_or(Err(DataChannelError::Timeout))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_path_rejects_empty() {
        assert!(validate_upload_path("").is_err());
    }

    #[test]
    fn validate_path_rejects_absolute() {
        assert!(validate_upload_path("/etc/passwd").is_err());
    }

    #[test]
    fn validate_path_rejects_parent_traversal() {
        assert!(validate_upload_path("../secret").is_err());
        assert!(validate_upload_path("a/../../etc").is_err());
    }

    #[test]
    fn validate_path_rejects_windows_drive() {
        assert!(validate_upload_path("C:\\Windows").is_err());
    }

    #[test]
    fn validate_path_rejects_unc() {
        assert!(validate_upload_path("\\\\server\\share").is_err());
    }

    #[test]
    fn validate_path_allows_normal() {
        assert!(validate_upload_path("game.exe").is_ok());
        assert!(validate_upload_path("data/level1.bin").is_ok());
        assert!(validate_upload_path("./game.exe").is_ok());
    }

    #[tokio::test]
    async fn server_reject_bad_token() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let server = TcpDataServer::new(dir.path().to_path_buf(), cancel.clone());
        let (info, listener) = server.listen().await.unwrap();

        let (progress_tx, _progress_rx) = mpsc::channel(16);

        // Connect with wrong token.
        let addr = format!("127.0.0.1:{}", info.port);
        let server_task = tokio::spawn(async move {
            server
                .accept_and_receive(listener, &info.token, progress_tx)
                .await
        });

        let mut stream = tokio::net::TcpStream::connect(&addr).await.unwrap();
        // Send wrong token.
        let bad_token = "00000000000000000000000000000000";
        tokio::io::AsyncWriteExt::write_all(&mut stream, bad_token.as_bytes())
            .await
            .unwrap();

        // Read auth response.
        let mut resp = [0u8; 1];
        tokio::io::AsyncReadExt::read_exact(&mut stream, &mut resp)
            .await
            .unwrap();
        assert_eq!(resp[0], crate::wire::AUTH_REJECTED);

        let result = server_task.await.unwrap();
        assert!(result.is_err());
    }

    /// Verify byte-for-byte integrity on a multi-MB transfer (regression for flush/sync bug).
    #[tokio::test]
    async fn large_file_integrity() {
        use crate::client::TcpDataClient;

        let server_dir = tempfile::tempdir().unwrap();
        let client_dir = tempfile::tempdir().unwrap();

        // 10 MB file with a repeating pattern that's easy to verify.
        let size = 10 * 1024 * 1024;
        let original: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let file_path = client_dir.path().join("large_game.bin");
        std::fs::write(&file_path, &original).unwrap();

        let files = vec![(file_path, "large_game.bin".to_string())];

        let cancel = CancellationToken::new();
        let server = TcpDataServer::new(server_dir.path().to_path_buf(), cancel.clone());
        let (info, listener) = server.listen().await.unwrap();

        let addr: std::net::SocketAddr = format!("127.0.0.1:{}", info.port).parse().unwrap();
        let token = info.token.clone();
        let (s_tx, _) = mpsc::channel(64);
        let (c_tx, _) = mpsc::channel(64);

        let server_handle =
            tokio::spawn(async move { server.accept_and_receive(listener, &token, s_tx).await });

        let client_bytes = TcpDataClient::connect_and_send(addr, &info.token, &files, cancel, c_tx)
            .await
            .unwrap();

        let server_bytes = server_handle.await.unwrap().unwrap();

        assert_eq!(client_bytes, size as i64);
        assert_eq!(server_bytes, size as i64);

        let received = std::fs::read(server_dir.path().join("large_game.bin")).unwrap();
        assert_eq!(received.len(), original.len(), "file size mismatch");
        assert_eq!(
            received, original,
            "file content mismatch — data corruption detected"
        );
    }

    #[tokio::test]
    async fn server_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let server = TcpDataServer::new(dir.path().to_path_buf(), cancel.clone());
        let (info, listener) = server.listen().await.unwrap();
        let _ = info; // suppress unused warning

        let (progress_tx, _progress_rx) = mpsc::channel(16);

        // Cancel before anyone connects.
        cancel.cancel();

        let result = server
            .accept_and_receive(listener, "dummy_token_00000000000000000000", progress_tx)
            .await;
        assert!(matches!(result, Err(DataChannelError::Cancelled)));
    }

    /// Verify that a corrupt MD5 checksum is detected by the server.
    #[tokio::test]
    async fn checksum_mismatch_detected() {
        use crate::wire;

        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let server = TcpDataServer::new(dir.path().to_path_buf(), cancel.clone());
        let (info, listener) = server.listen().await.unwrap();

        let (progress_tx, _progress_rx) = mpsc::channel(16);
        let addr = format!("127.0.0.1:{}", info.port);
        let token = info.token.clone();

        let server_task = tokio::spawn(async move {
            server
                .accept_and_receive(listener, &token, progress_tx)
                .await
        });

        // Manual raw client: send token, get auth, send file with WRONG checksum.
        let mut stream = tokio::net::TcpStream::connect(&addr).await.unwrap();

        // Auth handshake.
        tokio::io::AsyncWriteExt::write_all(&mut stream, info.token.as_bytes())
            .await
            .unwrap();
        let mut resp = [0u8; 1];
        tokio::io::AsyncReadExt::read_exact(&mut stream, &mut resp)
            .await
            .unwrap();
        assert_eq!(resp[0], wire::AUTH_OK);

        // Send a file header.
        let path = b"test.bin";
        let data = b"hello world";
        tokio::io::AsyncWriteExt::write_u16(&mut stream, path.len() as u16)
            .await
            .unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut stream, path)
            .await
            .unwrap();
        tokio::io::AsyncWriteExt::write_u64(&mut stream, data.len() as u64)
            .await
            .unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut stream, data)
            .await
            .unwrap();

        // Send a WRONG MD5 checksum (all zeros).
        let bad_md5 = [0u8; 16];
        tokio::io::AsyncWriteExt::write_all(&mut stream, &bad_md5)
            .await
            .unwrap();
        tokio::io::AsyncWriteExt::flush(&mut stream).await.unwrap();

        let result = server_task.await.unwrap();
        assert!(
            matches!(result, Err(DataChannelError::ChecksumMismatch { .. })),
            "expected ChecksumMismatch, got {result:?}"
        );
    }

    /// Verify that a valid checksum + ACK flow works end-to-end for 1 MB.
    #[tokio::test]
    async fn checksum_valid_with_ack() {
        use crate::client::TcpDataClient;

        let server_dir = tempfile::tempdir().unwrap();
        let client_dir = tempfile::tempdir().unwrap();

        // 1 MB file.
        let size = 1024 * 1024;
        let original: Vec<u8> = (0..size).map(|i| (i % 199) as u8).collect();
        let file_path = client_dir.path().join("data.bin");
        std::fs::write(&file_path, &original).unwrap();

        let files = vec![(file_path, "data.bin".to_string())];

        let cancel = CancellationToken::new();
        let server = TcpDataServer::new(server_dir.path().to_path_buf(), cancel.clone());
        let (info, listener) = server.listen().await.unwrap();

        let addr: std::net::SocketAddr = format!("127.0.0.1:{}", info.port).parse().unwrap();
        let token = info.token.clone();
        let (s_tx, _) = mpsc::channel(64);
        let (c_tx, _) = mpsc::channel(64);

        let server_handle =
            tokio::spawn(async move { server.accept_and_receive(listener, &token, s_tx).await });

        let client_bytes = TcpDataClient::connect_and_send(addr, &info.token, &files, cancel, c_tx)
            .await
            .unwrap();

        let server_bytes = server_handle.await.unwrap().unwrap();

        assert_eq!(client_bytes, size as i64);
        assert_eq!(server_bytes, size as i64);

        let received = std::fs::read(server_dir.path().join("data.bin")).unwrap();
        assert_eq!(received, original);
    }
}
