# AGENTS.md — LiteAuth

Windows / Linux 轻量级本地 2FA 桌面客户端（100% 纯 Rust + GPUI 实现，参考 Google Authenticator 的 UI、设计与布局，并内置托盘右键快捷搜索浮窗、离线 Base64 解码视图与便携模式）。产品需求以 `docs/PRD.md` 为唯一事实来源（`docs/archive/PRD_v0.md` 仅为历史参考稿）。

## 技术栈与架构边界

- **架构**：100% 纯 Rust Cargo Workspace（`crates/liteauth-core` + `crates/liteauth-app`，基于 `gpui 0.3` GPU 加速原生渲染）
- **核心边界（严格遵守）**：
  - `crates/liteauth-core/`：拥有全部安全与核心逻辑（零 GUI 依赖）——TOTP/HOTP 计算、Base32 / `otpauth://` / `otpauth-migration://` 解析、Vault 加解密与原子读写（AES-256-GCM / Argon2id / Windows DPAPI / Linux `UnixKeyFileProtector`）、损坏恢复与归档、便携模式路径解析、二维码编解码（含布尔矩阵生成）、离线 Base64 解码与格式化工具、剪贴板保护与定时自动清理、多屏 DPI 窗口几何与四向任务栏浮窗定位算法、非敏感偏好 `prefs.json` 及线程安全 `AppState`。
  - `crates/liteauth-app/`：纯 Rust GPUI 桌面表现层与系统集成层（含 `AppController` 1 Hz 秒边界对齐时钟、Material Design 3 浅/深色 `ThemePalette`、内嵌离线 SVG/PNG 资源、自定义 `EntityInputHandler` 文本输入与 `zeroize` 敏感字段、主窗口 `MainWindow`、`Base64DecoderView`、`VaultRecoveryView`、`LockScreen`、各类弹窗、托盘无边框浮窗 `QuickPopupWindow`，以及 Windows `tray-icon` / Linux 纯 D-Bus `ksni` 托盘、`global-hotkey`、`auto-launch`、`rfd` 原生文件对话框与 Win32 `HWND` 防截屏/置顶控制）。

### 项目目录结构

```text
Cargo.toml                        # 根目录 Cargo Workspace 与统一依赖/Release 配置
.github/workflows/
  ci.yml                          # 自动检查与手动 CI（可选打包）
  build.yml                       # 供 CI 和 Release 共用的 Windows / Linux 检查、构建与打包
  release.yml                     # 按版本标签构建并发布 GitHub Release
docs/
  PRD.md                          # 产品需求文档（唯一事实来源）
  archive/PRD_v0.md               # 历史方案参考稿（非当前实现基线）
packaging/
  linux/package.sh                # Linux DEB / RPM / tar.gz 打包脚本
  linux/liteauth.desktop          # Linux 桌面入口文件
  windows/package.ps1             # Windows EXE / ZIP 打包脚本
crates/
  liteauth-core/                  # 纯无头核心库（零 GUI 依赖）
    src/
      otp/                        # RFC 6238 (TOTP) / RFC 4226 (HOTP)、Base32 与 URI / GA 迁移解析
      vault/                      # 加密存储、DPAPI / UnixKeyFileProtector / Argon2id、便携模式、去重、原子写入与损坏恢复
      qr/                         # 二维码解码（图片/剪贴板/截屏）与导出生成（SVG / 矩阵）
      system/                     # 剪贴板清理、prefs.json、多屏 DPI 几何定位、Windows 防截屏与锁屏检测
      base64.rs                   # 离线 Base64 / Base64URL / Data URI 解码、Hex 与 JSON 美化
      format.rs                   # OTP 分组格式化、账号标题规则、搜索排序与错误本地化
      state.rs                    # AppState 统一业务协调层
  liteauth-app/                   # 纯 Rust GPUI 桌面应用
    assets/icons/                 # 18 个离线内嵌 SVG 图标与 PNG/ICO 应用图标
    src/
      main.rs                     # GPUI Application 启动入口、--silent、托盘/热键调度与双窗口管理
      app_controller.rs           # 共享响应式 AppController、1 Hz 对齐时钟与空闲/锁屏监控
      theme.rs / assets.rs / actions.rs
      desktop/                    # tray (Win tray-icon / Linux ksni)、hotkey、autostart、file_dialog、window_ops
      ui/primitives/              # TextInput (IME/Zeroize)、CountdownTimer、QrRender、Button、Checkbox、ChoiceBar、Modal、SnackBar
      ui/views/                   # MainWindow、QuickPopupWindow、TopBar、AccountCard、FabMenu、Base64DecoderView、LockScreen、VaultRecoveryView 及各类弹窗
```

