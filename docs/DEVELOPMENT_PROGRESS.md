# M5–M10 开发进度

基线为 `origin/dev` 的 `15ffe8b9f791dca7941573c781d9b90ebcc04d43`。每个里程碑接续上一阶段集成提交。

| 子任务 | 状态 | 范围 |
| --- | --- | --- |
| [M5.1](roadmap/M5.md) | IN_PROGRESS | 在一个读事务内采集原始 DDL、结构版本、外键和索引信息 |
| [M5.2](roadmap/M5.md) | IN_PROGRESS | 接入 Dockview 表草稿、重置、离开保护和 SQL 预览 |
| [M5.3](roadmap/M5.md) | IN_PROGRESS | 支持索引、视图、触发器编辑及 Explorer 操作 |
| [M5.4](roadmap/M5.md) | IN_PROGRESS | 在驱动生成变更集、影响分析及迁移计划 |
| [M5.5](roadmap/M5.md) | PLANNED | 在写事务内检查版本，备份、复制行、重建依赖并验证完整性 |
| [M5.6](roadmap/M5.md) | IN_PROGRESS | 刷新 Explorer 并校验旧数据会话和草稿的提交行为 |
| [M6.1](roadmap/M6.md) | PLANNED | 为后台任务建立标识、状态、进度、取消、限额和清理 |
| [M6.2](roadmap/M6.md) | PLANNED | 流式 CSV/TSV，验证字段映射、事务、编码、NULL 和公式转义 |
| [M6.3](roadmap/M6.md) | PLANNED | 流式 JSON 数组及 JSON Lines，保真传输整数和 BLOB |
| [M6.4](roadmap/M6.md) | PLANNED | 输出并恢复 SQL dump，使用 SQLite 语句边界并报告失败位置 |
| [M6.5](roadmap/M6.md) | PLANNED | 使用 SQLite 在线备份 API，验证并协调恢复 |
| [M6.6](roadmap/M6.md) | PLANNED | 在连接 worker 执行维护命令及容量统计 |
| [M7.1](roadmap/M7.md) | PLANNED | 提取通用契约及 SQLite IPC 适配层 |
| [M7.2](roadmap/M7.md) | PLANNED | 实现证书校验、系统凭据、连接生命周期和取消 |
| [M7.3](roadmap/M7.md) | PLANNED | 发现多 schema 对象，保留限定名和 search_path |
| [M7.4](roadmap/M7.md) | PLANNED | 建立无损类型传输和扩展类型只读表示 |
| [M7.5](roadmap/M7.md) | PLANNED | 接入方言、补全、顺序执行、查询取消和有界结果 |
| [M7.6](roadmap/M7.md) | PLANNED | 实现基于可靠身份的分页和并发安全编辑 |
| [M7.7](roadmap/M7.md) | PLANNED | 接入对象设计与事务化迁移计划 |
| [M8.1](roadmap/M8.md) | PLANNED | 区别 MySQL 和 MariaDB 版本能力，接入 TLS 和安全凭据 |
| [M8.2](roadmap/M8.md) | PLANNED | 发现对象、引擎、字符集与排序规则 |
| [M8.3](roadmap/M8.md) | PLANNED | 保真传输 uint64、Decimal、二进制及零日期 |
| [M8.4](roadmap/M8.md) | PLANNED | 接入 SQL IDE、执行计划及具备事务能力的表编辑 |
| [M8.5](roadmap/M8.md) | PLANNED | 支持设计和预览，并标示 DDL 隐式提交边界 |
| [M8.6](roadmap/M8.md) | PLANNED | 以驱动能力控制统一工作台入口 |
| [M9.1](roadmap/M9.md) | PLANNED | 接入校验主机密钥的 SSH 隧道及生命周期管理 |
| [M9.2](roadmap/M9.md) | PLANNED | 以真实外键生成 ER 图，支持交互布局和导出 |
| [M9.3](roadmap/M9.md) | PLANNED | 比较结构与依赖，提供有风险标记的同步预览 |
| [M9.4](roadmap/M9.md) | PLANNED | 完善 IDE 格式化、文件、收藏、历史和结果比较 |
| [M9.5](roadmap/M9.md) | PLANNED | 完善命令面板、工作区、任务中心、状态监控和中英文 |
| [M9.6](roadmap/M9.md) | PLANNED | 建立内置驱动注册和受控扩展契约 |
| [M10.1](roadmap/M10.md) | PLANNED | 统一应用标识、品牌和 About，验证旧数据目录迁移 |
| [M10.2](roadmap/M10.md) | PLANNED | 准备 Windows MSI/NSIS、双架构及签名入口 |
| [M10.3](roadmap/M10.md) | PLANNED | 准备 Linux AppImage/deb/rpm、双架构及系统依赖 |
| [M10.4](roadmap/M10.md) | PLANNED | 准备 macOS 双架构、DMG、签名和公证入口 |
| [M10.5](roadmap/M10.md) | PLANNED | 默认禁用更新，启用条件为可校验签名的更新配置 |
| [M10.6](roadmap/M10.md) | PLANNED | 实现多平台检查、数据库服务集成和受控发布工作流 |
| [M10.7](roadmap/M10.md) | PLANNED | 增加日志轮转、脱敏和关闭清理 |
| [M10.8](roadmap/M10.md) | PLANNED | 编写使用与发布文档，保留项目许可待决状态 |

