# SSH forwarding security

The SSH transport verifies a pinned host key before sending any authentication material. It accepts exact names, OpenSSH hashed names, bracketed host-and-port entries and wildcard lists with negation. Matching revoked keys are rejected. Unknown and changed keys are rejected, and the application does not learn SSH keys automatically. Host certificates and certificate-authority entries are outside the pinned key workflow.

Each database connection owns a forward with an ephemeral IPv4 loopback listener and a fixed database host and port. The database driver preserves the original database hostname for TLS verification. The SSH server resolves the forwarded database hostname. The listener stays inside the desktop backend and supports up to eight simultaneous streams for one connection. Local OS processes that can access loopback may connect to that listener while it is active. Database authentication remains required, and a connection should retain TLS when the segment between the SSH server and database requires encryption.

Private keys are read from the selected local file and held in memory. Passwords, passphrases and decrypted private keys are not written to application files or logs. Application diagnostics exclude SSH transport protocol internals. The file and channel limits prevent unbounded reads or relays. A closed connection releases its listener and streams. SSH keepalives detect loss of the underlying session.

Direct dependencies specific to forwarding are `russh` (Apache-2.0), `base64`, `hmac`, `sha1` and `zeroize` (MIT OR Apache-2.0), and Tokio (MIT). The `ring` cryptographic backend is Apache-2.0 AND ISC, with bundled upstream notices. SHA-1 is used only to match existing OpenSSH hashed hostnames, not to verify new signatures.

Desktop file selection returns an in-memory, expiring, file-kind-specific token. The remote connection commands accept this token instead of a path, and they never return the generated loopback address. Files that were selected for a different purpose cannot be reused. The application permits four concurrent tunnel handshakes and leaves an active tunnel owned by the associated database worker.
