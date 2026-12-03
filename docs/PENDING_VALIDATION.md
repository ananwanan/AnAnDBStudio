# M5–M10 验证与发布前事项

## 已执行

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过。 |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | Linux 集成工作区通过，包含签名更新功能的编译检查。 |
| `cargo test --locked --offline -p anandbstudio --lib -- --test-threads=1` | Linux 原生适配层 29 项通过，包含 SQLite 恢复协调、SSH 文件授权、诊断、远程导入和导出边界。通过在本地用户空间提供缺失的 GTK/WebKitGTK 开发文件并映射系统运行库完成链接。 |
| SQLite 驱动回归 | 36 个单元测试、4 个浏览集成测试和 7 个文件工具集成测试通过。数据编辑全套中 6 项通过，历史取消用例有一次收到 `Expired` 而预期 `Cancelled`。最终分支单独复跑通过；基线分离工作树曾单独通过。按原任务约定暂缓该历史问题的专项修复。 |
| PostgreSQL 17.12 | 本地集成分支 6 项实时测试通过，覆盖类型、DDL、并发、取消、视图重建及 TLS 主机名。 |
| MySQL 8.4.13 | 本地集成分支 7 项服务端和 1 项触发器测试通过，包括结构比较、事务编辑、取消及单语句视图预览。 |
| MariaDB 11.4 | 里程碑分支 5 项基础服务端和 1 项 TLS 测试通过。最新视图、触发器及结构比较用例已进入可复现 CI，仍待该引擎实机跑全。 |
| 结果导出、SSH 与扩展 | 查询 crate 4 项单元测试、扩展注册表 2 项单元测试、SSH 2 项单元和 3 项环回集成测试通过。 |
| `pnpm typecheck`、`pnpm lint`、`pnpm test --maxWorkers=2`、`pnpm build` | 最终前端 39 文件、120 项通过。构建完成。Vite 提示部分产物超过 500 kB。较早高并发测试中一个已有 AG Grid 等待用例超时，最终全套通过。 |
| `node --test scripts/m05-security.test.mjs`、`node scripts/release/check-release.mjs` | 4 项 IPC 安全审计和 3 项发行脚本检查通过。发行检查包含包清单、校验和与无效签名元数据。 |

## 集中验收

1. 在 Windows、Linux 和 macOS 原生桌面上复核 SQLite 重建、备份恢复、取消和关闭保护，以及四引擎正常连接、查询、结构和编辑路径。检查原生文件对话框、凭据存取、网络断开后的预期状态，并验证远程 JSONL 导入和结果导出从 UI 到服务端的完整链路。
2. 使用真实 SSH 服务器组合测试远程连接的 TLS 主机名校验、主机密钥轮换及应用关闭清理。复跑 MariaDB 最新结构操作和比较预览。
3. 执行先前暂缓的 Windows IME、Dockview 拖放、Ubuntu 历史取消/超时、异常断电、大文件压力及跨平台全量回归。
4. 使用平台 runner 构建并安装 Windows MSI/NSIS、Linux AppImage/deb/rpm 和 macOS DMG。验证已有配置升级、卸载策略、架构矩阵和运行依赖。仓库中的发布准备工作流尚未执行正式打包和对外发布。
5. 由维护者确认项目许可、发布版本和签名凭据。具备 Windows/Apple 签名材料、Apple 公证权限及更新签名密钥后，验证签名安装包、校验清单和通过签名认证的更新。普通构建默认关闭真实自动更新。

[开发进度](DEVELOPMENT_PROGRESS.md) · [发布指南](release/maintainer.md) · [里程碑证据](acceptance)
