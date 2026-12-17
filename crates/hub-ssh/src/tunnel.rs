//! Local port-forward to a loopback port on the target (`ssh -L`).

use std::net::SocketAddr;

use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::{SshError, SshSession};

/// A local listener forwarding to `127.0.0.1:<port>` on the target.
/// The forward stops when this is dropped.
pub struct Tunnel {
    local: SocketAddr,
    task: JoinHandle<()>,
}

impl Tunnel {
    /// Local address to connect to instead of the remote port.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl SshSession {
    /// Forwards an ephemeral local port to `127.0.0.1:remote_port` on the target.
    ///
    /// Binds loopback only: the remote port must never be reachable from the LAN.
    pub async fn forward(&self, remote_port: u16) -> Result<Tunnel, SshError> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let local = listener.local_addr()?;
        let session = self.clone();

        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, peer)) = listener.accept().await else {
                    break;
                };
                let session = session.clone();
                tokio::spawn(async move {
                    let channel = session
                        .handle()
                        .channel_open_direct_tcpip(
                            "127.0.0.1",
                            u32::from(remote_port),
                            peer.ip().to_string(),
                            u32::from(peer.port()),
                        )
                        .await;
                    let channel = match channel {
                        Ok(c) => c,
                        Err(e) => {
                            tracing::warn!("failed to open SSH forward channel: {e}");
                            return;
                        }
                    };
                    let mut stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                });
            }
        });

        Ok(Tunnel { local, task })
    }
}
