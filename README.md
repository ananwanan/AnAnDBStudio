# AnAnDB Studio

[简体中文](README.zh-CN.md)

> A modern, cross-platform database management studio.

[![Desktop](https://img.shields.io/badge/desktop-Windows%20%7C%20Linux%20%7C%20macOS-informational)](#technical-stack)

AnAnDB Studio is a professional desktop database manager in the vein of **Navicat and DBeaver**, built with **Tauri 2, Rust, React, and TypeScript**. The workbench supports SQLite 3, PostgreSQL, MySQL, and MariaDB.

The M0–M10 implementations are integrated into `dev` and `main`. The current build version is `0.1.0`, and the stable release target is `v1.0.0`. Cross-platform installation, signed updates, and some database workflows still require validation. [Build version](package.json) · [Development progress](docs/DEVELOPMENT_PROGRESS.md) · [Pending validation](docs/PENDING_VALIDATION.md)

## Features

- **SQL IDE** with multiple editor tabs, dialect highlighting and completion, execution history, error locations, and query cancellation. Use the database dialect's `EXPLAIN` to view query plans.
- **Database explorer** for managing connections and browsing or searching tables, columns, indexes, views, and triggers.
- **Data grid** with virtual scrolling, batch loading, filtering, sorting, copy and paste, accurate BLOB and NULL display, and controlled editing.
- **Data safety** through change-set previews, transaction commits and rollbacks, read-only connections, and explicit confirmation for destructive operations.
- **Visual schema tools** with table and index designers, DDL previews, and safe SQLite migrations.
- **Import, export, and maintenance** with CSV, TSV, JSON, SQL dumps, online backup, and restore for SQLite. Remote query results support four export formats, and editable remote tables support transactional JSON Lines imports of up to 64 rows per batch. [File operations guide](docs/user-guide/database-workbench.md#导入导出与维护)
- **Remote connections and schema analysis** with TLS, system credential storage, and SSH tunnels. ER diagrams use database foreign keys. Schema comparison works within the same engine and provides limited synchronization SQL previews. [Driver capabilities](docs/DEVELOPMENT_PROGRESS.md#驱动能力) · [Advanced workbench](docs/user-guide/advanced-workbench.md)
- **Cross-platform desktop packaging** for Windows, Linux, and macOS. Platform installers and signed artifacts still require validation. [Maintainer release procedure](docs/release/maintainer.md)

## Technical stack

| Layer | Technology | Responsibility |
| --- | --- | --- |
| Desktop shell | Tauri 2 | Desktop window, capabilities, IPC, packaging |
| Backend | Rust (stable) | Database access, schema operations, query jobs |
| Frontend | React + TypeScript + Vite | Workbench UI |
| UI components | shadcn/ui + Tailwind CSS | Theme and shared controls |
| SQL editor | Monaco Editor | SQL editing experience |
| Data grid | AG Grid Community | Virtualized result display and editing |
| Workspace | Dockview | Tabs, docking, split panels, layout persistence |
| Frontend state | React `useSyncExternalStore` | Shared connection and schema state |
| SQLite driver | rusqlite | SQLite connections, schema changes and file operations |
| PostgreSQL driver | tokio-postgres | PostgreSQL catalog, typed queries and transaction handling |
| MySQL / MariaDB driver | mysql_async | Engine-specific catalog, typed queries and mutation plans |
| Async orchestration | Tokio + dedicated DB workers | Job control, cancellation and messages |
| Transport | Tauri commands + channels | Typed request/response and incremental results |

Dependency versions are recorded in the Cargo and pnpm lockfiles. [Third-party licenses](docs/release/third-party-licenses.md)

## Architecture

**The database core must not depend on Tauri or React.** Tauri adapts native commands and React presents the workbench. Drivers own database-specific behavior.

```text
React + TypeScript
  ├── Dockview workbench / Monaco SQL editor / AG Grid
  └── Typed frontend service layer
                  │
         Tauri Commands / Channels
                  │
          Rust desktop adapter
                  │
       Application / Query services
         ├── Connections and jobs
         ├── Result streaming / cancellation
         ├── Change sets / transactions
         └── Schema models and capabilities
                  │
            Driver interface
         ├── SQLite 3
         ├── PostgreSQL (M7)
         └── MySQL / MariaDB (M8)
```

### Repository layout

```text
src/                       React workbench, services, stores and localization
src-tauri/                  Native commands, permissions and desktop packaging
crates/
  anandb-core/              Driver contracts and typed values
  anandb-query/             Query jobs, paging and exports
  anandb-driver-sqlite/     SQLite driver and file tooling
  anandb-driver-pg/         PostgreSQL driver
  anandb-driver-mysql/      MySQL and MariaDB driver
  anandb-ssh/               SSH tunneling and host key verification
  anandb-extensions/        Built-in driver registration and permissions
tests/integration/          Database fixtures
docs/                       Guides, architecture, milestones and acceptance
.github/workflows/          CI, desktop packages and release preparation
```

## Development roadmap

The table lists the scope and acceptance targets for each milestone. Completed checks and pending validation are tracked separately. [M5–M10 development progress](docs/DEVELOPMENT_PROGRESS.md) · [Pending validation](docs/PENDING_VALIDATION.md)

| Milestone | Scope | Minimum acceptance |
| --- | --- | --- |
| **M0 — Foundation** | Tauri/React app, Rust workspace, theme, docking, IPC, CI | Desktop shell starts; layout persists; Windows/Linux build checks pass |
| **M1 — SQLite Core** | Open/close, read-only mode, connections, explorer, schema metadata | Open a real SQLite DB and correctly browse its objects |
| **M2 — SQL IDE** | Monaco tabs, multi-statement execution, errors, history, cancellation | Execute SQL and report individual errors without blocking UI |
| **M3 — Data Browser** | Result tabs, virtual grid, paging/streaming, filters, sorting | Large results are browsable without full-table materialization |
| **M4 — Data Editing** | INSERT/UPDATE/DELETE, change sets, transactions, commit/rollback | All edits are auditable and reversible before commit; **v0.1.0 MVP** |
| **M5 — Schema Designer** | Tables, columns, indexes, views, DDL preview, migrations | Schema changes validated; SQLite table rebuilds are recoverable |
| **M6 — Import/Export & Maintenance** | CSV/JSON/SQL, backup, integrity checks | Round-trip data checks; **target v0.5.0 SQLite edition** |
| **M7 — PostgreSQL** | Driver, schemas, SQL dialect/types, connection management | Database-specific tests pass |
| **M8 — MySQL/MariaDB** | Driver, types, dialect and metadata | Database-specific tests pass; **target v0.8.0** |
| **M9 — Advanced Tools** | SSH, ER diagrams, schema comparison, extension design | Security/performance review of advanced features |
| **M10 — Release** | Windows/Linux/macOS packaging, signing, QA, release process | Release gates pass; **target v1.0.0** |

See the acceptance records for the implementation and verification of [M0 Foundation](docs/acceptance/M0.md), [M1 Connections and Catalog](docs/acceptance/M1.md), [M2 SQL IDE](docs/acceptance/M2.md), [M3 Data Browser](docs/acceptance/M3.md), and [M4 Data Editing](docs/acceptance/M4.md).

### M4 SQLite data editing

1. Open a read-write SQLite connection and double-click a regular table in the Explorer. Double-click a cell or press F2 to edit it. Press Enter to stage the edit or Esc to cancel.
2. Use the add-row action to set column types and values. Use the delete-selected-rows action to mark existing rows for deletion, or use the change-set view to discard pending inserts.
3. Review row identities, original and new values, and the number of deletions before saving. The grid reloads the table after the batch succeeds. If the save fails, the draft is retained so you can review and correct it.

Changes are committed per table, with a limit of 256 rows and 1 MiB per batch. Read-only connections, arbitrary SQL results, tables without a unique row identity, and rows with truncated previews stay read-only. SQLite persists committed writes. Discarding changes clears the current draft. [M4 roadmap](docs/roadmap/M4.md) · [Architecture and limits](docs/architecture/M4-data-editing.md) · [Platform acceptance](docs/acceptance/M4.md)

## Engineering invariants

1. **Data safety first.** Default to safe actions; explicit confirmation for destructive commands. Never silently commit user edits.
2. **SQLite correctness.** Preserve `NULL`, BLOB, TEXT, INTEGER (including values outside JavaScript's safe integer range), REAL and duplicate result-column names without lossy conversions.
3. **Editable-row identity.** Require a stable primary key or valid row identifier before enabling in-place modification; otherwise keep results read-only.
4. **Responsive UI.** Do not run blocking SQL on the UI thread. Use dedicated database workers and cancellation-aware jobs.
5. **Bounded memory.** Use pagination/streaming and virtualized rows; never eagerly collect arbitrary result sets into a giant JSON payload.
6. **Transactional editing.** Separate persisted rows from pending edits; verify affected-row counts and support rollback.
7. **Capability-based drivers.** Common interfaces model capabilities explicitly; do not assume all databases share SQLite SQL or DDL semantics.
8. **Least privilege.** Minimize Tauri capabilities; do not expose arbitrary filesystem or shell access to frontend code.
9. **No secret leaks.** Do not commit credentials or log connection secrets, query parameters with sensitive data, or raw DB content.
10. **Tests are required.** Favor Rust unit/integration tests and automated UI checks, plus manual acceptance for platform-specific interactions.

## Development workflow

- `dev` integrates features, fixes, and documentation updates.
- `main` receives integrated changes selected for promotion. Formal releases follow the validation and signing process.
- `feat/*` is for focused feature development.

Platform check results are recorded in the [acceptance directory](docs/acceptance). [Maintainer release procedure](docs/release/maintainer.md)

## Getting started

Install stable Rust, Node.js 24, pnpm 10, and the Tauri dependencies for your operating system. Run these commands from the repository root to start the desktop workbench.

```sh
pnpm install --frozen-lockfile
pnpm tauri dev
```

- [Installation, upgrades, and recovery](docs/user-guide/install.md)
- [Database workbench](docs/user-guide/database-workbench.md)
- [ER diagrams, schema comparison, and advanced workbench](docs/user-guide/advanced-workbench.md)
- [Remote result export](docs/user-guide/remote-result-export.md) · [Remote JSON Lines import](docs/user-guide/remote-jsonl-import.md)
- [Development builds and integration tests](docs/developer-guide/build-and-test.md)
- [Packaging, signing, and releases](docs/release/maintainer.md)
- [Diagnostics and update security](docs/security/diagnostics-and-updates.md)

See the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for platform toolchains and system dependencies.

## Application identity

| Field | Value |
| --- | --- |
| Product | AnAnDB Studio |
| Repository | `ananwanan/AnAnDBStudio` |
| Executable | `anandb` / `anandb.exe` |
| Application identifier | `cc.ananwanan.anandb` |
| Stable release target | `v1.0.0` |

## Contributing and agent guidance

See [AGENTS.md](AGENTS.md) for architecture constraints, work sequencing, coding rules and the definition of done. Decisions that change scope or architecture must update the relevant documentation in the same change.

## License

The maintainers determine the project license. Third-party distribution obligations are checked against the locked dependencies and the contents of distributed artifacts. [Third-party components and licenses](docs/release/third-party-licenses.md)
