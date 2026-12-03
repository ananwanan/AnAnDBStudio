//! A connection-owned local forward for one database target.
//! Only authenticated, host-key verified SSH connections can bind a listener.

mod known_hosts;

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use russh::client;
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, decode_secret_key};
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{interval, timeout};
use zeroize::Zeroizing;

const MAX_STREAMS: usize = 8;
const MAX_PRIVATE_KEY_BYTES: usize = 256 * 1024;
const CHANNEL_TIMEOUT: Duration = Duration::from_secs(10);

/// Secrets are supplied for this connection by the caller. They have no wire or debug format.
pub enum SshAuthentication {
    Password(Zeroizing<String>),
    PrivateKey {
        path: PathBuf,
        passphrase: Option<Zeroizing<String>>,
    },
}

pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub known_hosts: PathBuf,
    pub authentication: SshAuthentication,
    pub connect_timeout: Duration,
}

pub struct DatabaseEndpoint {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelError {
    InvalidConfiguration,
    KnownHostsUnavailable,
    UnknownHostKey,
    ChangedHostKey,
    RevokedHostKey,
    HostCertificateUnsupported,
    PrivateKeyUnavailable,
    AuthenticationFailed,
    ConnectFailed,
    ConnectTimedOut,
    ListenerFailed,
}

impl fmt::Display for TunnelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidConfiguration => "Invalid SSH or database endpoint configuration",
            Self::KnownHostsUnavailable => "Unable to read the SSH known hosts file",
            Self::UnknownHostKey => "No pinned SSH host key matches this server",
            Self::ChangedHostKey => "The SSH host key has changed",
            Self::RevokedHostKey => "The SSH host key has been revoked",
            Self::HostCertificateUnsupported => "The SSH server presented a host certificate; this connection requires a raw key pin",
            Self::PrivateKeyUnavailable => {
                "Unable to load the SSH private key with this passphrase"
            }
            Self::AuthenticationFailed => "SSH authentication failed",
            Self::ConnectFailed => "SSH transport connection failed",
            Self::ConnectTimedOut => "SSH connection timed out",
            Self::ListenerFailed => "Unable to bind the SSH loopback listener",
        })
    }
}

impl std::error::Error for TunnelError {}

impl From<russh::Error> for TunnelError {
    fn from(_: russh::Error) -> Self {
        Self::ConnectFailed
    }
}

/// Owns the authenticated SSH transport and its local listener.
/// Drop releases the listener and terminates all database streams.
pub struct Tunnel {
    local_addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Tunnel {
    pub async fn connect(config: SshConfig, target: DatabaseEndpoint) -> Result<Self, TunnelError> {
        if !valid_endpoint(&config.host, config.port)
            || !valid_endpoint(&target.host, target.port)
            || config.username.is_empty()
            || config.username.len() > 255
            || config.username.chars().any(char::is_control)
            || !(Duration::from_millis(100)..=Duration::from_secs(120))
                .contains(&config.connect_timeout)
        {
            return Err(TunnelError::InvalidConfiguration);
        }

        timeout(config.connect_timeout, connect(config, target))
            .await
            .map_err(|_| TunnelError::ConnectTimedOut)?
    }

    /// The driver dials this address while retaining the original database hostname for TLS.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn is_alive(&self) -> bool {
        !self.task.is_finished()
    }

    pub async fn close(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn valid_endpoint(host: &str, port: u16) -> bool {
    port != 0
        && !host.is_empty()
        && host.len() <= 253
        && host.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b':' | b'-' | b'_' | b'%')
        })
}

