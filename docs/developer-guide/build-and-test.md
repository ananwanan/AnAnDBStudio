# 构建与测试

使用 Rust Stable、Node.js 24 和 pnpm 10，保留仓库里的两份锁文件。Linux Desktop 开发需要 WebKitGTK 4.1、GTK 3、libxdo、appindicator、librsvg 和常见编译工具。Windows 需要 MSVC 工具链和 WebView2，macOS 需要 Xcode Command Line Tools。 [Tauri 先决条件](https://v2.tauri.app/start/prerequisites/)

```sh
pnpm install --frozen-lockfile
pnpm typecheck
pnpm lint
pnpm test
pnpm build
node --test scripts/m05-security.test.mjs scripts/release/check-release.mjs
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
pnpm tauri dev
```

## 真实数据库集成

`tests/integration/compose.yaml` 固定测试服务版本和回环端口。该配置使用公开的临时测试账号，适用范围为本机 disposable fixtures。CI 对每种驱动启动相应容器，等待健康检查，然后运行真正连接到该数据库的驱动测试。避免把上述固定凭据用于任何持久化或联网可访问的环境。

```sh
docker compose -f tests/integration/compose.yaml up -d --wait
ANANDB_TEST_PG_HOST=127.0.0.1 ANANDB_TEST_PG_PORT=15432 ANANDB_TEST_PG_DATABASE=anandb_test \
  ANANDB_TEST_PG_USER=anandb_test ANANDB_TEST_PG_PASSWORD=anandb_fixture_password \
  cargo test --locked -p anandb-driver-pg --test live

for fixture in mysql:13306 mariadb:13307; do
  ANANDB_MYSQL_HOST=127.0.0.1 ANANDB_MYSQL_PORT="${fixture#*:}" ANANDB_MYSQL_DATABASE=anandb_test \
    ANANDB_MYSQL_USERNAME=anandb_test ANANDB_MYSQL_PASSWORD=anandb_fixture_password \
    ANANDB_MYSQL_EXPECT_DIALECT="${fixture%:*}" \
    cargo test --locked -p anandb-driver-mysql --test server --test trigger -- --ignored
done
docker compose -f tests/integration/compose.yaml down -v
```

TLS 证书链和 SSH 主机密钥的验证属于单独的集成与桌面验收。发布打包及签名见 [维护者发布规程](../release/maintainer.md)。
