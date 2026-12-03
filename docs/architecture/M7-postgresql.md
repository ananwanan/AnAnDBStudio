# M7 PostgreSQL架构

设计草案，实际实现状态见开发进度。

通用 Rust 核心独立于 Tauri。驱动提供能力与类型边界，应用层负责作业及会话，保留现有 SQLite IPC。PostgreSQL SQL 编辑器脚本在同一会话中顺序执行，有界结果与取消独立于传输协议。

[开发路线](../roadmap/M7.md)