## 常用命令

```bash
# 开发运行
cargo run -p liteauth-app

# Rust 格式、静态分析与全部单元测试（含 Core 与 GPUI 无头集成测试）
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Linux 下额外校验 X11 后端 feature（需系统安装 libxcb/libxkbcommon-x11）
cargo clippy --workspace --all-targets --features liteauth-app/x11 -- -D warnings

# 构建 Release 发布二进制
cargo build --release -p liteauth-app
cargo build --release -p liteauth-app --features wayland,x11   # Linux 全后端
```

## 安全红线（不可违背）

1. **零明文落盘**：Vault 文件（`vault.dat`）必须整体加密（含密钥、发行方、账号名、备注、顺序与使用时间）；禁止任何明文缓存或临时文件残留。Unix 平台下原子写入 Vault 文件强制 `0600` 权限，每用户设备密钥文件须满足 `0700` 目录 / `0600` 文件且非符号链接校验。`prefs.json` 仅允许存储非敏感的窗口几何与界面偏好，严禁写入任何密钥或账号信息。
2. **原子写入与容错恢复**：更新 Vault 与 `prefs.json` 必须写入同目录临时文件 -> `fsync` -> 原子替换；Vault 每次保存同步更新已校验的 `.bak` 备份且仅在密码学校验通过后自愈主文件；当主文件与 `.bak` 均不可用时进入可恢复状态（`VaultRecoveryView`），不得直接崩溃。
3. **内存与日志卫生**：密钥缓冲区、敏感 `TextInput` 缓冲（主密码/密钥/备份口令）及待处理截屏缓冲使用 `zeroize` 在 Drop/清空/锁定时清零；严禁在日志、错误堆栈、Toast 中打印密钥或验证码。
4. **边界校验**：所有用户输入、URI、导入文件均在 `liteauth-core` 边界严格校验（Base32 合法性与长度、去重、参数范围、Schema 版本、Vault 与加密备份统一上限 50,000 条 / 64 MiB）。
5. **纯离线**：禁止引入任何网络请求、遥测 SDK 或外部资源下载，所有图标与资产通过 `include_bytes!` 编译进二进制。

## UI / 交互硬性规范

- 对标 Google Authenticator：紧凑竖屏主窗口（`380×640`，最小 `340×480`）、等宽数字分组显示（`123 456` / `1234 5678`）、右侧 `canvas` 平滑倒计时饼图（剩余 `<= 5s` 切换警示红）、右下角 Material 3 FAB `+`；大列表使用 GPUI `uniform_list` 虚拟化与隐藏窗口暂停时钟刷新。
- 顶部栏标题支持下拉切换视图（「LiteAuth」2FA 列表与离线「Base64 解码」工具），支持全键盘导航与 IME 输入法组合态保护。
- 托盘右键快捷搜索浮窗（`344×410`）：无边框、支持任务栏四向与溢出区自适应定位、即时搜索与一键复制自动收起、HOTP 原地刷新（1s 冷却）、锁定态不暴露账号并支持浮窗内解锁。
- 所有颜色统一使用 `ThemePalette` 浅/深色 Material Design 3 Token，禁止在视图中硬编码色值。
