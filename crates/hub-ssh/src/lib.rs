//! Agentless SSH transport for the Hub: SFTP for files, an SSH tunnel to
//! Steam's loopback CEF debugger for shortcuts and artwork.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod browse;
mod error;
mod exec;
mod remote;
mod session;
mod sftp;
mod tunnel;

pub use browse::RemoteEntry;
pub use error::SshError;
pub use exec::{ExecOutput, sh_quote};
pub use remote::{CEF_DEBUG_FILE, SteamLayout, is_within};
pub use session::{SshSession, SshTarget};
pub use sftp::{Sftp, UploadItem};
pub use tunnel::Tunnel;
