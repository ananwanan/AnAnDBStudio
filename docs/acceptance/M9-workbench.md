# M9 工作台增量验收

实现范围覆盖 SQLite 同连接类型结构比较与同步 SQL 预览、多引擎 ER 图与远程只读结构比较、SQL 工具、命令面板、连接分组和活动中心。自动同步范围与数据保留边界见 [高级工具架构](../architecture/M9-advanced-tools.md)。

## 已执行

- SQLite 驱动 `cargo test --locked --offline -p anandb-driver-sqlite schema_sync`，2 项通过。覆盖复核后生成目标独有索引删除语句、带引号和 Unicode 的标识符、保留原连接结构及未满足依赖的计划拒绝。
- M9 独立工作树 `cargo check --locked --offline -p anandbstudio --tests` 通过。使用 Cloud 原生开发依赖 sysroot。
- M9 独立工作树 `pnpm typecheck` 和 `pnpm test`，27 文件、103 项通过。包含外键解析与跨命名空间图、SVG 转义、结构差异及历史脱敏。
- M9 独立工作树 `node --test scripts/m05-security.test.mjs`，4 项通过。

## 待验证

- 多引擎连接的真实外键、远程跨 Schema 差异与超大图。
- 桌面原生 SQL 文件选择、覆盖保护、SVG 和 PNG 导出，及快捷键、拖动和配色的跨平台操作。
- 远程结构编辑与同步计划、远程全量结果比较和界面完整本地化。
