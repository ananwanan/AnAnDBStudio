# 验证记录与待集中验证

## 已运行检查

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过。 |
| `cargo clippy --locked --offline -p anandb-driver-sqlite --all-targets -- -D warnings` | 通过。 |
| SQLite schema 与 DDL 定向测试 | schema 4 项、DDL 4 项通过。覆盖原始 DDL、表达式索引、表选项、标识符、结构版本冲突和定义大小限制。 |
| SQLite 驱动全量测试 | 首轮 22 个单元和 4 个浏览集成测试通过。编辑集成 6 项通过、1 项失败。取消用例收到 `Expired`，期望 `Cancelled`。该用例在分支及基线分离工作树上单独复跑均通过。 |
| `pnpm typecheck`、`pnpm test`、`pnpm build` | 类型检查通过。测试 24 文件、99 项通过。构建完成，Vite 报告部分产物超过 500 kB。 |
| `node --test scripts/m05-security.test.mjs` | 通过。覆盖 IPC 注册、应用命令权限和 CSP。 |
| `cargo check --locked -p anandbstudio` | 阻塞于系统缺少 `glib-2.0 >= 2.70` 的 pkg-config 开发文件，尚未验证 Tauri 应用 crate。 |

## 待执行

- 在具备 GTK/WebKitGTK 开发依赖的 Linux 环境编译 Tauri 应用，启动桌面并验证建表 IPC、结构版本冲突、关闭保护、深浅主题和会话刷新。
- 历史 M0–M4 验收收尾、Ubuntu 的取消和超时专项、Windows IME、Dockview 拖放。
- M5 其余功能实现后，验证跨连接依赖、关系恢复、备份与失败回滚、迁移取消和中断恢复。
- M6–M10 的功能测试、平台矩阵、数据库集成、性能压力和发布验收随实现补充。
