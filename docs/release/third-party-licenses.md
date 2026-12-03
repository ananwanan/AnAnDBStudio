# 项目许可与第三方组件

AnAnDBStudio 自身的许可等待维护者决定。当前没有项目 LICENSE 文件。下表说明实际依赖的许可主体，发行时以所分发版本的原始许可、许可声明和 NOTICE 为准。

| 组件 | 用途 | 许可 |
| --- | --- | --- |
| Tauri、Tauri 插件 | Desktop shell、原生对话框、可选签名更新 | Apache-2.0 或 MIT |
| rusqlite | SQLite Rust 接口 | MIT |
| SQLite | 嵌入式数据库引擎 | SQLite Public Domain 声明 |
| React、Vite、Tailwind CSS、shadcn/ui | UI 与构建 | MIT |
| TypeScript | 类型检查和编译 | Apache-2.0 |
| Monaco Editor、Dockview、AG Grid Community | SQL IDE、工作台和数据网格 | MIT |
| Inter | UI 字体 | SIL OFL 1.1 |
| reqwest | 签名更新的有界 HTTPS 传输 | Apache-2.0 或 MIT |
| Oxlint | 开发时前端静态检查 | MIT |
| tokio-postgres、postgres-native-tls | PostgreSQL 驱动及系统 TLS | MIT 或 Apache-2.0 |
| mysql_async、mysql_common | MySQL 和 MariaDB 驱动及协议类型 | MIT 或 Apache-2.0 |
| keyring | 系统凭据存储 | MIT 或 Apache-2.0 |
| russh、russh-cryptovec | SSH 客户端及隧道 | Apache-2.0 |

Windows WebView2、macOS WebKit 和 Linux WebKitGTK 由目标系统及打包方式分别提供，其分发条件由维护者结合工件实际内容汇总。AG Grid 使用 Community 包。选择项目许可前核验其与所有待分发组件的兼容性。

每次签名发布从冻结的 Cargo 与 pnpm 锁文件生成依赖清单。把后端、前端及所嵌入字体和资产的许可全文、必要的 NOTICE 和适用的源码义务一并整理。实际打包中启用的特性、传递依赖和部署信任材料仍以最终工件为准。 [Tauri](https://github.com/tauri-apps/tauri) · [AG Grid Community](https://github.com/ag-grid/ag-grid) · [SQLite](https://sqlite.org/copyright.html) · [Inter](https://github.com/rsms/inter)