## M5 增量记录

| 子任务 | 已交付 | 待完成 |
| --- | --- | --- |
| M5.1 | `948ba36`、`52cd2e3`、`d3c80be`。同一读事务内取得 SQLite 结构版本、DDL、外键、索引项、表选项和列属性，并经既有 IPC 传输。 | 补齐视图、触发器及生成表达式中的依赖解析，补齐 CHECK 等约束的结构化模型。原 DDL 保留，标记为需保留原文。 |
| M5.2 | `52cd2e3`、`d3c80be`。Dockview 新建表设计器，支持字段顺序、类型、主键、唯一性、非空、自增及表选项。提供草稿重置、关闭保护、SQL 预览与确认。 | 已有表结构编辑、重命名、删除、默认值、外键及约束设计、生成列。 |
| M5.3 | `52cd2e3`、`fc5791c`。Explorer 可查看原始 DDL，沿用已有对象搜索。 | 索引、视图及触发器的创建、修改和删除。 |
| M5.4 | `d3c80be`、`4862282`。驱动生成结构化建表计划，验证字段和主键并转义标识符。 | 通用变更集、其余 DDL 计划、风险和结构差异分析。 |
| M5.5 | PLANNED | 重建、备份、数据搬迁、依赖恢复、校验、进度和取消。 |
| M5.6 | `52cd2e3`、`d3c80be`。创建后刷新 Explorer 和连接的表会话。SQLite worker 在写锁内检查版本；既有表数据编辑提交仍由 M4 的结构版本保护。 | 修改已有对象后的会话及草稿生命周期、多对象同时设计及桌面验证。 |

## 恢复检查点

- 当前工作分支 `feat/m5-schema-designer`。`feat/m5-m10-integration` 保留本轮增量的快进合并点。
- 最新功能提交 `fc5791c`。本检查点提交以 `git log -1 --oneline feat/m5-m10-integration` 查询。
- 主要入口为 `crates/anandb-driver-sqlite/src/{schema,ddl,worker}.rs`、`src-tauri/src/commands/connections.rs`、`src/components/schema-designer/CreateTablePanel.tsx` 及 `src/services/ipc.ts`。
- 从 M5.2 剩余工作恢复。先为已有表建立以快照版本绑定的草稿，保留原始 DDL。接通 SQLite 原生的表和字段重命名计划，建立依赖及版本回归用例，再进入表重建。现有文档记录了 M6–M10 的任务和上游依赖。
- 没有新增第三方依赖或 crate。SQLite 驱动仍使用锁定的 rusqlite。

检查结果及待验证项见 [PENDING_VALIDATION.md](PENDING_VALIDATION.md)。
