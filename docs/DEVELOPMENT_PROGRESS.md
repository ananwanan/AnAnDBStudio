# M5–M10 开发进度

基线为 `origin/dev` 的 `15ffe8b9f791dca7941573c781d9b90ebcc04d43`。功能在本地 `feat/m5-m10-integration` 集成。进度状态描述当前实现范围，验证证据独立记录。产品正式版本和项目许可由维护者决定。

| 子任务 | 状态 | 当前实现与边界 |
| --- | --- | --- |
| [M5.1](roadmap/M5.md) | IMPLEMENTED | SQLite 原始 DDL、结构版本、列及索引属性和实际外键。复杂依赖使用保守分析并保留原文。 |
| M5.2 | IMPLEMENTED | 新建表、字段配置、主键与外键、生成列、重命名、删除、结构预览与内存草稿。已有表的高级约束通过完整定义编辑。 |
| M5.3 | IMPLEMENTED | 索引可视化设计、视图及触发器 SQL 定义、Explorer 搜索和右键操作。 |
| M5.4 | IMPLEMENTED | Rust 生成受版本约束的 DDL 计划、对象影响、风险提示和结构对照。 |
| M5.5 | IMPLEMENTED | WAL 在线备份、重建映射、校验、序列、依赖恢复及取消回滚。拒绝无法证明数据安全的依赖和行身份。 |
| M5.6 | VERIFICATION_PENDING | Dockview 与 Explorer 已接入，保护过期会话及草稿；原生整条用户路径待验收。 |
| [M6.1](roadmap/M6.md) | IMPLEMENTED | 状态、进度、取消、超时、并发及进程内历史。 |
| M6.2 | IMPLEMENTED | CSV/TSV 导入导出、列映射、选定编码、预览、冲突规则和公式防护；失败报告首个错误记录。 |
| M6.3 | IMPLEMENTED | 流式 JSON Array、JSONL，整数、NULL、BLOB 和同名查询列保真。 |
| M6.4 | IMPLEMENTED | 单表、多表及整库 SQL dump。词法边界交给 SQLite，导入使用统一事务，禁止会破坏边界的语句。 |
| M6.5 | IMPLEMENTED | 原生在线备份、校验和确认后覆盖恢复，协调同文件连接。 |
| M6.6 | IMPLEMENTED | VACUUM、ANALYZE、optimize、完整性和外键检查、页和空间统计。 |
| [M7.1](roadmap/M7.md) | IMPLEMENTED | 通用 Rust 远程核心、工作线程、结果与能力协议，SQLite 通过现有适配层接入。 |
| M7.2 | IMPLEMENTED | 多连接、测试和断线反馈、TLS、超时、取消、显式使用系统凭据存储。 |
| M7.3 | IMPLEMENTED | PostgreSQL 对象分类、跨 Schema 浏览、限定名、目录属性及外键。 |
| M7.4 | IMPLEMENTED | 有界类型化协议，NUMERIC、数组、时间、int64、BYTEA 和扩展类型只读表示。 |
| M7.5 | IMPLEMENTED | Monaco 方言与目录补全、顺序脚本、取消、位置、耗时及受限分页。脚本结果以引擎文本呈现。 |
| M7.6 | IMPLEMENTED | 排序、筛选、导出、安全条件下主键编辑、独立短事务及完整原值比较。 |
| M7.7 | IMPLEMENTED | 结构变更预览、事务化应用及结构版本复查，使用普通表等已支持对象范围。 |
| [M8.1](roadmap/M8.md) | IMPLEMENTED | MySQL/MariaDB 真实版本识别、TLS、凭据、超时和驱动取消。 |
| M8.2 | IMPLEMENTED | Catalog、引擎、字符集、排序规则、约束和有序索引。读取受服务器账号权限约束。 |
| M8.3 | IMPLEMENTED | uint64、DECIMAL、零日期、二进制与服务器类型文本保真。 |
| M8.4 | IMPLEMENTED | SQL 工作台、分页筛选与有可靠主键的 InnoDB 批量编辑。 |
| M8.5 | IMPLEMENTED | 驱动生成结构计划、版本检查及隐式提交提示。可视化未覆盖的复杂对象操作使用实际 SQL 方言。 |
| M8.6 | IMPLEMENTED | 复用连接、Explorer、编辑器、表页和能力判断。远程结果支持四种导出格式，远程导入每批限 64 行 JSONL。 |
| [M9.1](roadmap/M9.md) | IMPLEMENTED | 密码或私钥、known_hosts 校验、隔离转发和连接生命周期。真实数据库经 SSH 的组合验收待执行。 |
| M9.2 | IMPLEMENTED | 四种引擎的真实关系图，手工关系区分显示，布局、搜索与 SVG/PNG 导出。 |
| M9.3 | IMPLEMENTED | 同引擎比较及双向预览。SQLite 同步、PostgreSQL 普通视图及 MySQL/MariaDB 普通 InnoDB 新表使用各自的受限生成规则。 |
| M9.4 | IMPLEMENTED | 格式化、SQL 文件、片段、历史与统计。默认持久化历史摘要，完整 SQL 仅留在当前会话或用户明确保存的文件。 |
| M9.5 | IMPLEMENTED | 全局搜索、命令面板、快捷键和偏好、连接组织、活动中心。主导航和 SQLite 主要表面支持中英文。个别数据库专用标签仍待统一。 |
| M9.6 | IMPLEMENTED | 内置驱动注册、许可、版本及能力授权，扩展仅在内置生命周期内工作。 |
| [M10.1](roadmap/M10.md) | IMPLEMENTED | AnAnDB Studio 品牌、`anandb` 可执行文件、标识、图标、About 及已有配置路径处理。 |
| M10.2 | VERIFICATION_PENDING | Windows MSI、NSIS、WebView2、x64 和 ARM64 构建配置及签名入口。目标安装器待验收。 |
| M10.3 | VERIFICATION_PENDING | Linux AppImage、deb、rpm 及双架构配置和原生依赖说明。目标安装器待验收。 |
| M10.4 | VERIFICATION_PENDING | macOS Intel、Apple Silicon、Universal 和 DMG 配置、原生菜单及签名公证入口。正式凭据及工件待验收。 |
| M10.5 | VERIFICATION_PENDING | 默认关闭的签名稳定更新、版本检查、确认、进度和完整性校验。真实签名更新回归待验收。 |
| M10.6 | IMPLEMENTED | 锁定依赖 CI、三种远程服务夹具、IPC 审计、跨平台包及受控发布工件和校验清单。 |
| M10.7 | IMPLEMENTED | 有界脱敏诊断、本地崩溃记录、连接与任务清理、关闭和更新保护。 |
| M10.8 | IMPLEMENTED | 产品、开发、安全、发行文档和第三方许可清单。项目许可仍由维护者决定。 |

