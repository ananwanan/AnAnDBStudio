use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anandb_ssh::{DatabaseEndpoint, SshAuthentication, SshConfig, Tunnel, TunnelError};
use russh::Channel;
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, PrivateKey, PublicKey};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use zeroize::Zeroizing;

struct TestSsh {
    destination: SocketAddr,
    auth_attempts: Arc<AtomicUsize>,
    permitted_key: PublicKey,
}

impl server::Handler for TestSsh {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.auth_attempts.fetch_add(1, Ordering::Relaxed);
        Ok(if user == "fixture" && password == "test-local-fixture" {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.auth_attempts.fetch_add(1, Ordering::Relaxed);
        Ok(
            if user == "fixture" && key.public_key.key_data() == self.permitted_key.key_data() {
                Auth::Accept
            } else {
                Auth::reject()
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        if host_to_connect != self.destination.ip().to_string()
            || port_to_connect != u32::from(self.destination.port())
        {
            return Ok(());
        }
        let mut tcp = TcpStream::connect(self.destination).await?;
        reply.accept().await;
        tokio::spawn(async move {
            let _ = copy_bidirectional(&mut channel.into_stream(), &mut tcp).await;
        });
        Ok(())
    }
}

struct Fixture {
    local_ssh: SocketAddr,
    target: SocketAddr,
    port_listener: JoinHandle<()>,
    target_listener: JoinHandle<()>,
    files: TempDir,
    trusted_key: PublicKey,
    key_file: PathBuf,
    attempts: Arc<AtomicUsize>,
}

impl Fixture {
    async fn new() -> Self {
        let echo = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let target = echo.local_addr().unwrap();
        let target_listener = tokio::spawn(async move {
            while let Ok((mut tcp, _)) = echo.accept().await {
                tokio::spawn(async move {
                    let (mut read, mut write) = tcp.split();
                    let _ = tokio::io::copy(&mut read, &mut write).await;
                });
            }
        });
        let ssh = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let local_ssh = ssh.local_addr().unwrap();
        let private = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let trusted_key = private.public_key().clone();
        let client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let permitted_key = client_key.public_key().clone();
        let config = Arc::new(server::Config {
            keys: vec![private],
            auth_rejection_time: Duration::ZERO,
            ..Default::default()
        });
        let attempts = Arc::new(AtomicUsize::new(0));
        let auth_attempts = attempts.clone();
        let port_listener = tokio::spawn(async move {
            while let Ok((socket, _)) = ssh.accept().await {
                let config = config.clone();
                let handler = TestSsh {
                    destination: target,
                    auth_attempts: auth_attempts.clone(),
                    permitted_key: permitted_key.clone(),
                };
                tokio::spawn(async move {
                    if let Ok(session) = server::run_stream(config, socket, handler).await {
                        let _ = session.await;
                    }
                });
            }
        });
        let files = tempfile::tempdir().unwrap();
        let key_file = files.path().join("client_key");
        let encrypted = client_key
            .encrypt(&mut rand::rng(), b"unit-test-passphrase")
            .unwrap();
        std::fs::write(
            &key_file,
            encrypted.to_openssh(LineEnding::LF).unwrap().as_bytes(),
        )
        .unwrap();
        Self {
            local_ssh,
            target,
            port_listener,
            target_listener,
            trusted_key,
            files,
            key_file,
            attempts,
        }
    }

    fn known_hosts_line(&self, key: &PublicKey) -> String {
        format!(
            "[{}]:{} {}",
            self.local_ssh.ip(),
            self.local_ssh.port(),
            key.to_openssh().unwrap()
        )
    }

    async fn connect(
        &self,
        hosts: &str,
        authentication: SshAuthentication,
    ) -> Result<Tunnel, TunnelError> {
        let known_hosts = self.files.path().join("known_hosts");
        std::fs::write(&known_hosts, hosts).unwrap();
        Tunnel::connect(
            SshConfig {
                host: self.local_ssh.ip().to_string(),
                port: self.local_ssh.port(),
                username: "fixture".into(),
                known_hosts,
                authentication,
                connect_timeout: Duration::from_secs(5),
            },
            DatabaseEndpoint {
                host: self.target.ip().to_string(),
                port: self.target.port(),
            },
        )
        .await
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.port_listener.abort();
        self.target_listener.abort();
    }
}

async fn exchange(addr: SocketAddr) -> TcpStream {
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    tcp.write_all(b"forward traffic").await.unwrap();
    let mut response = [0; 15];
    timeout(Duration::from_secs(2), tcp.read_exact(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&response, b"forward traffic");
    tcp
}

fn password() -> SshAuthentication {
    SshAuthentication::Password(Zeroizing::new("test-local-fixture".into()))
}

#[tokio::test]
async fn forwards_password_authenticated_stream_and_closes_listener_and_streams() {
    let fixture = Fixture::new().await;
    let tunnel = fixture
        .connect(&fixture.known_hosts_line(&fixture.trusted_key), password())
        .await
        .unwrap();
    assert!(tunnel.is_alive());
    let addr = tunnel.local_addr();
    assert!(addr.ip().is_loopback());
    let mut stream = exchange(addr).await;
    let _second = exchange(addr).await;
    tunnel.close().await;
    assert!(TcpStream::connect(addr).await.is_err());
    let mut byte = [0];
    assert!(matches!(
        timeout(Duration::from_secs(2), stream.read(&mut byte))
            .await
            .unwrap(),
        Ok(0) | Err(_)
    ));
}

#[tokio::test]
async fn forwards_encrypted_private_key_authentication() {
    let fixture = Fixture::new().await;
    let tunnel = fixture
        .connect(
            &fixture.known_hosts_line(&fixture.trusted_key),
            SshAuthentication::PrivateKey {
                path: fixture.key_file.clone(),
                passphrase: Some(Zeroizing::new("unit-test-passphrase".into())),
            },
        )
        .await
        .unwrap();
    let _ = exchange(tunnel.local_addr()).await;
}

#[tokio::test]
async fn rejects_unverified_host_keys_before_authentication() {
    let fixture = Fixture::new().await;
    let unrelated = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let trusted = fixture.known_hosts_line(&fixture.trusted_key);
    for (hosts, expected) in [
        (String::new(), TunnelError::UnknownHostKey),
        (
            fixture.known_hosts_line(unrelated.public_key()),
            TunnelError::ChangedHostKey,
        ),
        (
            format!("{trusted}\n@revoked {trusted}"),
            TunnelError::RevokedHostKey,
        ),
    ] {
        assert!(
            matches!(fixture.connect(&hosts, password()).await, Err(error) if error == expected)
        );
    }
    assert_eq!(fixture.attempts.load(Ordering::Relaxed), 0);
}
