use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use russh::client;
use russh::keys::{PublicKey, PublicKeyOrCertificate};
use sha1::Sha1;

use crate::{TunnelError, read_regular_file};

const MAX_KNOWN_HOSTS_BYTES: usize = 1024 * 1024;

pub(crate) struct KnownHosts(String);

impl KnownHosts {
    pub(crate) fn read(path: &Path) -> Result<Self, TunnelError> {
        let mut entries = String::new();
        read_regular_file(path, MAX_KNOWN_HOSTS_BYTES, &mut entries)
            .map_err(|_| TunnelError::KnownHostsUnavailable)?;
        Ok(Self(entries))
    }

    pub(crate) fn for_host(self, hostname: &str, port: u16) -> PinnedHost {
        let host = if port == 22 {
            hostname.to_ascii_lowercase()
        } else {
            format!("[{}]:{port}", hostname.to_ascii_lowercase())
        };
        PinnedHost {
            host,
            entries: self.0,
        }
    }
}

pub(crate) struct PinnedHost {
    host: String,
    entries: String,
}

impl PinnedHost {
    fn verify(&self, key: &PublicKey) -> Result<(), TunnelError> {
        let mut pinned = false;
        let mut other_key = false;
        for line in self.entries.lines() {
            let mut fields = line.split_ascii_whitespace();
            let Some(first) = fields.next() else { continue };
            if first.starts_with('#') {
                continue;
            }
            let (marker, patterns) = if first.starts_with('@') {
                (Some(first), fields.next().unwrap_or(""))
            } else {
                (None, first)
            };
            if !matches_host(&self.host, patterns) {
                continue;
            }
            let Some((algorithm, encoded)) = fields.next().zip(fields.next()) else {
                return Err(TunnelError::KnownHostsUnavailable);
            };
            let recorded = PublicKey::from_openssh(&format!("{algorithm} {encoded}"))
                .map_err(|_| TunnelError::KnownHostsUnavailable)?;
            let same = recorded.key_data() == key.key_data();
            match marker {
                Some("@revoked") if same => return Err(TunnelError::RevokedHostKey),
                None if same => pinned = true,
                None => other_key = true,
                _ => {}
            }
        }
        if pinned {
            Ok(())
        } else if other_key {
            Err(TunnelError::ChangedHostKey)
        } else {
            Err(TunnelError::UnknownHostKey)
        }
    }
}

impl client::Handler for PinnedHost {
    type Error = TunnelError;

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        if server_key.certificate().is_some() {
            return Err(TunnelError::HostCertificateUnsupported);
        }
        self.verify(&server_key.public_key())?;
        Ok(true)
    }
}

fn matches_host(host: &str, patterns: &str) -> bool {
    let mut positive = false;
    for pattern in patterns.split(',') {
        if let Some(negative) = pattern.strip_prefix('!') {
            if matches_pattern(host, negative) {
                return false;
            }
        } else if matches_pattern(host, pattern) {
            positive = true;
        }
    }
    positive
}

fn matches_pattern(host: &str, pattern: &str) -> bool {
    if let Some(encoded) = pattern.strip_prefix("|1|") {
        let Some((salt, hash)) = encoded.split_once('|') else {
            return false;
        };
        let (Ok(salt), Ok(hash)) = (STANDARD.decode(salt), STANDARD.decode(hash)) else {
            return false;
        };
        if salt.len() != 20 || hash.len() != 20 {
            return false;
        }
        return Hmac::<Sha1>::new_from_slice(&salt).is_ok_and(|mac| {
            mac.chain_update(host.as_bytes())
                .verify_slice(&hash)
                .is_ok()
        });
    }
    matches_wildcards(host.as_bytes(), pattern.as_bytes())
}

fn matches_wildcards(host: &[u8], mut pattern: &[u8]) -> bool {
    let mut consumed = 0;
    let mut star = None;
    while let Some(&byte) = host.get(consumed) {
        match pattern.split_first() {
            Some((&b'*', tail)) => {
                star = Some((consumed, tail));
                pattern = tail;
            }
            Some((&expected, tail)) if expected == b'?' || byte.eq_ignore_ascii_case(&expected) => {
                consumed += 1;
                pattern = tail;
            }
            _ => {
                let Some((offset, remaining)) = star else {
                    return false;
                };
                consumed = offset + 1;
                pattern = remaining;
                star = Some((consumed, remaining));
            }
        }
    }
    pattern.iter().all(|&byte| byte == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_literal_port_wildcard_and_negated_hosts() {
        assert!(matches_host("[host]:2222", "[host]:2222"));
        assert!(!matches_host("host", "[host]:2222"));
        assert!(matches_host(
            "ab.example.org",
            "*.EXAMPLE.org,!bad.example.org"
        ));
        assert!(!matches_host(
            "bad.example.org",
            "*.example.org,!bad.example.org"
        ));
        assert!(matches_host("ab.example.org", "a?.example.org"));
        assert!(!matches_host("abc.example.org", "a?.example.org"));
    }

    #[test]
    fn matches_openssh_hashed_hostnames() {
        let salt = [7; 20];
        let hash = Hmac::<Sha1>::new_from_slice(&salt)
            .unwrap()
            .chain_update(b"[host]:2222")
            .finalize()
            .into_bytes();
        let pattern = format!("|1|{}|{}", STANDARD.encode(salt), STANDARD.encode(hash));
        assert!(matches_host("[host]:2222", &pattern));
        assert!(!matches_host("host", &pattern));
        assert!(!matches_host("host", "|1|malformed"));
    }
}
