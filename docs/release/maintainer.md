# 维护者发布规程

当前构建版本以 `package.json` 的版本和 `src-tauri/Cargo.toml` 的同一版本为准，Tauri 从 `package.json` 读取打包版本。本仓库的目标发布为 v1.0.0。版本号、创建标签及正式发布均由维护者在验收后操作。

## 编译与工件

普通 CI 运行 Rust 格式、Clippy、工作区测试、前端类型检查、Oxlint、Vitest、前端构建和 IPC 审计。在修改桌面打包路径的 PR 上，Desktop packages 生成验证包；也可手动启动。签名准备工作流需要显式手动触发，并检查已有的稳定标签指向所选提交、提交在 `main` 上且版本字段一致。工作流只上传 Actions 工件。

| Runner | 架构 | 工件 |
| --- | --- | --- |
| Windows 2022 | x86_64 | MSI、NSIS |
| Windows 2022 | Windows ARM64 交叉编译 | NSIS |
| Ubuntu 24.04 | x86_64 | AppImage、deb、rpm |
| Ubuntu 24.04 ARM | ARM64 | deb、rpm |
| macOS 15 Intel | x86_64 | DMG |
| macOS 15 | Apple Silicon | DMG |

macOS 的 DMG 内为 `.app`。如需本地准备通用包，先安装 Apple Silicon 与 Intel 两个 Rust target，再在 macOS 上运行 `pnpm tauri build --target universal-apple-darwin --bundles app dmg`。检查 `.app` 的可执行文件包含两种架构。通用包尚无自动发布条目。

## 签名配置

创建受保护的 GitHub 环境 `release-signing`，限制到审核过的分支或标签，配置维护者审批。确认 Windows 签名证书和 Apple Developer ID 证书有效，权限满足公证要求。用 GitHub 环境变量提供公开设置，用环境 secrets 提供私密内容。

| 平台 | 环境设置 |
| --- | --- |
| Windows | Secrets `WINDOWS_CERTIFICATE`（base64 PFX）、`WINDOWS_CERTIFICATE_PASSWORD`。Tauri 使用 SHA-256 文件摘要和时间戳，CI 核验 Authenticode。ARM64 NSIS 仍需要在真实 Windows ARM64 上验收。 |
| macOS | Secrets `APPLE_CERTIFICATE`、`APPLE_CERTIFICATE_PASSWORD`、`APPLE_SIGNING_IDENTITY`、`APPLE_API_ISSUER`、`APPLE_API_KEY` 和 `APPLE_API_KEY_BASE64`。后者为 Base64 编码的公证 API 私钥内容；工作流写入 runner 的临时目录并在结束后清理。 |
| 更新签名 | Secrets `TAURI_SIGNING_PRIVATE_KEY`、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。Variables `ANANDB_UPDATE_PUBLIC_KEY` 和 `ANANDB_UPDATE_URL`。清单 URL 可为 `https://github.com/ananwanan/AnAnDBStudio/releases/latest/download/latest.json`。 |

签名更新使用独立的更新包签名和平台代码签名，两者均需验证。GitHub Release 里的包文件名必须和 `latest.json` 一致；保留版本绑定的签名和 SHA-256 文件。清单任务重新计算各 runner 上传的安装包和签名的 SHA-256，校验架构与格式完整性，并生成 `latest.json` 和覆盖所有待发布文件的 `SHA256SUMS.txt`。

准备 Release 时，从 `anandb-packages-*` 工件中提取安装包和对应 `.sig` 文件，从 `anandb-release-manifest` 工件中提取 `latest.json`、`SHA256SUMS.txt`，置于同一目录。运行 `sha256sum --check SHA256SUMS.txt` 或等价系统命令，然后使用清单里的原文件名上传。各平台的 `SHA256SUMS-*.txt` 用于 Actions 工件核对。AppImage、MSI、NSIS 和 Mac app 采用各自更新包。deb、rpm 通过原包渠道升级。

## 发布前各项验证

1. 完成 [待集中验证](../PENDING_VALIDATION.md) 中的桌面、数据库和恢复用例，记录实际 OS、CPU、服务版本和运行结果。
2. 检查 Windows 的安装、卸载、旧配置保留、授权签名、WebView2 缺失时的提示和 MSI/NSIS 升级，两种处理器架构分别验证。
3. 检查 Linux 的包依赖、启动菜单、磁盘空间、WebKitGTK 及 AppImage 更新，并在目标 Debian 和 RPM 系发行版验证。
4. 在 Intel 和 Apple Silicon macOS 安装各自 DMG，验证 Gatekeeper、签名、已装旧版、未保存修改和更新失败恢复。
5. 在隔离环境测试签名包、损坏包、公告版本错配和缺签名。签名素材不要用于日常开发。
6. 由维护者核定项目许可、分发声明、产品版本、发布说明及工件完整性。完成验收后，由维护者选择何时创建正式 Release。 [许可与第三方组件](third-party-licenses.md)

[官方 Windows 安装包指南](https://v2.tauri.app/distribute/windows-installer/) · [官方 macOS 签名指南](https://v2.tauri.app/distribute/sign/macos/) · [官方 updater 指南](https://v2.tauri.app/plugin/updater/)
