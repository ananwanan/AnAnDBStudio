# M10 发布工程架构

桌面标识、安装器配置、签名更新和 CI 使用同一组清晰的交付边界。正式发布需维护者完成 [发布验收](../acceptance/M10.md) 并授权。

应用版本由 Cargo 和 pnpm 清单同步管理。Tauri 配置读取 pnpm 的版本。包使用 AnAnDB Studio 品牌、`anandb` 可执行文件以及 `cc.ananwanan.anandb` 应用标识。Windows 和 Linux 保持旧用户 WebView 配置的访问路径。macOS 用户升级时按手册备份与恢复原版数据。应用关闭先走既有草稿保护，退出时排空 SQLite worker 并记录清理事件。 [安装和恢复](../user-guide/install.md)

默认构建不注册 Tauri 更新插件。带签名更新功能的包仅在预设公钥、HTTPS 清单及支持的安装格式匹配时启用。UI 经自有 IPC 获取候选、接收下载进度，再单独确认安装。下载及清单有大小边界，包在安装前验证签名和版本，网络错误不变更安装。 [诊断和更新边界](../security/diagnostics-and-updates.md)

开发提交执行 CI。Release 工件专用工作流要人工触发、存在与所选主分支提交匹配的稳定标签并具备签名配置。它上传平台包、校验值、签名和静态更新清单。维护者独立决定正式发布。 [维护者发布规程](../release/maintainer.md)
