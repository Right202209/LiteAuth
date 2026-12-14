# AGENTS.md — LiteAuth

Windows 轻量级本地 2FA 桌面客户端（参考 Google Authenticator 的 UI、设计与布局，并内置托盘右键快捷搜索浮窗与便携模式）。产品需求以 `docs/PRD.md` 为唯一事实来源（`docs/archive/PRD_v0.md` 仅为历史参考稿）。

## 技术栈与架构边界

- **架构**：Tauri 2（Rust 后端 + Windows WebView2）+ React + TypeScript + Vite
- **核心边界（严格遵守）**：
  - `src-tauri/`（Rust）：拥有全部安全与核心逻辑——TOTP/HOTP 计算、Base32 / `otpauth://` / `otpauth-migration://` 解析、Vault 加解密与原子读写（AES-256-GCM / Argon2id / Windows DPAPI）、便携模式路径解析、二维码编解码、剪贴板保护与自动清理、托盘快捷浮窗与多屏 DPI 几何定位、非敏感偏好 `prefs.json` 与全局快捷键。
  - `src/`（Frontend）：纯 UI 展示与交互（包含主窗口 `App.tsx` 与托盘浮窗 `QuickPopup.tsx`），**禁止**直接读写密钥文件、**禁止**在 `localStorage`/内存长期缓存明文密钥；仅通过类型安全的 Tauri IPC Commands 与后端交互。

### 项目目录结构

```text
docs/
  PRD.md                    # 产品需求文档（唯一事实来源）
  archive/PRD_v0.md         # 历史方案参考稿（非当前实现基线）
src-tauri/src/
  otp/                      # RFC 6238 (TOTP) / RFC 4226 (HOTP)、Base32 与 URI / GA 迁移解析
  vault/                    # 加密存储、DPAPI/Argon2id 密钥派生、便携模式、去重、原子写入与备份恢复
  qr/                       # 二维码解码（图片/剪贴板/截屏）与导出生成
  commands/                 # Tauri IPC 命令入口、窗口权限隔离与参数校验
  system/                   # 托盘与快捷浮窗定位、多屏 DPI 几何恢复、prefs.json、剪贴板清理、防截屏与锁屏检测
src/
  components/               # AccountCard、CountdownTimer、QuickPopup、FabMenu、各类弹窗等
  hooks/                    # 主题、OTP 倒计时同步、空闲自动锁定
  services/                 # 强类型 Tauri invoke 封装
  styles/                   # Material Design 3 浅色/深色主题 Design Tokens 与全局样式
  types/                    # 前后端对齐的数据类型与默认配置
  utils/                    # 验证码格式化、搜索/排序、Base32 前端校验与错误码映射
```

## 常用命令

```bash
# 开发运行
pnpm tauri dev

# 前端检查、测试与生产构建
pnpm typecheck && pnpm lint && pnpm test && pnpm build

# Rust 格式、静态分析与单元测试
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml

# 构建 Windows 发布包
pnpm tauri build
```

## 安全红线（不可违背）

1. **零明文落盘**：Vault 文件（`vault.dat`）必须整体加密（含密钥、发行方、账号名、备注、顺序与使用时间）；禁止任何明文缓存或临时文件残留。`prefs.json` 仅允许存储非敏感的窗口几何与界面偏好，严禁写入任何密钥或账号信息。
2. **原子写入**：更新 Vault 与 `prefs.json` 必须写入同目录临时文件 -> `fsync` -> 原子替换；Vault 维护 `.bak` 校验备份且仅在密码学校验通过后自愈主文件。
3. **内存与日志卫生**：密钥缓冲区及待处理截屏缓冲使用 `zeroize` 在 Drop/锁定时清零；严禁在日志、错误堆栈、Toast 中打印密钥或验证码。
4. **边界校验与窗口隔离**：所有用户输入、URI、导入文件均在 Rust 边界严格校验（Base32 合法性与长度、去重、参数范围、JSON Schema 版本），高危管理命令限制仅允许主窗口调用，非法输入快速失败并返回安全错误码。
5. **纯离线**：禁止引入任何网络请求、遥测 SDK 或外部字体 CDN（严格 CSP `connect-src 'none'`，字体与图标均本地打包）。

## UI / 交互硬性规范

- 对标 Google Authenticator：紧凑竖屏主窗口（`380×640`，最小 `340×480`）、等宽数字（`tabular-nums`）分组显示（`123 456` / `1234 5678`）、右侧平滑倒计时圆环（剩余 `<= 5s` 切换警示红）、右下角 Material 3 FAB `+`。
- 托盘右键快捷搜索浮窗（`344×410`）：无边框、支持任务栏四向与溢出区自适应定位、即时搜索与一键复制自动收起、HOTP 原地刷新（1s 冷却）、锁定态不暴露账号并支持浮窗内解锁。
- 单击卡片即复制无空格纯数字并弹出轻量 Toast；重命名/编辑仅更新元数据，不影响密钥与 OTP 周期。
- 所有颜色使用浅/深色 CSS 变量 Token，禁止在组件中硬编码色值。

## 开发与验证约定

- **实现前先读 `docs/PRD.md`**，不自行扩展范围边界（如云同步、密码管理、浏览器插件）。
- **测试先行**：
  - OTP 模块必须覆盖 RFC 6238 / RFC 4226 官方测试向量、边界时间点与 Base32 校验规则。
  - Vault 模块必须覆盖加解密往返、错误密码拒绝、损坏文件回滚、去重、便携模式路径解析与版本迁移。
  - System 模块必须覆盖多屏 DPI 几何恢复、四向任务栏浮窗定位与 `prefs.json` 损坏降级。
  - 核心交互（添加、命名、搜索、复制、倒计时变红、托盘快捷浮窗）需有自动化测试。
- **代码风格**：小文件高内聚（单文件建议 200–400 行）、函数单一职责、禁止静默吞掉错误（Rust 使用 `thiserror` 明确错误类型，前端统一转换为可读提示）。
- **提交前**：必须通过前端类型检查/Lint/测试与 `cargo fmt` / `cargo clippy --all-targets` / `cargo test`，不留未使用的依赖或死代码。
