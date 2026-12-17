//! Error type for the SSH transport.

/// Errors from the SSH transport.
#[derive(Debug, thiserror::Error)]
pub enum SshError {
    /// The host key is not in `known_hosts` yet; the user must confirm it.
    #[error("unknown host key for {host}: {fingerprint}")]
    UnknownHost { host: String, fingerprint: String },

    /// The host key differs from the recorded one (possible MITM).
    #[error("host key for {host} changed: {fingerprint}")]
    HostKeyChanged { host: String, fingerprint: String },

    #[error("SSH key error: {0}")]
    Key(String),

    #[error("SSH authentication failed for user {0}")]
    AuthFailed(String),

    #[error("SSH connection error: {0}")]
    Connection(String),

    #[error("SFTP error: {0}")]
    Sftp(String),

    /// A remote command exited with a non-zero status.
    #[error("remote command failed ({status}): {stderr}")]
    Remote { status: u32, stderr: String },

    /// Data returned by the target failed validation.
    #[error("invalid data from target: {0}")]
    Invalid(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("cancelled")]
    Cancelled,
}

impl From<russh::Error> for SshError {
    fn from(e: russh::Error) -> Self {
        Self::Connection(e.to_string())
    }
}

impl From<russh_sftp::client::error::Error> for SshError {
    fn from(e: russh_sftp::client::error::Error) -> Self {
        Self::Sftp(e.to_string())
    }
}