## 提交与证据

| 里程碑 | 集成提交与验证记录 |
| --- | --- |
| M5 | `8fd7aa8`、`56fe262`、`f0db572`、`f339191`、`e245f39`。 [验收](acceptance/M5.md) |
| M6 | `7e63013`、`0caa449`、`7693131`、`2f4cee4`、`4b52ab9`。 [验收](acceptance/M6.md) |
| M7 | `50e1456`、`92528ec`、`f1a4eca`、`5e7772c`、`490d5fa`、`08cfc65`。 [验收](acceptance/M7.md) |
| M8 | `232c792`、`f215e48`、`c6b34fc`、`7eefb51`、`f6502cb`。共享传输 `5c10522`、`dc2b889`、`1b1fd43`。 [验收](acceptance/M8.md) |
| M9 | `2e1212f`、`0aa3ca2`、`8c58bf1`、`e4e6e28`、`9fa02b0`、`4ee337c`、`0c8837a`。 [工作台验收](acceptance/M9-workbench.md) · [SSH 与扩展验收](acceptance/M9-ssh-extensions.md) |
| M10 | `613142e`、`68ddd51`、`e131b11`、`592e0a4`。 [验收](acceptance/M10.md) |

当前集成提交可用 `git log -1 --oneline feat/m5-m10-integration` 查询。已执行的检查、原生平台限制及正式发布依赖见 [集中验收记录](PENDING_VALIDATION.md)。


## 驱动能力

| 能力 | SQLite | PostgreSQL | MySQL / MariaDB |
| --- | --- | --- | --- |
| 连接 | SQLite 文件、只读和读写 | 远程、TLS、系统凭据、SSH | 远程、TLS、系统凭据、SSH、产品和版本识别 |
| 查询 | 多语句、取消、有界预览与结果页 | 顺序脚本、原生取消、二进制单语句类型和有界结果页 | 顺序脚本、服务端取消、uint64/Decimal 保真和有界结果页 |
| 表编辑 | 通过可靠主键或可验证 rowid 定位 | 普通表、可靠主键及独立短事务 | 有可靠主键且触发器条件满足的 InnoDB 表 |
| 结构计划 | 原生 DDL 与事务化重建 | 支持范围内的事务化 DDL | 单语句、显式隐式提交边界 |
| 文件任务 | CSV、TSV、JSON、JSONL、SQL dump、原生备份和恢复 | 四格式结果导出、限额内事务化 JSONL 导入 | 四格式结果导出、限额内事务化 JSONL 导入 |
| 关系与比较 | 实际外键、普通新表和索引预览 | 实际外键、普通视图同步预览 | 实际外键、普通 InnoDB 新表同步预览 |

新增 Rust workspace 成员为 `anandb-core`、`anandb-query`、`anandb-driver-pg`、`anandb-driver-mysql`、`anandb-ssh` 和 `anandb-extensions`。既有 SQLite 驱动及 Tauri crate 扩展原生工具。前端新增结构设计、SQLite 工具、远程对象与结果、ER、比较、命令面板、活动、语言和更新入口。IPC 命令注册与权限清单由静态审计校验。 [依赖许可](release/third-party-licenses.md) · [IPC 审计](../scripts/m05-security.test.mjs)

完整提交列表可从 `git log --oneline origin/dev..feat/m5-m10-integration` 获取。里程碑本地分支保留；正式发布分支和标签由维护者管理。
