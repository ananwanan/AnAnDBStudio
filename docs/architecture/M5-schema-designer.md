# M5 SQLite 结构设计架构

元数据读取和新建表已接入 SQLite IPC。已有对象的结构编辑及迁移仍在开发中。

SQLite 连接 worker 继续独占连接。Schema 版本与元数据从同一读事务获取。对象身份由连接、schema、kind 和对象名定位。外键使用目标表名及有序列，索引和触发器使用所属对象。CHECK、生成表达式、部分索引谓词及视图和触发器依赖的 SQL 保存在原始 DDL 中。requiresOriginalDdl 表示结构字段无法独立重建对象。普通表的列排序规则及自增标志由 SQLite 元数据 API 读取。对象 SQL 计入 64 KiB 单字段和 4 MiB 总文本预算，外键列与索引项合计至多 16,384 项。

## 新建表

Explorer 的读写连接提供新建表入口。Dockview 标签中的草稿保存在内存。用户预览后确认执行，React 传递与预览相同的结构化草稿和结构版本。驱动生成 SQL，使用显式的 `main` 目标和双引号标识符。SQLite worker 在 `BEGIN IMMEDIATE` 后比较结构版本，单语句执行并提交。不支持持有 SQL 编辑器显式事务的连接或关闭磁盘日志及同步的配置。建表成功后刷新 Explorer 与表会话。

| IPC | 参数 | 返回 |
| --- | --- | --- |
| `get_sqlite_schema` | 原有连接 ID | 增加结构版本、原始 DDL 及扩展对象、列元数据 |
| `plan_sqlite_create_table` | 最多 512 KiB 的 JSON 草稿 `payload` | `sql` 和 `affectedObject` |
| `create_sqlite_table` | 连接 `id`、草稿 `payload`、`expectedVersion` | 事务提交成功后返回同形状计划 |

[开发路线](../roadmap/M5.md)
