# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project State & Source of Truth

LiteAuth is a lightweight, offline-only Windows 10/11 2FA desktop client modeled after Google Authenticator's UI and layout.

The repository is currently at the specification stage (`PRD.md` and `AGENTS.md` only — no application source code or package manifests have been scaffolded yet). Treat `PRD.md` as the product source of truth and `AGENTS.md` as the repository-level engineering spec.

## Planned Commands

Once the Tauri 2 (`pnpm` + Rust) project is scaffolded per `AGENTS.md`:

```bash
# Development & Windows release build
pnpm tauri dev
pnpm tauri build

# Frontend checks & tests
pnpm typecheck
pnpm lint
pnpm test
pnpm test <test-file-or-pattern>          # Run a single frontend test

# Rust checks & tests
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml <test_name>  # Run a single Rust test
```

## High-Level Architecture

Stack: **Tauri 2 (Rust backend + Windows WebView2) + React + TypeScript + Vite**.

### Strict Security & Responsibility Boundary

- **Rust Core (`src-tauri/src/`)** owns all security-sensitive and OS-level logic:
  - `otp/`: RFC 6238 (TOTP) / RFC 4226 (HOTP) generation and Base32, `otpauth://`, and Google Authenticator `otpauth-migration://` (Protobuf) parsing.
  - `vault/`: Encrypted persistence, key derivation (Windows DPAPI by default; Argon2id when master password is enabled), AES-256-GCM encryption, atomic writes, and `.liteauth` encrypted backup export/import.
  - `qr/`: QR decoding (image file, clipboard image, screen-region snip) and single-account `otpauth://` QR generation.
  - `commands/`: Typed Tauri IPC command handlers and input validation boundary.
  - `system/`: System tray, global hotkey, clipboard auto-clear (without overwriting newer user clipboard contents), and Windows `SetWindowDisplayAffinity` screen-capture protection.
- **Frontend UI (`src/`)** is strictly presentation and interaction state communicating only through typed Tauri IPC commands (`src/services/`):
  - Never read/write vault files directly or cache plaintext secrets in `localStorage` or long-lived frontend state.
  - Zero network calls or external CDNs — all fonts and icons must be bundled locally.

### Vault & Security Invariants

- Local storage path: `%APPDATA%\LiteAuth\vault.dat`, containing a `schema_version` inside the encrypted payload for forward migrations.
- **Zero plaintext on disk**: The entire vault (secrets, issuers, account names, notes, order, pin state) is encrypted with AES-256-GCM.
- **Atomic writes**: Persist changes via temp file in the same directory -> `fsync` -> atomic replace, retaining a verified `.bak` rollback copy.
- **Memory hygiene**: Wipe secret buffers with `zeroize` on drop/lock; never emit secrets or OTP codes in logs, errors, or toasts.
- **Verification focus**: OTP tests must pass official RFC 6238 / RFC 4226 test vectors; Vault tests must cover encrypt/decrypt roundtrips, wrong-password rejection, corrupted-file rollback, and schema migration.

### UI Design Invariants (Google Authenticator Parity)

- Default portrait window `380×640` (min `340×480`), supporting Always on Top and close-to-tray.
- Single-column vertical account list: `Issuer (Account Name)`, grouped `tabular-nums` OTP (`XXX XXX` for 6-digit, `XXXX XXXX` for 8-digit), right-side smooth circular countdown timer switching to warning red at `<= 5s` (or refresh button for HOTP), click card to copy unspaced digits with toast feedback, and a bottom-right Material Design 3 `+` FAB.
- Light/dark themes must use Material Design 3 CSS variables (`src/styles/`) — do not hardcode color values in components.
- Renaming/editing updates metadata only without affecting the underlying secret or OTP cycle.

### Explicit Non-Goals (`PRD.md`)

Do not add cloud sync/accounts, password manager capabilities, browser extension autofill, or non-Windows targets.
