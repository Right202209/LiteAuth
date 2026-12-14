# AGENTS.md — LiteAuth

Windows 轻量级本地 2FA 桌面客户端（参考 Google Authenticator 的 UI、设计与布局）。产品需求以 `PRD.md` 为唯一事实来源。

## 技术栈与架构边界

- **架构**：Tauri 2（Rust 后端 + Windows WebView2）+ React + TypeScript + Vite
- **核心边界（严格遵守）**：
  - `src-tauri/`（Rust）：拥有全部安全与核心逻辑——TOTP/HOTP 计算、Base32 / `otpauth://` / `otpauth-migration://` 解析、Vault 加解密与原子读写（AES-256-GCM / Argon2id / Windows DPAPI）、二维码解码、剪贴板自动清理、托盘与全局快捷键。
  - `src/`（Frontend）：纯 UI 展示与交互，**禁止**直接读写密钥文件、**禁止**在 `localStorage`/内存长期缓存明文密钥；仅通过类型安全的 Tauri IPC Commands 与后端交互。

### 推荐目录结构

```text
src-tauri/src/
  otp/         # RFC 6238 (TOTP) / RFC 4226 (HOTP) 与 URI 解析
  vault/       # 加密存储、DPAPI/Argon2id 密钥派生、原子写入与备份恢复
  qr/          # 二维码解码（图片/剪贴板/截屏）与导出生成
  commands/    # Tauri IPC 命令入口与参数校验
  system/      # 系统托盘、全局快捷键、剪贴板定时清理、防截屏
src/
  components/  # AccountCard、CountdownTimer、FabMenu、AddAccountModal 等
  hooks/       # 倒计时同步、快捷键、搜索过滤
  services/    # Tauri invoke 封装与类型定义
  styles/      # Material Design 3 浅色/深色主题 Design Tokens
```

## 常用命令（脚手架初始化后使用）

```bash
# 开发运行
pnpm tauri dev

# 前端检查与测试
pnpm typecheck && pnpm lint && pnpm test

# Rust 检查与测试
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml

# 构建 Windows 发布包
pnpm tauri build
```

## 安全红线（不可违背）

1. **零明文落盘**：Vault 文件必须整体加密（含密钥、发行方、账号名、备注）；禁止任何明文缓存或临时文件残留。
2. **原子写入**：更新 Vault 必须写入同目录临时文件 -> `fsync` -> 原子替换，并维护 `.bak` 校验备份。
3. **内存与日志卫生**：密钥缓冲区使用 `zeroize` 在 Drop/锁定时清零；严禁在日志、错误堆栈、Toast 中打印密钥或验证码。
4. **边界校验**：所有用户输入、URI、导入文件均在 Rust 边界严格校验（Base32 合法性、参数范围、JSON Schema 版本），非法输入快速失败并返回安全错误码。
5. **纯离线**：禁止引入任何网络请求、遥测 SDK 或外部字体 CDN（字体与图标均本地打包）。

## UI / 交互硬性规范

- 对标 Google Authenticator：紧凑竖屏列表、等宽数字（`tabular-nums`）分组显示（`123 456` / `1234 5678`）、右侧平滑倒计时圆环（剩余 `<= 5s` 切换警示红）、右下角 Material 3 FAB `+`。
- 单击卡片即复制无空格纯数字并弹出轻量 Toast；重命名/编辑仅更新元数据，不影响密钥与 OTP 周期。
- 所有颜色使用浅/深色 CSS 变量 Token，禁止在组件中硬编码色值。

## 开发与验证约定

- **实现前先读 `PRD.md`**，不自行扩展范围边界（如云同步、密码管理、浏览器插件）。
- **测试先行**：
  - OTP 模块必须覆盖 RFC 6238 / RFC 4226 官方测试向量与边界时间点。
  - Vault 模块必须覆盖加解密往返、错误密码拒绝、损坏文件回滚、版本迁移。
  - 核心交互（添加、命名、搜索、复制、倒计时变红）需有自动化测试。
- **代码风格**：小文件高内聚（单文件建议 200–400 行）、函数单一职责、禁止静默吞掉错误（Rust 使用 `thiserror` 明确错误类型，前端统一转换为可读提示）。
- **提交前**：必须通过前端类型检查/测试与 `cargo clippy` / `cargo test`，不留未使用的依赖或死代码。
