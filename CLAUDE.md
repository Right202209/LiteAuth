# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project State & Source of Truth

LiteAuth is a lightweight, offline-only Windows 10/11 and Linux 2FA desktop client built in **100% pure Rust using GPUI (`gpui 0.3`)**, modeled after Google Authenticator's UI and layout, with a taskbar tray right-click quick-search popup, an offline Base64 decoder view, and portable mode.

Treat `docs/PRD.md` as the active product source of truth (`docs/archive/PRD_v0.md` is kept strictly as historical reference) and `AGENTS.md` as the repository-level engineering spec.

## Development & Verification Commands

```bash
# Development run & release build
cargo run -p liteauth-app
cargo build --release -p liteauth-app
cargo build --release -p liteauth-app --features wayland,x11   # Linux Wayland + X11

# Workspace format, clippy & tests
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p liteauth-core <test_name>                        # Single core test
cargo test -p liteauth-app <test_name>                         # Single GPUI test

# Linux X11 feature check (requires libxcb/libxkbcommon-x11)
cargo clippy --workspace --all-targets --features liteauth-app/x11 -- -D warnings
```

## High-Level Architecture

Stack: **100% Pure Rust Cargo Workspace — `liteauth-core` (headless security/OTP/vault/QR/Base64) + `liteauth-app` (`gpui 0.3` GPU-accelerated native desktop UI)**.

### Strict Security & Responsibility Boundary

- **Core Crate (`crates/liteauth-core/src/`)** owns all security-sensitive, cryptographic, and OS-data logic (zero GUI dependencies):
  - `otp/`: RFC 6238 (TOTP) / RFC 4226 (HOTP) generation, Base32 normalization/validation (min 16 Base32 chars / 80 bits for new accounts, illegal-char vs short-key errors), `otpauth://`, and Google Authenticator `otpauth-migration://` (Protobuf) parsing with 1-based item error reporting and optional skip-invalid mode.
  - `vault/`: Encrypted persistence, key derivation (Windows DPAPI or Linux `UnixKeyFileProtector` with `0700`/`0600` permission & symlink checks by default; Argon2id 64 MiB / 3 iterations when master password is enabled), AES-256-GCM encryption, atomic writes (`0600` on Unix), synced verified `.bak` healing with recovery notices, recoverable corrupted-vault state (`.liteauth` restore or archive-to-`.corrupted` & reset), portable mode path resolution (`portable.flag` or `data/`), secret-byte + OTP-type deduplication, and `.liteauth` encrypted backup export/import (unified 50,000-account / 64 MiB limit).
  - `qr/`: QR decoding (image file bytes, clipboard image, screen-region snip) and single-account `otpauth://` QR SVG & boolean module matrix generation.
  - `base64.rs` & `format.rs`: Offline Base64/Base64URL/Data URI decoding (1 MiB limit, newline flood collapse, exact offending-char index, Hex & JSON formatting) and OTP/title/error localization helpers.
  - `state.rs`: Thread-safe `AppState` coordinator with idle auto-lock enforcement, activity tracking, clipboard management, and raw-byte + Base64 APIs.
  - `system/`: DPI-aware window geometry & 4-edge taskbar/overflow popup placement (`window_geometry.rs`), non-sensitive atomic `prefs.json` persistence (`prefs.rs`), clipboard protection & auto-clear (Windows history/cloud exclusion & Linux `SetExtLinux::exclude_from_history` in `clipboard.rs`), and Windows `SetWindowDisplayAffinity` / workstation lock detection (`windows_security.rs`).
- **GPUI Desktop App (`crates/liteauth-app/src/`)** owns presentation, reactivity, and native shell integration:
  - `app_controller.rs`: Reactive `Entity<AppController>` wrapping `Arc<AppState>`, 1 Hz second-aligned OTP clock (paused when hidden/locked/on Base64 view), background idle & Windows workstation lock monitor, and cross-window `AppEvent` emitter.
  - `theme.rs` & `assets.rs`: Material Design 3 light/dark `ThemePalette` tokens and offline embedded SVG/PNG/ICO `AssetSource` (`include_bytes!`).
  - `ui/primitives/`: Pure-GPUI MD3 primitives — `TextInput` (`EntityInputHandler` with IME, CJK grapheme nav, password masking, and `zeroize` on sensitive fields), `CountdownTimer` canvas (clockwise pie wedge turning red at `<= 5s`), crisp `qr_render` matrix canvas, `Button`, `Checkbox`, `ChoiceBar`, `Modal`, and `SnackBar`.
  - `ui/views/`: `MainWindow` (`uniform_list` virtualized 2FA list, drag-and-drop reorder, TopBar switcher, FAB speed dial), `QuickPopupWindow` (borderless `344×410` tray popup), `Base64DecoderView`, `LockScreen`, `VaultRecoveryView`, `AddAccountModal`, `EditAccountModal`, `ConfirmDeleteDialog`, `SettingsModal`, and `ScreenSnipOverlay`.
  - `desktop/`: Native system tray (Windows `tray-icon`; Linux pure D-Bus `ksni`, zero GTK), `global-hotkey`, `auto-launch` (`--silent`, bypassed in portable mode), `rfd` async file dialogs (Win32 / Linux `xdg-portal`), and Win32 `HWND` display affinity / always-on-top / geometry ops (`window_ops.rs`).

### Vault & Security Invariants

- Local storage path: `%APPDATA%\LiteAuth\vault.dat` (Windows standard), `~/.config/LiteAuth/vault.dat` (Linux standard, with per-user device key at `~/.local/share/LiteAuth/.device.key`), or `<exe_dir>/data/vault.dat` (portable when `portable.flag` or `data/` exists beside the executable), containing a `schema_version` inside the encrypted payload for forward migrations.
- Non-sensitive desktop preferences (`main_window` geometry, `theme`, `close_to_tray`, `tray_swap_clicks`, `popup_sort_recent`) are stored separately in atomic `prefs.json` so window/tray settings remain available while locked — never place secrets or account metadata in `prefs.json`.
- **Zero plaintext on disk**: The entire vault (secrets, issuers, account names, notes, order, pin state, `last_used_at`, settings) is encrypted with AES-256-GCM.
- **Atomic writes**: Persist changes via temp file in the same directory -> `fsync` -> atomic replace, syncing a verified `.bak` rollback copy and surfacing a dismissible recovery banner if rolled back (or entering `VaultRecoveryView` if both files fail).
- **Memory hygiene**: Wipe secret buffers, sensitive `TextInput` contents, and pending screen-snip buffers with `zeroize` on drop/blur/lock; never emit secrets or OTP codes in logs, errors, or toasts.
- **Zero network calls**: Pure offline desktop client; all icons and assets are compiled into the binary.

### Explicit Non-Goals (`docs/PRD.md`)

Do not add cloud sync/accounts, password manager capabilities, browser extension autofill, or macOS/mobile targets.
