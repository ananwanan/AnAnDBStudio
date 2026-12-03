# Development progress — M5–M10

Baseline: dev at `15ffe8b9f791dca7941573c781d9b90ebcc04d43` (PR #11). M0–M4 are the implementation baseline; historical acceptance is deferred, not verified by this document.

Status: PLANNED / IN_PROGRESS / IMPLEMENTED / VERIFICATION_PENDING / VERIFIED / BLOCKED. No status implies tests passed unless recorded separately.

## Task register

| Task | Deliverable | Implementation status | Dependency |
|---|---|---|---|
| M5.1 | Schema metadata and original DDL | IN_PROGRESS | M4 baseline |
| M5.2 | Visual table editor | PLANNED | M5.1 |
| M5.3 | Index/view/trigger management | IN_PROGRESS (read-only DDL display) | M5.2 |
| M5.4 | DDL plans | PLANNED | M5.3 |
| M5.5 | Safe rebuild migration | PLANNED | M5.4 |
| M5.6 | Workbench integration | PLANNED | M5.5 |
| M6.1 | Bounded background jobs | PLANNED | M5.6 |
| M6.2 | CSV/TSV | PLANNED | M6.1 |
| M6.3 | JSON/JSONL | PLANNED | M6.2 |
| M6.4 | SQL dump and restore | PLANNED | M6.3 |
| M6.5 | Online backup and restore | PLANNED | M6.4 |
| M6.6 | Maintenance | PLANNED | M6.5 |
| M7.1 | Shared driver contracts | PLANNED | M6.6 |
| M7.2 | PostgreSQL connection and credentials | PLANNED | M7.1 |
| M7.3 | Metadata | PLANNED | M7.2 |
| M7.4 | Lossless types | PLANNED | M7.3 |
| M7.5 | SQL IDE | PLANNED | M7.4 |
| M7.6 | Data browser/edit | PLANNED | M7.5 |
| M7.7 | Schema designer | PLANNED | M7.6 |
| M8.1 | Driver and capabilities | PLANNED | M7.7 |
| M8.2 | Metadata | PLANNED | M8.1 |
| M8.3 | Lossless types | PLANNED | M8.2 |
| M8.4 | SQL IDE and data browser | PLANNED | M8.3 |
| M8.5 | Schema designer | PLANNED | M8.4 |
| M8.6 | Shared workbench | PLANNED | M8.5 |
| M9.1 | SSH tunnel | PLANNED | M8.6 |
| M9.2 | ER diagram | PLANNED | M9.1 |
| M9.3 | Schema compare | PLANNED | M9.2 |
| M9.4 | SQL IDE enhancements | PLANNED | M9.3 |
| M9.5 | Workbench enhancements | PLANNED | M9.4 |
| M9.6 | Controlled extension registry | PLANNED | M9.5 |
| M10.1 | Application identity and migration | PLANNED | M9.6 |
| M10.2 | Windows packaging | PLANNED | M10.1 |
| M10.3 | Linux packaging | PLANNED | M10.2 |
| M10.4 | macOS packaging | PLANNED | M10.3 |
| M10.5 | Signed updater | PLANNED | M10.4 |
| M10.6 | CI/CD | PLANNED | M10.5 |
| M10.7 | Security and lifecycle | PLANNED | M10.6 |
| M10.8 | Product docs and licenses | PLANNED | M10.7 |

## Integration policy

Milestone branches inherit the previous integrated head. No changes to main or dev, no release or tag. This session uses isolated GitHub feature branches because the execution container cannot clone GitHub or run Cargo. Local working-tree status is inaccessible. Existing local edits remain untouched.

## Recovery checkpoint

- Active feature branch: `feat/m5-schema-designer`.
- Integration branch: `feat/m5-m10-integration`.
- Last known implementation commit: `2d8f32f943ad5a2f722e2db5690aed7d46c33e02`.
- M5.1: bounded original DDL, schema cookie, table options, foreign keys and index terms implemented; lossless parsing/dependency graph still pending. No migration is authorized by this slice.
- M5.3: read-only Explorer DDL/metadata display implemented; mutation operations pending.
- Verification: SQL smoke check executed; Rust/TypeScript/desktop checks pending. See [pending validation](PENDING_VALIDATION.md).
- Next executable task: verify this slice locally with `cargo check -p anandb-driver-sqlite`, `cargo test -p anandb-driver-sqlite` and `pnpm typecheck`; complete M5.1 dependency/identity safety, then M5.2.
- M6–M10 remain PLANNED. No release, PR merge, or dev/main update.

## Implementation commits

| SHA | Scope |
|---|---|
| `61d3bd40e75c3e72e449be10f8a04ac05e9fe284` | Task register |
| `0c533b606f54eff3412dcc7ea70a594371ae9088` | Driver metadata and Rust test |
| `43d68ffb8476ccb055ee9a63f1101b47a9991b4d` | TypeScript IPC contract |
| `1329d1ad505d2cf628f0111cb4ad84a8b8f31e4c` | Runtime IPC validation |
| `f398d5c6392fa2d6d614a84f9ffb9100dd6e33e3` | IPC regression tests |
| `2d8f32f943ad5a2f722e2db5690aed7d46c33e02` | Explorer metadata display |
| `e89146cd7c9cacdb856e33371554eed53b819e46` | M5 architecture |
| `ec14e097c4a08fda4da654aa8a66bf291be1f618` | M5 roadmap |
| `13e036608e95ac0b34124c9df9690c212ea8a097` | Pending verification |

