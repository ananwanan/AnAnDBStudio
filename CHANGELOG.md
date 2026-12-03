# Changelog

## Unreleased

### Database workbench

- Added the SQLite schema designer with versioned previews, online recovery backups, and guarded table reconstruction.
- Added streaming SQLite import and export, SQL dumps, online backup and restore, maintenance, and task history.
- Added PostgreSQL, MySQL, and MariaDB connections with OS credentials, TLS, typed results, catalog browsing, guarded row edits, and engine-specific schema plans.
- Added remote result export and transactional JSON Lines imports for supported tables.
- Added SSH tunnels, ER diagrams, same-engine schema comparison, and an internal driver registry.
- Expanded SQL tools, global catalog search, task activity, and bilingual navigation.

### Release preparation

- Standardized the AnAnDB Studio application name, executable, bundle identity and application icon.
- Added package and checksum generation for supported Windows, Linux and macOS targets.
- Added manually triggered preparation for platform-signed bundles and a signed stable update manifest.
- Added local lifecycle diagnostics and application exit cleanup.

For implemented and pending milestone items, see [development progress](docs/DEVELOPMENT_PROGRESS.md). Previous milestone history and evidence are in [docs/acceptance](docs/acceptance).
