# LiteAuth · 轻量级本地离线 2FA 桌面客户端

LiteAuth 是一款面向 **Windows 10 / 11** 的轻量级、纯离线两步验证（2FA）桌面客户端，基于 **Tauri 2 (Rust + WebView2) + React + TypeScript** 构建。主界面复刻 Google Authenticator 的简洁交互，并针对桌面高频取码场景提供**任务栏托盘右键快捷搜索浮窗**与**免安装便携模式**。

---

## 核心特性

- **Google Authenticator 风格主界面**：等宽数字分组（6 位 `XXX XXX` / 8 位 `XXXX XXXX`）、顺时针平滑圆形倒计时饼图、剩余 `≤ 5` 秒警示红、点击卡片一键复制验证码、支持置顶与拖拽排序。
- **任务栏托盘右键快捷搜索浮窗**：
  - 常驻 Windows 系统托盘，右键点击托盘图标即可在图标附近弹出无边框快捷浮窗（自动适配任务栏四向停靠、Win11 溢出区与多显示器边界）。
  - 弹出自动聚焦搜索框，输入服务商或账号名即时过滤，支持 `↑` / `↓` + `Enter` 或单击直接复制并自动收起。
  - 支持 HOTP 条目原地刷新且不收起浮窗（带 1 秒防抖冷却）；支持设置「浮窗优先显示最近使用」以及「互换托盘左右键」。
  - 锁定态下绝不暴露任何账号名或验证码，直接在浮窗内输入主密码解锁。
- **标准 OTP 算法与多渠道导入**：
  - 完整支持 **TOTP（RFC 6238）** 与 **HOTP（RFC 4226）**（SHA1 / SHA256 / SHA512，6 / 8 位，自定义周期与计数器），并通过官方测试向量校验。
  - 支持手动输入 Base32 密钥（自动规范化空格/连字符/大小写，区分非法字符与密钥过短，按密钥字节 + OTP 类型自动去重）、粘贴 `otpauth://` 链接、导入图片二维码、剪贴板截图识别（`Ctrl+V`）、内置屏幕框选截图识别，以及 **Google Authenticator `otpauth-migration://` 批量迁移**。
- **免安装便携模式（Portable）**：
  - 在可执行文件同级目录创建 `portable.flag` 文件或 `data/` 目录即可自动启用便携模式，数据存储于同级 `data/` 目录，默认不向宿主机写入开机自启注册表。
  - **跨设备提示**：默认使用绑定当前 Windows 账户的 DPAPI 加密；如需在多台电脑间携带便携版，请先在设置中启用 **Argon2id 主密码保护**。
- **桌面友好体验**：
  - 支持开机静默启动至托盘（`--silent`）、关闭主窗口最小化至托盘、全局唤起快捷键、窗口置顶、深浅色主题跟随系统。
  - 自动记住主窗口位置与尺寸；副屏拔除或越界时自动居中回退至主屏工作区。

---

## 安全与隐私设计

- **100% 纯离线**：零网络请求、零外部 CDN（严格 CSP `connect-src 'none'`），所有二维码编解码与 OTP 计算均在本地 Rust 核心完成。
- **磁盘零明文**：整个密钥库（含密钥、服务商、账号名、备注、顺序与设置）统一经 **AES-256-GCM** 加密存储于 `vault.dat`，非敏感桌面布局偏好独立保存于 `prefs.json`。
- **双模式密钥保护**：
  - 默认：Windows DPAPI（`CryptProtectData`）绑定当前登录用户，开箱即用。
  - 可选主密码模式：**Argon2id**（64 MiB / 3 轮迭代）派生密钥，解锁后才加载解密数据，支持空闲自动锁定与 Windows 锁屏（`Win + L`）自动锁定。
- **原子写入与断电防损**：`同目录临时文件 -> fsync -> MoveFileExW 原子替换`，同时维护已校验的 `.bak` 备份以便损坏自动回退。
- **内存与剪贴板卫生**：敏感缓冲使用 `zeroize` 在锁定或释放时清零；复制验证码时自动排除 Windows 剪贴板历史（`Win + V`）与云剪贴板同步，并支持定时自动清空（不误清用户后续复制的新内容）；支持防录屏保护（`SetWindowDisplayAffinity`）与隐私遮罩模式。
- **加密备份**：支持导出/导入独立口令加密的 `.liteauth` 备份文件，以及单账号二次验证后查看原始密钥与反向导出 `otpauth://` 二维码。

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
| `Esc` | 依次关闭弹窗 / 清空搜索 / 隐藏窗口 |
| `liteauth.exe --silent` | 启动后静默驻留系统托盘，不弹出主窗口 |

---

## 本地开发与构建

### 环境要求

- **Node.js** 22+ 与 **pnpm** 10+
- **Rust** stable（1.77+，含 `rustfmt` 与 `clippy`）
- Windows 发布构建需 Windows 10/11 环境（含 WebView2 Runtime 与 MSVC 工具链）；也可通过仓库内置的 `.github/workflows/build.yml` 在 GitHub Actions 上自动编译 NSIS / MSI 安装包与独立 `.exe`。

### 常用命令

```bash
# 安装前端依赖
pnpm install

# 启动开发环境（Windows）
pnpm tauri dev

# 构建 Windows 发布版（NSIS / MSI / liteauth.exe）
pnpm tauri build

# 前端类型检查、Lint、单元测试与生产构建
pnpm typecheck
pnpm lint
pnpm test
pnpm build

# Rust 格式检查、Clippy 静态分析与单元测试
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
```

---

## 目录结构

```text
LiteAuth/
├── docs/                     # 产品文档
│   ├── PRD.md                # 产品需求文档（当前实现基线）
│   └── archive/              # 历史方案参考稿归档
├── src/                      # React + TypeScript 前端表现层（纯 UI 与交互状态）
│   ├── components/           # 主窗口组件、弹窗与托盘快捷浮窗 (QuickPopup)
│   ├── hooks/                # 主题、OTP 时钟与空闲锁定 Hooks
│   ├── services/             # 强类型 Tauri IPC 封装
│   ├── styles/               # Material Design 3 CSS 变量令牌与全局样式
│   ├── types/                # 前后端对齐的数据类型定义
│   └── utils/                # 验证码格式化、搜索排序、Base32 校验与错误映射
├── src-tauri/                # Rust 核心与 Windows 系统集成层
│   └── src/
│       ├── otp/              # RFC 6238 / RFC 4226 算法、Base32、otpauth:// 与 GA 迁移解析
│       ├── vault/            # AES-256-GCM / DPAPI / Argon2id 加密库、便携模式、去重、原子存储与迁移
│       ├── qr/               # 离线二维码编解码与屏幕区域截屏
│       ├── system/           # 剪贴板保护、托盘与快捷浮窗定位、窗口几何恢复、prefs 持久化
│       └── commands/         # Tauri IPC 命令、窗口权限隔离与输入校验边界
└── .github/workflows/        # Windows 自动测试、打包与 Release 工作流
```

---

## 数据存储路径

- **标准模式**：`%APPDATA%\LiteAuth\vault.dat`（加密密钥库）、`vault.dat.bak`（原子回退备份）、`prefs.json`（非敏感窗口与界面偏好）
- **便携模式**（存在同级 `portable.flag` 或 `data/` 目录）：`<exe 同级目录>\data\vault.dat`、`vault.dat.bak`、`prefs.json`

---

## 相关文档

- [产品需求文档（docs/PRD.md）](docs/PRD.md)
- [工程架构与开发约定（AGENTS.md）](AGENTS.md)