async fn connect(config: SshConfig, target: DatabaseEndpoint) -> Result<Tunnel, TunnelError> {
    let SshConfig {
        host,
        port,
        username,
        known_hosts,
        authentication,
        ..
    } = config;
    let trust = tokio::task::spawn_blocking(move || known_hosts::KnownHosts::read(&known_hosts))
        .await
        .map_err(|_| TunnelError::KnownHostsUnavailable)??;
    let handler = trust.for_host(&host, port);
    let config = client::Config {
        nodelay: true,
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        window_size: 256 * 1024,
        channel_buffer_size: 16,
        ..Default::default()
    };
    let mut session = client::connect(Arc::new(config), (host.as_str(), port), handler).await?;
    let auth = match authentication {
        SshAuthentication::Password(password) => {
            if password.is_empty() || password.len() > 16 * 1024 {
                return Err(TunnelError::InvalidConfiguration);
            }
            session
                .authenticate_password(username, password.as_str())
                .await
        }
        SshAuthentication::PrivateKey { path, passphrase } => {
            if passphrase
                .as_ref()
                .is_some_and(|value| value.len() > 16 * 1024)
            {
                return Err(TunnelError::InvalidConfiguration);
            }
            let key = tokio::task::spawn_blocking(move || {
                read_private_key(&path, passphrase.as_ref().map(|value| value.as_str()))
            })
            .await
            .map_err(|_| TunnelError::PrivateKeyUnavailable)??;
            let hash = session.best_supported_rsa_hash().await?.flatten();
            session
                .authenticate_publickey(username, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
        }
    }
    .map_err(|_| TunnelError::AuthenticationFailed)?;
    if !auth.success() {
        return Err(TunnelError::AuthenticationFailed);
    }

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| TunnelError::ListenerFailed)?;
    let local_addr = listener
        .local_addr()
        .map_err(|_| TunnelError::ListenerFailed)?;
    let task = tokio::spawn(forward(listener, session, target));
    Ok(Tunnel { local_addr, task })
}

fn read_regular_file(path: &Path, max: usize, output: &mut String) -> io::Result<()> {
    let metadata = path.metadata()?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid SSH file",
        ));
    }
    File::open(path)?
        .take(max as u64 + 1)
        .read_to_string(output)?;
    if output.len() > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "SSH file exceeds limit",
        ));
    }
    Ok(())
}

fn read_private_key(path: &Path, passphrase: Option<&str>) -> Result<PrivateKey, TunnelError> {
    let mut key = Zeroizing::new(String::new());
    read_regular_file(path, MAX_PRIVATE_KEY_BYTES, &mut key)
        .map_err(|_| TunnelError::PrivateKeyUnavailable)?;
    decode_secret_key(&key, passphrase).map_err(|_| TunnelError::PrivateKeyUnavailable)
}

async fn forward(
    listener: TcpListener,
    session: client::Handle<known_hosts::PinnedHost>,
    target: DatabaseEndpoint,
) {
    let session = Arc::new(session);
    let target = Arc::new(target);
    let mut streams = JoinSet::new();
    let mut health_checks = interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            _ = health_checks.tick() => {
                if session.is_closed() {
                    break;
                }
            }
            _ = streams.join_next(), if !streams.is_empty() => {}
            accepted = listener.accept() => {
                let Ok((stream, origin)) = accepted else { break };
                if streams.len() >= MAX_STREAMS {
                    drop(stream);
                    continue;
                }
                streams.spawn(relay(stream, origin, session.clone(), target.clone()));
            }
        }
    }
}

async fn relay(
    mut stream: TcpStream,
    origin: SocketAddr,
    session: Arc<client::Handle<known_hosts::PinnedHost>>,
    target: Arc<DatabaseEndpoint>,
) {
    let channel = timeout(
        CHANNEL_TIMEOUT,
        session.channel_open_direct_tcpip(
            target.host.clone(),
            target.port.into(),
            origin.ip().to_string(),
            origin.port().into(),
        ),
    )
    .await;
    if let Ok(Ok(channel)) = channel {
        let mut tunnel_stream = channel.into_stream();
        let _ = copy_bidirectional(&mut stream, &mut tunnel_stream).await;
    }
}
