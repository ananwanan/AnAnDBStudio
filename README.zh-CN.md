# AnAnDB Studio

[English](README.md)

> 现代化、跨平台的专业数据库管理工具。

[![桌面平台](https://img.shields.io/badge/desktop-Windows%20%7C%20Linux%20%7C%20macOS-informational)](#技术栈)

AnAnDB Studio（仓库：`AnAnDBStudio`）定位为类似 **Navicat / DBeaver** 的专业数据库管理器，采用 **Tauri 2 + Rust + React + TypeScript** 构建。工作台支持 SQLite 3、PostgreSQL、MySQL 和 MariaDB。

M0–M10 的实现已包含在 `dev` 和 `main`。当前构建版本为 `0.1.0`，稳定发布目标为 `v1.0.0`。跨平台安装、签名更新和部分数据库场景仍待验收。 [构建版本](package.json) · [开发进度](docs/DEVELOPMENT_PROGRESS.md) · [待验事项](docs/PENDING_VALIDATION.md)

## 当前功能

- **SQL IDE**：多标签 SQL 编辑、方言高亮与补全、执行历史、错误定位及查询取消。可通过数据库方言的 `EXPLAIN` 查看执行计划。
- **数据库资源管理器**：连接管理；表、列、索引、视图、触发器等对象的浏览与检索。
- **专业数据表格**：虚拟滚动、分批加载、筛选、排序、复制粘贴、BLOB/NULL 正确呈现及可控编辑。
- **安全数据操作**：待提交修改预览、事务提交/回滚、只读连接、明确的危险操作确认。
- **可视化结构工具**：表与索引设计器、DDL 预览、SQLite 安全迁移。
- **导入、导出与维护**：SQLite 支持 CSV、TSV、JSON、SQL dump、在线备份与恢复。远程结果支持四种导出格式，可编辑表支持每批最多 64 行的 JSON Lines 事务导入。 [文件操作指南](docs/user-guide/database-workbench.md#导入导出与维护)
- **远程连接与结构分析**：远程驱动支持 TLS、系统凭据和 SSH 隧道。关系图读取数据库外键，结构对比支持同引擎比较及有限的同步 SQL 预览。 [驱动能力矩阵](docs/DEVELOPMENT_PROGRESS.md#驱动能力) · [高级工作台](docs/user-guide/advanced-workbench.md)
- **跨平台桌面**：提供 Windows、Linux 和 macOS 的打包配置。平台安装与签名工件仍待验收。 [维护者发布规程](docs/release/maintainer.md)

## 技术栈

| 层级 | 技术 | 职责 |
| --- | --- | --- |
| 桌面外壳 | Tauri 2 | 桌面窗口、权限、进程间通信与打包 |
| 后端 | Rust（稳定版） | 数据库访问、结构操作和查询任务 |
| 前端 | React + TypeScript + Vite | 工作台界面 |
| 界面组件 | shadcn/ui + Tailwind CSS | 主题和通用控件 |
| SQL 编辑器 | Monaco Editor | SQL 编辑 |
| 数据表格 | AG Grid Community | 虚拟化结果展示与编辑 |
| 工作区 | Dockview | 标签页、停靠、拆分面板和布局持久化 |
| 前端状态 | React `useSyncExternalStore` | 共享连接与结构状态 |
| SQLite 驱动 | rusqlite | SQLite 连接、结构变更与文件操作 |
| PostgreSQL 驱动 | tokio-postgres | PostgreSQL 目录、类型化查询和事务处理 |
| MySQL / MariaDB 驱动 | mysql_async | 引擎专用目录、类型化查询和数据变更计划 |
| 异步调度 | Tokio + 专用数据库工作线程 | 任务控制、取消和消息传递 |
| 通信 | Tauri 命令与通道 | 类型化请求与响应、增量结果传输 |

依赖版本记录在 Cargo 和 pnpm 锁文件中。 [第三方组件与许可](docs/release/third-party-licenses.md)

## 架构

**数据库核心须独立于 Tauri 和 React。** Tauri 负责原生命令适配，React 负责呈现工作台，各驱动负责对应数据库的专用行为。

```text
React + TypeScript
  ├── Dockview 工作台 / Monaco SQL 编辑器 / AG Grid
  └── 类型化前端服务层
                  │
         Tauri 命令与通道
                  │
          Rust 桌面适配层
                  │
       应用与查询服务
         ├── 连接与任务
         ├── 结果流式传输与取消
         ├── 修改集与事务
         └── 结构模型与能力
                  │
            驱动接口
         ├── SQLite 3
         ├── PostgreSQL (M7)
         └── MySQL / MariaDB (M8)
```

### 仓库结构

```text
src/                       React 工作台、服务、状态与本地化
src-tauri/                  原生命令、权限与桌面打包
crates/
  anandb-core/              驱动契约与类型化值
  anandb-query/             查询任务、分页与导出
  anandb-driver-sqlite/     SQLite 驱动与文件工具
  anandb-driver-pg/         PostgreSQL 驱动
  anandb-driver-mysql/      MySQL 和 MariaDB 驱动
  anandb-ssh/               SSH 隧道与主机密钥验证
  anandb-extensions/        内置驱动注册与权限
tests/integration/          数据库测试数据
docs/                       指南、架构、里程碑与验收
.github/workflows/          持续集成、桌面打包与发布准备
```

## 开发路线

下表列出各里程碑的交付范围和验收目标。已执行的检查及待验证事项分别记录。 [M5–M10 开发进度](docs/DEVELOPMENT_PROGRESS.md) · [集中验收](docs/PENDING_VALIDATION.md)

| 里程碑 | 范围 | 最低验收标准 |
| --- | --- | --- |
| **M0 基础** | Tauri/React 应用、Rust 工作区、主题、停靠布局、IPC、CI | 桌面外壳可启动，布局可持久保存，Windows/Linux 构建检查通过 |
| **M1 SQLite 核心** | 打开与关闭、只读模式、连接、资源管理器、结构元数据 | 打开真实 SQLite 数据库并正确浏览对象 |
| **M2 SQL IDE** | Monaco 标签页、多语句执行、错误、历史、取消 | 执行 SQL 并逐条报告错误，界面保持响应 |
| **M3 数据浏览** | 结果标签页、虚拟表格、分页与流式传输、筛选、排序 | 可浏览大型结果集，无需一次性加载全表 |
| **M4 数据编辑** | INSERT/UPDATE/DELETE、修改集、事务、提交与回滚 | 所有编辑在提交前均可审查和撤销，**v0.1.0 MVP** |
| **M5 结构设计** | 表、列、索引、视图、DDL 预览、迁移 | 验证结构变更，SQLite 表重建可恢复 |
| **M6 导入、导出与维护** | CSV/JSON/SQL、备份、完整性检查 | 通过数据往返检查，**SQLite 版目标 v0.5.0** |
| **M7 PostgreSQL** | 驱动、模式、SQL 方言与类型、连接管理 | 通过数据库专项测试 |
| **M8 MySQL/MariaDB** | 驱动、类型、方言与元数据 | 通过数据库专项测试，**目标 v0.8.0** |
| **M9 高级工具** | SSH、ER 图、结构比较、扩展设计 | 完成高级功能的安全与性能审查 |
| **M10 发布** | Windows/Linux/macOS 打包、签名、质量验收与发布流程 | 通过发布门槛，**目标 v1.0.0** |

基础里程碑的实现和验证见 [M0 基础](docs/acceptance/M0.md)、[M1 连接与目录](docs/acceptance/M1.md)、[M2 SQL IDE](docs/acceptance/M2.md)、[M3 数据浏览](docs/acceptance/M3.md) 和 [M4 数据编辑](docs/acceptance/M4.md)。

### M4 SQLite 数据编辑

1. 使用读写模式连接 SQLite，在 Explorer 双击普通表。双击单元格或按 F2 开始编辑，Enter 暂存，Esc 取消。
2. 用「新增行」设置各列的类型和值。用「删除选中行」标记原有行，或在「查看修改集」中取消待新增行。
3. 检查修改集里的行身份、原值、新值和删除数量，再选择「保存修改」。整批成功后会重新读取表。失败会保留草稿，便于核对并修正。

每张表单独提交，每批最多 256 行和 1 MiB。只读连接、任意 SQL 结果、没有唯一行身份的表，以及包含截断预览的行保留只读。已提交的写入由 SQLite 持久保存。「放弃修改」仅清除当前草稿。 [M4 开发路线](docs/roadmap/M4.md) · [架构与限制](docs/architecture/M4-data-editing.md) · [平台验收](docs/acceptance/M4.md)

## 工程底线

1. **数据安全优先。** 默认采用安全操作，破坏性命令须明确确认，用户编辑须显式提交。
2. **保持 SQLite 数据保真。** 无损保留 `NULL`、BLOB、TEXT、INTEGER（含超出 JavaScript 安全整数范围的值）、REAL 和重复的结果列名。
3. **验证可编辑行的身份。** 原地编辑须有稳定的主键或有效的行标识，其他结果保持只读。
4. **界面保持响应。** 使用专用数据库工作线程执行阻塞式 SQL，查询任务支持取消。
5. **限制内存占用。** 使用分页、流式传输和虚拟行展示，避免将任意规模的结果集一次性装入巨大 JSON 数据包。
6. **事务化编辑。** 区分已持久化的数据行与待提交修改，核对受影响行数并支持回滚。
7. **按驱动能力设计。** 公共接口显式表示各驱动的能力，遵循各数据库的 SQL 和 DDL 语义。
8. **最小权限。** 将 Tauri 权限限制在所需范围内，禁止前端任意访问文件系统或 shell。
9. **保护敏感信息。** 禁止提交凭据，禁止在日志中记录连接密钥、含敏感数据的查询参数或原始数据库内容。
10. **必须验证。** 优先使用 Rust 单元测试、集成测试和自动化界面检查，平台专有交互需人工验收。

## 分支约定

- `dev` 集成功能、修复及文档更新。
- `main` 接收需要提升的集成版本。正式发版按验收与签名流程执行。
- `feat/*` 用于范围明确的功能开发。

各平台的检查结果记录在 [验收目录](docs/acceptance)。 [维护者发布规程](docs/release/maintainer.md)

## 快速开始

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

## 应用标识

| 字段 | 值 |
| --- | --- |
| 产品 | AnAnDB Studio |
| 仓库 | `ananwanan/AnAnDBStudio` |
| 可执行文件 | `anandb` / `anandb.exe` |
| 应用标识符 | `cc.ananwanan.anandb` |
| 稳定版目标 | `v1.0.0` |

## 贡献与代理指南

[AGENTS.md](AGENTS.md) 记录架构约束、工作顺序、编码规则与完成标准。涉及范围或架构的决策须在同一变更中更新相关文档。

## 许可

项目许可由维护者决策。第三方分发义务按锁定的依赖和工件内容核对。 [第三方组件与许可](docs/release/third-party-licenses.md)
