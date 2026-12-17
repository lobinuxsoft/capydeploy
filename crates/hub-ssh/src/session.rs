//! SSH session with key auth and `known_hosts` verification.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use russh::client::{self, Handle};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};

use crate::SshError;

/// Where and how to connect.
#[derive(Debug, Clone)]
pub struct SshTarget {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub key_path: PathBuf,
}

/// How the host key check went, filled in by the handler.
#[derive(Default)]
struct HostVerdict {
    error: Option<SshError>,
}

pub(crate) struct HostCheck {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    /// Fingerprint the user confirmed; an unknown key matching it is learned.
    accept: Option<String>,
    verdict: Arc<Mutex<HostVerdict>>,
}

impl HostCheck {
    fn reject(&self, error: SshError) -> Result<bool, russh::Error> {
        self.verdict
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .error = Some(error);
        Ok(false)
    }

    fn learn(&self, key: &PublicKey) -> Result<bool, russh::Error> {
        let learned = russh::keys::known_hosts::learn_known_hosts_path(
            &self.host,
            self.port,
            key,
            &self.known_hosts,
        );
        if let Err(e) = learned {
            return self.reject(SshError::Key(format!("failed to record host key: {e}")));
        }
        restrict_permissions(&self.known_hosts);
        Ok(true)
    }
}

impl client::Handler for HostCheck {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_key else {
            return self.reject(SshError::Key("host certificates are not supported".into()));
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();

        match russh::keys::check_known_hosts_path(&self.host, self.port, key, &self.known_hosts) {
            Ok(true) => Ok(true),
            Ok(false) if self.accept.as_deref() == Some(fingerprint.as_str()) => self.learn(key),
            Ok(false) => self.reject(SshError::UnknownHost {
                host: self.host.clone(),
                fingerprint,
            }),
            Err(russh::keys::Error::KeyChanged { .. }) => self.reject(SshError::HostKeyChanged {
                host: self.host.clone(),
                fingerprint,
            }),
            Err(e) => self.reject(SshError::Key(format!("failed to read known_hosts: {e}"))),
        }
    }
}

/// An authenticated SSH connection. Cheap to clone.
#[derive(Clone)]
pub struct SshSession {
    handle: Arc<Handle<HostCheck>>,
}

impl SshSession {
    /// Connects and authenticates; fails with [`SshError::UnknownHost`] on first contact.
    pub async fn connect(
        target: &SshTarget,
        known_hosts: &Path,
        passphrase: Option<&str>,
    ) -> Result<Self, SshError> {
        Self::open(target, known_hosts, passphrase, None).await
    }

    /// Connects, recording the host key if it matches the fingerprint the user confirmed.
    pub async fn trust(
        target: &SshTarget,
        known_hosts: &Path,
        passphrase: Option<&str>,
        fingerprint: &str,
    ) -> Result<Self, SshError> {
        Self::open(
            target,
            known_hosts,
            passphrase,
            Some(fingerprint.to_owned()),
        )
        .await
    }

    async fn open(
        target: &SshTarget,
        known_hosts: &Path,
        passphrase: Option<&str>,
        accept: Option<String>,
    ) -> Result<Self, SshError> {
        let key = russh::keys::load_secret_key(&target.key_path, passphrase)
            .map_err(|e| SshError::Key(format!("failed to load private key: {e}")))?;

        let verdict = Arc::new(Mutex::new(HostVerdict::default()));
        let handler = HostCheck {
            host: target.host.clone(),
            port: target.port,
            known_hosts: known_hosts.to_owned(),
            accept,
            verdict: verdict.clone(),
        };
        let config = Arc::new(client::Config {
            nodelay: true,
            ..Default::default()
        });

        let connected = client::connect(config, (target.host.as_str(), target.port), handler).await;
        let mut handle = match connected {
            Ok(h) => h,
            Err(e) => {
                let rejected = verdict
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .error
                    .take();
                return Err(rejected.unwrap_or_else(|| SshError::from(e)));
            }
        };

        let hash = handle.best_supported_rsa_hash().await?.flatten();
        let auth = handle
            .authenticate_publickey(
                target.user.clone(),
                PrivateKeyWithHashAlg::new(Arc::new(key), hash),
            )
            .await?;
        if !auth.success() {
            return Err(SshError::AuthFailed(target.user.clone()));
        }

        Ok(Self {
            handle: Arc::new(handle),
        })
    }

    pub(crate) fn handle(&self) -> &Handle<HostCheck> {
        &self.handle
    }

    /// Closes the connection.
    pub async fn close(&self) {
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
    }
}

/// known_hosts holds no secrets, but it is the Hub's trust store: keep it private.
fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}
