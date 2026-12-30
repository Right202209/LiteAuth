# LiteAuth · 轻量级本地离线 2FA 桌面客户端（Rust + GPUI）

LiteAuth 是一款面向 **Windows 10 / 11** 与 **Linux** 桌面的轻量级、纯离线两步验证（2FA）客户端，采用 **100% 纯 Rust + GPUI** 原生 GPU 加速架构构建（零 WebView、零 Node.js、零 GTK 依赖）。主界面复刻 Google Authenticator 的简洁交互，内置**任务栏托盘右键快捷搜索浮窗**、**离线 Base64 解码视图**与**免安装便携模式**。

---

## 核心特性

- **Google Authenticator 风格原生界面**：基于 GPUI 构建的 Material Design 3 界面，提供等宽数字分组（6 位 `XXX XXX` / 8 位 `XXXX XXXX`）、`canvas` 顺时针平滑圆形倒计时饼图、剩余 `≤ 5` 秒警示红、点击卡片一键复制验证码、置顶与拖拽排序；采用 `uniform_list` 虚拟化渲染、1 Hz 秒边界对齐时钟与隐藏窗口暂停刷新。
- **任务栏托盘右键快捷搜索浮窗（`344×410`）**：
  - 常驻系统托盘（Windows 使用原生 `tray-icon`，Linux 使用纯 D-Bus `ksni`），右键点击托盘图标即可在图标附近弹出无边框快捷浮窗（自动适配任务栏四向停靠、Win11 溢出区与多显示器边界）。
  - 弹出自动聚焦搜索框，支持 `↑` / `↓` + `Enter` 或单击复制并自动收起；HOTP 条目支持原地刷新（1 秒防抖冷却）；支持「浮窗优先显示最近使用」与「互换托盘左右键」。
  - 锁定态下绝不暴露任何账号名或验证码，可直接在浮窗内输入主密码解锁（失焦或隐藏时立即清零密码缓冲）。
- **标准 OTP 算法与多渠道导入**：
  - 完整支持 **TOTP（RFC 6238）** 与 **HOTP（RFC 4226）**（SHA1 / SHA256 / SHA512，6 / 8 位，自定义周期与计数器），全部通过官方测试向量校验。
  - 支持手动输入 Base32 密钥（自动规范化空格/连字符/大小写，区分非法字符与密钥过短，按密钥字节 + OTP 类型自动去重）、粘贴 `otpauth://` 链接、原生文件对话框选择二维码图片、剪贴板截图识别（`Ctrl+V`）、Windows 屏幕框选截图识别，以及 **Google Authenticator `otpauth-migration://` 批量迁移**（支持 1-based 精确报错与「跳过无效条目」报告）。
- **内置离线 Base64 解码视图**：
  - 通过顶部标题下拉菜单在「LiteAuth（2FA 验证码列表）」与「Base64 解码」视图之间快速切换，切换视图自动保留会话状态，锁定密钥库时自动清空。
  - 完全离线支持标准 Base64、Base64URL（URL-Safe）与 `data:...;base64,` Data URI，支持 UTF-8 文本 / Hex 十六进制切换、JSON 格式化预览、二进制字节提示、无效字符精确位置定位、1 MiB 长度保护、大文本防抖解码与分片懒渲染。
- **免安装便携模式（Portable）**：
  - 在可执行文件同级目录创建 `portable.flag` 文件或 `data/` 目录即可自动启用便携模式，数据存储于同级 `data/` 目录，默认不向宿主机写入开机自启项。
  - **跨设备提示**：默认使用绑定当前系统账户/本机设备密钥的保护方式；如需跨设备携带便携版，请先在设置中启用 **Argon2id 主密码保护**。

---

## 安全与隐私设计

- **100% 纯离线**：零网络请求、零外部 CDN，所有图标与资产通过 `include_bytes!` 编译内嵌于二进制。
- **磁盘零明文**：整个密钥库（含密钥、服务商、账号名、备注、顺序与设置）统一经 **AES-256-GCM** 加密存储于 `vault.dat`，非敏感桌面布局偏好独立保存于 `prefs.json`（Unix 平台写入强制 `0600` 权限）。
- **双模式密钥保护**：
  - 默认：Windows 使用 DPAPI（`CryptProtectData`）绑定当前登录用户；Linux 使用每用户本地随机设备密钥（`UnixKeyFileProtector`，`0700` 目录 / `0600` 权限及符号链接校验）。
  - 可选主密码模式：**Argon2id**（64 MiB / 3 轮迭代，运行于后台线程池不阻塞 UI）派生密钥，支持空闲自动锁定与 Windows 锁屏（`Win + L`）自动锁定。
