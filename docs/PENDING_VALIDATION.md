# Pending validation

## Historical baseline

M0–M4 implementation is treated as the starting point per maintainer direction. Historical Ubuntu cancellation/timeout, Windows IME, Dockview drag/drop, abrupt power loss, cross-platform regression and stress testing remain deferred. Existing acceptance evidence is unchanged.

## M5 metadata slice

Actually executed: Python sqlite3 3.46.1 in-memory smoke check of the four new parameterized PRAGMA queries. Observed composite foreign key (two rows), expression index (cid=-2, DESC), partial index, unique index origin and STRICT/WITHOUT ROWID flags. This is a SQL compatibility smoke check, not a Rust or application test.

Not executed:
- cargo fmt --all -- --check
- cargo check -p anandb-driver-sqlite
- cargo test -p anandb-driver-sqlite
- cargo clippy --workspace --all-targets
- pnpm typecheck; pnpm test; pnpm build
- Desktop schema discovery and Explorer display on Windows/Linux/macOS
- Existing schema fixtures, virtual/shadow tables, invalid or oversized DDL, relation budget exhaustion and stale schema snapshot behavior
- M5 migration safety tests (migration not implemented)

Execution blocker: GitHub DNS resolution fails in the shell; cargo, rustc and pnpm are not installed. GitHub connector can edit remote files and branches but cannot execute repository commands. Do not mark any unexecuted check as passed.

## M5 dependency inspection slice

Actually executed: Python sqlite3 3.46.1 in-memory smoke check: create a table, begin IMMEDIATE, add a column, set schema_version back to its original integer, inspect table_xinfo, then roll back. The column change remained observable with the reused cookie and rollback restored the original structure. This checks SQLite semantics only, not the Rust implementation.

Added, not run: Rust tests for case-insensitive dependency identity, owned and inbound references, unresolved view/trigger SQL, same-cookie structural changes and rollback; frontend IPC test for valid reports, contradictory completeness, wrong schemas and duplicate identities.

Pending: Rust compile/format/test, TypeScript typecheck and Vitest, Explorer report desktop smoke test, connection close/refresh behavior and oversized report cases. Global TypeScript is present but the checked-out project and its dependencies are unavailable in the shell. No compile or application test pass is claimed.

## Later milestones

M6–M10 remain planned; do not count their tests as implemented or passed. Add concrete tests and environments with each feature.
