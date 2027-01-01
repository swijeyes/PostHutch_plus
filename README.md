# Posthutch+

**Posthutch+** is a desktop email client for regular computer users that eschews modern web-inspired user-interface designs. As such, it provides native desktop interfaces for multiple platforms: macOS, Windows and Linux.

![Posthutch+ UI Themes: Classic App, Modern Flat and Ultra Modern](docs/screenshots/ui-collage.png)

## Highlights

- **Three Distinct Interfaces:** Switch instantaneously between **Classic App** (featuring a floating Mailbox drawer), **Modern Flat** (featuring an high-contrast integrated sidebar with crisp toolbar buttons) and **Ultra Modern** (streamlined dark or light window with monochrome icons similar to other modern UI trends). Every theme supports both Light and Dark modes.
- **Memory-Safe Rust Core:** All protocol handling (IMAP, POP3, SMTP), MIME parsing, HTML sanitization, full-text search and local storage run in a shared Rust engine with `#![forbid(unsafe_code)]` across protocol and parser crates.
- **Offline-First & Fast:** Local SQLite storage with WAL mode, FTS5 full-text search and content-addressed message blobs keep reading, searching and triaging hundreds of thousands of messages instantaneous even without an internet connection.
- **Security by Default:**
  - TLS 1.2+ only via `rustls` and platform certificate verification, with no STARTTLS downgrade.
  - Per-account certificate fingerprint pinning for self-signed servers rather than a global bypass switch.
  - Credentials live in the OS keychain and zeroize in memory (`secrecy` / `zeroize`).
  - HTML email is sanitized before rendering, remote content is blocked by default, JavaScript is disabled in message views and external links prompt before opening.
- **Keyboard-Driven Workflow:** Full single-key message list navigation (`d`, `r`, `c`, `f`, `j`/`k`, `Tab`, `z`, `?`), undoable actions, customizable `keymap.toml` bindings and an optional Mark-then-expunge mode.
- **Rich Composing & Voice Notes:** Inline image and attachment handling, recipient autocomplete, undoable send hold delay and built-in Voice Notes recording on macOS.
- **Floating Vertical Menu Bar on Windows:** The portable Windows edition pairs a single self-contained `.exe` with a compact, draggable floating vertical menu bar and stores all per-user settings and mail in `%APPDATA%\Posthutch`.
- **Privacy-first:** Posthutch+ doesn't contain any telemetry or trackers and doesn't phone-home. It runs entirely locally, like how email apps used to be.

## Downloads (Version 1.0)

Prebuilt release packages are available on the GitHub Releases page:

| Platform | Package | Notes |
| --- | --- | --- |
| **macOS** (13.0+) | `Posthutch-1.0.dmg` | Drag `Posthutch.app` to `/Applications` |
| **Windows** (x64) | `Posthutch-v1-windows-x64-portable.exe` | Single portable executable; per-user settings and mail stored in `%APPDATA%\Posthutch` |
| **Linux** (x86_64) | `Posthutch-v1-x86_64.AppImage` | `chmod +x` and run directly |

Verify downloads with the accompanying `.sha256` checksum files.

## Automated GitHub Releases

Pushing a version tag (for example `git tag v1 && git push origin v1`) automatically triggers `.github/workflows/release.yml`, which builds and attaches:

- `Posthutch-<tag>-windows-x64-portable.exe` (+ `.sha256`)
- `Posthutch-<tag>-x86_64.AppImage` (+ `.sha256`)

to the GitHub Release for that tag.

## Building from Source

### Prerequisites

- Rust 1.88+ (`rustup`)
- **macOS / Linux desktop UI:** Qt 6 (Core, Gui, Widgets, Svg, WebEngineWidgets, PrintSupport) and CMake 3.22+
- **Windows portable UI:** Visual Studio Build Tools (MSVC) and WebView2 Runtime (built into Windows 10/11)

### Run Rust Core Checks & Tests

```bash
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

### Build macOS & Linux Desktop App (Qt 6)

```bash
cargo build -p posthutch-capi --release
cmake -S apps/qt -B apps/qt/build -DCMAKE_BUILD_TYPE=Release
cmake --build apps/qt/build --parallel
```

### Build Windows Portable Executable

```powershell
cargo build --manifest-path apps/windows/Cargo.toml --release
```

The resulting single executable is written to `apps/windows/target/release/Posthutch.exe`.

## Documentation

- [User Manual (PDF)](manual/Posthutch-User-Manual.pdf)

## Author & License

Created by **Sanjeeva Wijeyesakere**.

Posthutch+ is free software licensed under the **GNU Affero General Public License v3.0 or later (AGPL-3.0-or-later)**. See [LICENSE](LICENSE) for the full license text.
