# M5 SQLite 结构设计架构

元数据读取已接入现有 IPC，设计与写入流程待实现。

SQLite 连接 worker 继续独占连接。Schema 版本与元数据从同一读事务获取。对象身份由连接、schema、kind 和对象名定位。外键使用目标表名及有序列，索引和触发器使用所属对象。CHECK、COLLATE、AUTOINCREMENT、生成表达式、部分索引谓词及视图和触发器依赖的 SQL 保存在原始 DDL 中。requiresOriginalDdl 表示结构字段无法独立重建对象。结构写入前应在写事务内重新检查版本和依赖。

[开发路线](../roadmap/M5.md)
