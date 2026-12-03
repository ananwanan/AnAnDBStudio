# AnAnDB Studio

> A modern, cross-platform database management studio.
>
> 现代化、跨平台的专业数据库管理工具。

[![Desktop](https://img.shields.io/badge/desktop-Windows%20%7C%20Linux%20%7C%20macOS-informational)](#technical-stack--技术栈)

AnAnDB Studio（仓库：`AnAnDBStudio`）定位为类似 **Navicat / DBeaver** 的专业数据库管理器，采用 **Tauri 2 + Rust + React + TypeScript** 构建。工作台支持 SQLite 3、PostgreSQL、MySQL 和 MariaDB。

M0–M10 的实现已包含在 `dev` 和 `main`。当前构建版本为 `0.1.0`，稳定发布目标为 `v1.0.0`。跨平台安装、签名更新和部分数据库场景仍待验收。 [构建版本](package.json) · [开发进度](docs/DEVELOPMENT_PROGRESS.md) · [待验事项](docs/PENDING_VALIDATION.md)

## Features / 当前功能

- **SQL IDE**：多标签 SQL 编辑、方言高亮与补全、执行历史、错误定位及查询取消。可通过数据库方言的 `EXPLAIN` 查看执行计划。
- **Database explorer**：连接管理；表、列、索引、视图、触发器等对象的浏览与检索。
- **Professional data grid**：虚拟滚动、分批加载、筛选、排序、复制粘贴、BLOB/NULL 正确呈现及可控编辑。
- **Safe data operations**：待提交修改预览、事务提交/回滚、只读连接、明确的危险操作确认。
- **Visual schema tools**：表与索引设计器、DDL 预览、SQLite 安全迁移。
- **导入、导出与维护**：SQLite 支持 CSV、TSV、JSON、SQL dump、在线备份与恢复。远程结果支持四种导出格式，可编辑表支持每批最多 64 行的 JSON Lines 事务导入。 [文件操作指南](docs/user-guide/database-workbench.md#导入导出与维护)
- **远程连接与结构分析**：远程驱动支持 TLS、系统凭据和 SSH 隧道。关系图读取数据库外键，结构对比支持同引擎比较及有限的同步 SQL 预览。 [驱动能力矩阵](docs/DEVELOPMENT_PROGRESS.md#驱动能力) · [高级工作台](docs/user-guide/advanced-workbench.md)
- **跨平台桌面**：提供 Windows、Linux 和 macOS 的打包配置。平台安装与签名工件仍待验收。 [维护者发布规程](docs/release/maintainer.md)

## Technical stack / 技术栈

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

## Architecture / 架构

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

### Repository layout / 仓库结构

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

## Development roadmap / 开发路线

下表列出各里程碑的交付范围和验收目标。已执行的检查及待验证事项分别记录。 [M5–M10 开发进度](docs/DEVELOPMENT_PROGRESS.md) · [集中验收](docs/PENDING_VALIDATION.md)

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

基础里程碑的实现和验证见 [M0 基础](docs/acceptance/M0.md)、[M1 连接与目录](docs/acceptance/M1.md)、[M2 SQL IDE](docs/acceptance/M2.md)、[M3 数据浏览](docs/acceptance/M3.md) 和 [M4 数据编辑](docs/acceptance/M4.md)。

### M4 SQLite 数据编辑

1. 使用读写模式连接 SQLite，在 Explorer 双击普通表。双击单元格或按 F2 开始编辑，Enter 暂存，Esc 取消。
2. 用「新增行」设置各列的类型和值。用「删除选中行」标记原有行，或在「查看修改集」中取消待新增行。
3. 检查修改集里的行身份、原值、新值和删除数量，再选择「保存修改」。整批成功后会重新读取表。失败会保留草稿，便于核对并修正。

每张表单独提交，每批最多 256 行和 1 MiB。只读连接、任意 SQL 结果、没有唯一行身份的表，以及包含截断预览的行保留只读。已提交的写入由 SQLite 持久保存。「放弃修改」仅清除当前草稿。 [M4 开发路线](docs/roadmap/M4.md) · [架构与限制](docs/architecture/M4-data-editing.md) · [平台验收](docs/acceptance/M4.md)

## Engineering invariants / 工程底线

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

## Development workflow / 分支约定

- `dev` 集成功能、修复及文档更新。
- `main` 接收需要提升的集成版本。正式发版按验收与签名流程执行。
- `feat/*` 用于范围明确的功能开发。

各平台的检查结果记录在 [验收目录](docs/acceptance)。 [维护者发布规程](docs/release/maintainer.md)

## Getting started / 快速开始

先安装 Rust Stable、Node.js 24、pnpm 10 及对应系统的 Tauri 依赖，再从仓库根目录启动桌面工作台。

```sh
pnpm install --frozen-lockfile
pnpm tauri dev
```

- [安装、升级与恢复](docs/user-guide/install.md)
- [数据库工作台](docs/user-guide/database-workbench.md)
- [ER 图、结构比较与高级工作台](docs/user-guide/advanced-workbench.md)
- [远程结果导出](docs/user-guide/remote-result-export.md) · [远程 JSON Lines 导入](docs/user-guide/remote-jsonl-import.md)
- [开发构建及集成测试](docs/developer-guide/build-and-test.md)
- [打包、签名和发布](docs/release/maintainer.md)
- [诊断及更新安全](docs/security/diagnostics-and-updates.md)

平台工具链与系统依赖见 [Tauri 2 安装前提](https://v2.tauri.app/start/prerequisites/)。

## Application identity / 应用标识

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

项目许可由维护者决策。第三方分发义务按锁定的依赖和工件内容核对。 [第三方组件与许可](docs/release/third-party-licenses.md)
