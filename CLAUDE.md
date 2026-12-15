# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project State & Source of Truth

LiteAuth is a lightweight, offline-only Windows 10/11 and Linux 2FA desktop client modeled after Google Authenticator's UI and layout, with a taskbar tray right-click quick-search popup, an offline Base64 decoder view, and portable mode.

Treat `docs/PRD.md` as the active product source of truth (`docs/archive/PRD_v0.md` is kept strictly as historical reference) and `AGENTS.md` as the repository-level engineering spec.

## Development & Verification Commands

```bash
# Development & release build (Windows: NSIS/MSI; Linux: DEB/RPM/AppImage via tauri.linux.conf.json)
pnpm tauri dev
pnpm tauri build

# Frontend checks, tests & production build
pnpm typecheck
pnpm lint
pnpm test
pnpm test <test-file-or-pattern>          # Run a single frontend test
pnpm build

# Rust checks & tests
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml <test_name>  # Run a single Rust test

# Linux desktop-runtime feature checks
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --features desktop-runtime -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --features desktop-runtime
```

## High-Level Architecture

Stack: **Tauri 2 (Rust backend + Windows WebView2 / Linux WebKitGTK) + React + TypeScript + Vite**.

### Strict Security & Responsibility Boundary

- **Rust Core (`src-tauri/src/`)** owns all security-sensitive and OS-level logic:
  - `otp/`: RFC 6238 (TOTP) / RFC 4226 (HOTP) generation, Base32 normalization/validation (min 16 Base32 chars / 80 bits for new accounts, illegal-char vs short-key errors), `otpauth://`, and Google Authenticator `otpauth-migration://` (Protobuf) parsing with 1-based item error reporting and optional skip-invalid mode.
  - `vault/`: Encrypted persistence, key derivation (Windows DPAPI or Linux `UnixKeyFileProtector` with `0700`/`0600` permission & symlink checks by default; Argon2id 64 MiB / 3 iterations when master password is enabled), AES-256-GCM encryption, atomic writes (`0600` on Unix), synced verified `.bak` healing with recovery notices, recoverable corrupted-vault state (`.liteauth` restore or archive-to-`.corrupted` & reset), portable mode path resolution (`portable.flag` or `data/`), secret-byte + OTP-type deduplication, and `.liteauth` encrypted backup export/import (unified 50,000-account / 64 MiB limit).
  - `qr/`: QR decoding (image file, clipboard image, screen-region snip) and single-account `otpauth://` QR generation.
  - `commands/`: Typed Tauri IPC command handlers (`AppState`, `tauri_commands.rs`), window-scoped authorization (`require_main_window`), plain-text clipboard read/write IPC, vault recovery/reset commands, window show/hide lifecycle events, and input validation boundary.
  - `system/`: System tray & quick-search popup (`tray.rs`), DPI-aware window geometry & 4-edge taskbar/overflow popup placement (`window_geometry.rs`), non-sensitive atomic `prefs.json` persistence (`prefs.rs`), clipboard protection & auto-clear (Windows history/cloud exclusion & Linux `SetExtLinux::exclude_from_history` in `clipboard.rs`), and Windows `SetWindowDisplayAffinity` / workstation lock detection (`windows_security.rs`).
- **Frontend UI (`src/`)** is strictly presentation and interaction state communicating only through typed Tauri IPC commands (`src/services/api.ts`):
  - Dual-window entry (`src/main.tsx`): `main` window (`App.tsx`, including the 2FA authenticator list, top-bar switcher to offline `Base64DecoderView.tsx`, and `VaultRecoveryView.tsx`) and borderless tray `quick-popup` window (`?view=quick-popup` -> `QuickPopup.tsx`).
  - Performance & accessibility hooks: `useVirtualList` (virtualized large account lists), `useOtpClock` (1 Hz aligned ticks paused when window is hidden), and `useFocusTrap` (modal keyboard focus trapping & trigger focus restoration).
  - Never read/write vault files directly or cache plaintext secrets in `localStorage` or long-lived frontend state.
  - Zero network calls or external CDNs — all fonts and icons must be bundled locally (strict CSP `connect-src 'none'`).

### Vault & Security Invariants

- Local storage path: `%APPDATA%\LiteAuth\vault.dat` (Windows standard), `~/.config/LiteAuth/vault.dat` (Linux standard, with per-user device key at `~/.local/share/LiteAuth/.device.key`), or `<exe_dir>/data/vault.dat` (portable when `portable.flag` or `data/` exists beside the executable), containing a `schema_version` inside the encrypted payload for forward migrations.
- Non-sensitive desktop preferences (`main_window` geometry, `theme`, `close_to_tray`, `tray_swap_clicks`, `popup_sort_recent`) are stored separately in atomic `prefs.json` so window/tray settings remain available while locked — never place secrets or account metadata in `prefs.json`.
- **Zero plaintext on disk**: The entire vault (secrets, issuers, account names, notes, order, pin state, `last_used_at`, settings) is encrypted with AES-256-GCM.
- **Atomic writes**: Persist changes via temp file in the same directory -> `fsync` -> atomic replace, syncing a verified `.bak` rollback copy and surfacing a dismissible recovery banner if rolled back (or entering `VaultRecoveryView` if both files fail).
- **Memory hygiene**: Wipe secret buffers (and pending screen-snip image buffers) with `zeroize` on drop/lock; never emit secrets or OTP codes in logs, errors, or toasts.
- **Verification focus**: OTP tests must pass official RFC 6238 / RFC 4226 test vectors; Vault tests must cover encrypt/decrypt roundtrips, wrong-password rejection, corrupted-file rollback and recovery, deduplication, portable path detection, and schema migration; System tests must cover DPI-aware geometry recovery and 4-edge taskbar popup positioning.

### UI Design Invariants (Google Authenticator Parity)

- Default portrait main window `380×640` (min `340×480`), supporting Always on Top, remembered position/size with off-screen recovery, `--silent` startup, and close-to-tray.
- Borderless tray quick-search popup `344×410` (`quick-popup`): right-click tray to open (swappable with left-click), instant search, keyboard copy & auto-hide, in-place HOTP refresh with 1s cooldown, and inline unlock while locked.
- Single-column vertical account list: `Issuer (Account Name)`, grouped `tabular-nums` OTP (`XXX XXX` for 6-digit, `XXXX XXXX` for 8-digit), right-side smooth circular countdown timer switching to warning red at `<= 5s` (or refresh button for HOTP), click card to copy unspaced digits with toast feedback, and a bottom-right Material Design 3 `+` FAB.
- Light/dark themes must use Material Design 3 CSS variables (`src/styles/`) — do not hardcode color values in components.
- Renaming/editing updates metadata only without affecting the underlying secret or OTP cycle.

### Explicit Non-Goals (`docs/PRD.md`)

Do not add cloud sync/accounts, password manager capabilities, browser extension autofill, or macOS/mobile targets.
