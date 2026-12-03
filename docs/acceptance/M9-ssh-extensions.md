# M9.1 SSH and M9.6 built-in driver registry

## Checks observed

- Linux, Rust stable. `cargo test -p anandb-extensions -p anandb-ssh` passed 7 tests on the forwarding and registry core. Local SSH client/server tests verified actual byte transfer, password authentication, encrypted private-key authentication, listener and stream closure, and rejection of unknown, changed and revoked host keys before authentication.
- `cargo clippy -p anandb-extensions -p anandb-ssh --all-targets -- -D warnings` passed on the same code.
- `pnpm typecheck` passed on the combined PostgreSQL and SSH desktop source. Three frontend tests passed for connection and test submission, validation, and opaque file selections.
- `node --test scripts/m05-security.test.mjs` passed all four IPC registration, permissions, CSP and plugin checks on the combined source.

## Pending

Run the final integrated native build and exercise the SSH form against PostgreSQL, MySQL and MariaDB over a real SSH server on each target platform, including hostname-verifying database TLS. Verify the OS file picker and protected handling of private-key files during application close. Exercise transport loss against an active database query and check the subsequent connection status. The test suite uses a local SSH server with a TCP echo destination to keep the transport tests independent of a database installation.