- **原子写入、断电防损与损坏恢复**：
  - `同目录临时文件 -> fsync -> 原子替换`，同步维护已校验的 `vault.dat.bak`；主文件异常回退自愈时展示可关闭恢复提示；双文件异常时自动进入 `VaultRecoveryView`（支持 `.liteauth` 恢复或 `.corrupted` 归档重置）。
- **内存与剪贴板卫生**：敏感密钥缓冲区、敏感文本输入框（主密码/密钥/备份口令）及截屏缓冲使用 `zeroize` 清零；复制验证码自动排除剪贴板历史（Windows `Win + V` 与云剪贴板 / Linux `exclude_from_history`）并支持定时自动清空；Windows 支持 `SetWindowDisplayAffinity` 防录屏保护，全平台支持隐私遮罩模式。

---

## 快捷键与启动参数

| 入口 / 快捷键 | 功能 |
| --- | --- |
| 托盘右键（可与左键互换） | 弹出/收起任务栏快捷搜索浮窗 |
| 托盘左键 | 显示/隐藏主窗口 |
| `Ctrl + Shift + A`（可在设置修改） | 全局快捷键唤起/隐藏主窗口 |
| `Ctrl + F` | 主窗口内聚焦搜索 |
| `Ctrl + N` | 主窗口内打开「添加账号」 |
| `Ctrl + V` | 主窗口直接识别剪贴板中的二维码截图 |
| `Ctrl + L` | 立即锁定密钥库（启用主密码时） |
| `↑` / `↓` + `Enter` | 键盘选择账号并复制验证码 |
| `Esc` | 依次关闭弹窗 / 菜单 / 清空搜索 |
| `liteauth --silent` | 启动后静默驻留系统托盘，不弹出主窗口 |

---

## 本地开发与构建

### 环境要求

- **Rust** stable（1.95+，含 `rustfmt` 与 `clippy`）
- **Windows**：Windows 10/11 + MSVC 工具链。
- **Linux**：Wayland / X11 + Vulkan / fontconfig / freetype / dbus 开发库（如 `libwayland-dev`、`libxkbcommon-dev`、`libvulkan-dev`、`libfontconfig1-dev`、`libfreetype-dev`、`libdbus-1-dev`；启用 `--features x11` 另需 `libxcb1-dev`、`libxkbcommon-x11-dev`）。

### 常用命令

```bash
# 开发运行
cargo run -p liteauth-app

# 格式检查、Clippy 静态分析与全部测试（Core + GPUI 无头集成测试）
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Linux 下同时启用 Wayland + X11 构建 Release
cargo build --release -p liteauth-app --features wayland,x11

# Windows 构建 Release
cargo build --release -p liteauth-app
```

---

## 目录结构

| 路径 | 职责 |
| --- | --- |
| `Cargo.toml` 和 `Cargo.lock` | Cargo Workspace、共享配置和依赖锁定 |
| `crates/liteauth-core/` | 无 GUI 的业务逻辑，包括 OTP、Vault、QR 和 Base64 |
| `crates/liteauth-app/` | GPUI 桌面应用、系统集成、内嵌资源和原生包元数据 |
| `packaging/linux/` | Linux 打包脚本和桌面入口 |
| `packaging/windows/` | Windows 便携 ZIP 打包脚本 |
| `.github/workflows/` | CI、共享构建和 GitHub Release 工作流 |
| `docs/` | 产品需求和历史文档 |

## CI 与发布

- **手动 CI**。在 GitHub 的 **Actions → CI → Run workflow** 选择分支并运行。默认在 Windows 和 Linux 上检查格式、运行 Clippy 和测试，然后构建并上传产物。取消勾选 `package` 可以只跑检查。推送到 `main` 或向 `main` 提交 PR 时也会自动运行 CI。
- **发布**。确认根 `Cargo.toml` 的版本号和 `Cargo.lock` 已更新后，给包含新工作流和打包脚本的提交创建并推送 `v0.2.0` 形式的标签。推送标签会自动发布。对于已推送且尚未发布的标签，也可以在 **Actions → Release → Run workflow** 中填写 `tag` 来发布。

手动入口需要对应的工作流已进入默认分支。发布流程使用标签对应的提交重新检查和构建，两平台通过后才创建 GitHub Release。附件包括 Windows x64 EXE 和 ZIP，以及 Linux x64 DEB、RPM 和 tar.gz。`v0.2.0-rc.1` 形式的标签会标记为预发布版本。

---

## 许可协议

本项目遵循仓库内对应开源协议发布。
