# CaelKit (`cael-kit`)

**Shared Rust foundation, `tao`/`wry` desktop shell, and accessible vanilla UI chrome for CaelApps.**

`cael-kit` extracts the core offline-first, low-memory, and security-hardened infrastructure used across CaelApps into a four-crate Cargo workspace with zero Node.js or Electron runtime overhead.

---

## Crate Overview

| Crate | Purpose | Key Capabilities |
| --- | --- | --- |
| **`cael-i18n`** | Pure-Rust localization engine | BCP 47 tag canonicalization & fallback-chain resolution (`resolve_fallback_chain`), CLDR cardinal plural selection (`cldr_cardinal_category`), `O(N)` single-pass `{name}` interpolation, gzipped catalog decompression, and strict JSON catalog parsing/sanitization (`Localizer`) |
| **`cael-core`** | Stack-agnostic foundation (CLI, TUI, Tauri v2, `tao`/`wry`, native GUI) | Parameterized `AppMeta` runtime paths, atomic `storage` (`CRLF`/`LF` + UTF-8 BOM preservation, 128-bit content fingerprinting, pre-open path/symlink validation), owner-only `single_instance` IPC, 12 WCAG-verified built-in `themes` + hardened dual-dir drop-in theme loading/warnings/export, `fonts` (lazy OS font discovery, family sanitizer, hardened drop-in `fonts/` `UserFontStore`), `i18n` localization runtime (embedded `flate2`-compressed common pack, OS locale detection, safe drop-in loader, `I18nBootPayload`, atomic catalog export), debounced `watcher`, opt-in `updater`, on-demand `metrics`, per-user `windows_assoc`, and BiDi/escaping/safe-dir `util` helpers |
| **`cael-shell`** | `tao` + `wry` desktop runtime | Zero-flash window bootstrap, monitor-clamped geometry restore, Always-on-Top, DWM/GTK `appearance` sync, ephemeral/GPU-off `webview` defaults with `SetMemoryUsageTargetLevel(LOW)` (Windows) and pre-thread `WEBKIT_DISABLE_COMPOSITING_MODE` (Linux), fresh 128-bit per-render `csp` nonces, `protocol` helper (`/cael/*` & opaque `/cael/user-fonts/<id>` with `nosniff`/`no-store`), debounced off-UI-thread `config_store` with exit flush, and `(nav_version, tab_id)` `dialog` guards (including `*_i18n` localized builders) |
| **`cael-ui`** | Embedded zero-build vanilla JS/CSS assets (`biome`-linted) | Shared `base-tokens.css` (27-token contract, bundled Atkinson Hyperlegible Next & Mono `@font-face` declarations, `--ui-font`/`--body-font`/`--content-font`/`--code-font`, `:focus-visible`, `forced-colors`, `prefers-reduced-motion`, RTL logical CSS), standalone `fonts.css` & `fonts/*.woff2` (SIL OFL 1.1), `chrome.css` (logical layout + `[dir="rtl"]` icon mirroring), `chrome.js` (`#skip-link`, `#sr-announcer`, focus-trapped themed dialogs, Preferences modal with built-in Language, Font & Theme drop-in controls, locale-aware `Intl.Collator` ordering via `orderPrefsCategories`, `orderLocales`, and `orderThemes`, About modal with OFL attribution, `Ctrl+K` Command Palette, roving-tabindex tab bar, toast/shortcut helpers), and `/cael/i18n.js` (`I18N_JS` / `window.CaelI18n` runtime, DOM hydration, and `Intl` formatters) |

---

## Security Model

`cael-kit` treats opened files, paths, IPC messages, and rendered inputs as untrusted by default:

1. **Pre-Open Path & Symlink Validation:** UNC shares, raw device paths (`\\server\share\...`, `\\?\GLOBALROOT\...`, `\\.\...`), NTFS Alternate Data Stream colons, Windows reserved device names, and disallowed symlinks/reparse points are rejected **before** `std::fs::canonicalize()` or file open (`IO_REPARSE_TAG_WOF` and `IO_REPARSE_TAG_CLOUD*` allowlisted on Windows; `O_NOFOLLOW` enforced on Unix).
2. **Atomic File Writes:** `cael_core::storage` and `cael_shell::config_store` write via same-directory `create_new` temporary files (`0o600` on Unix), flush and `sync_all()`, re-verify the target before replace, clean up temp files on drop, and enforce explicit byte caps.
3. **Owner-Only Single-Instance IPC:** Windows named pipes enforce `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE`, current-user SID DACLs, server PID/SID checks, and 1 s overlapped read timeouts. Linux Unix domain sockets use `$XDG_RUNTIME_DIR` (or an owner-verified cache directory) with `0600` permissions.
4. **Strict Per-Render CSP:** `cael_shell::csp` generates a fresh 128-bit cryptographic nonce per render (`default-src 'none'`; no `'unsafe-inline'` or `'unsafe-eval'` in `script-src`), rejects malformed origin strings containing whitespace or `;`, and escapes JSON embedded inside `<script>` tags.
5. **Ephemeral, Low-Memory WebView Defaults:** WebView hardware acceleration defaults to off (`WebView2` vs `WebView2-gpu` separate User Data Folders on Windows; pre-thread `WEBKIT_DISABLE_COMPOSITING_MODE=1` scrubbed from child processes on Linux), and profiles default to ephemeral/incognito with stale profile cleanup.
6. **BiDi & State Continuation Guards:** Unicode bidirectional control characters are stripped from error messages, URLs, and dialogs, while `PendingDialogGuard` binds responses to `(nav_version, tab_id)` so stale replies cannot mutate active state.

---

## Usage & Tag Pinning

Downstream repositories **MUST** pin `cael-kit` by an immutable git tag (such as `v0.7.0`), never by relative `path = "..."` in tracked `Cargo.toml`:

```toml
[dependencies]
cael-core = { git = "https://github.com/cael-apps/cael-kit", tag = "v0.7.0" }
cael-i18n = { git = "https://github.com/cael-apps/cael-kit", tag = "v0.7.0" }
cael-shell = { git = "https://github.com/cael-apps/cael-kit", tag = "v0.7.0" }
cael-ui = { git = "https://github.com/cael-apps/cael-kit", tag = "v0.7.0" }
```

For simultaneous local development across repositories, use an untracked `.cargo/config.toml` `[patch]` override rather than modifying tracked `Cargo.toml` files:

```toml
# Untracked local override (.cargo/config.toml)
[patch."https://github.com/cael-apps/cael-kit"]
cael-core = { path = "../cael-kit/crates/cael-core" }
cael-i18n = { path = "../cael-kit/crates/cael-i18n" }
cael-shell = { path = "../cael-kit/crates/cael-shell" }
cael-ui = { path = "../cael-kit/crates/cael-ui" }
```

---

## Localization

`cael-core` embeds 66 shared `common.*` localization catalogs offline (59 full base locales + 7 sparse regional deltas, 3 RTL: `ar`, `fa`, `ur`; excluding `ru` and `he`). Non-English built-in catalogs were initially AI-translated and validated structurally; native-speaker corrections are welcome via GitHub issues, pull requests, or local drop-in overrides — see [`crates/cael-core/locales/README.md`](crates/cael-core/locales/README.md).

---

## Data Locations

Host applications parameterized via `cael_core::AppMeta` store configuration and cache files under the CaelApps publisher directory:

- **Windows:**
  - Config and `custom.css`: `%APPDATA%\Cael\Cael<Tool>\`
  - Drop-in themes (app / shared): `%APPDATA%\Cael\Cael<Tool>\themes\` and `%APPDATA%\Cael\themes\`
  - Drop-in fonts (app / shared): `%APPDATA%\Cael\Cael<Tool>\fonts\` and `%APPDATA%\Cael\fonts\`
  - Drop-in locales (app / shared): `%APPDATA%\Cael\Cael<Tool>\locales\` and `%APPDATA%\Cael\locales\`
  - WebView2 User Data Folders: `%LOCALAPPDATA%\Cael\Cael<Tool>\WebView2` (and `WebView2-gpu` when GPU acceleration is enabled)
- **Linux:**
  - Config and `custom.css`: `~/.config/cael/cael<tool>/`
  - Drop-in themes (app / shared): `~/.config/cael/cael<tool>/themes/` and `~/.config/cael/themes/`
  - Drop-in fonts (app / shared): `~/.config/cael/cael<tool>/fonts/` and `~/.config/cael/fonts/`
  - Drop-in locales (app / shared): `~/.config/cael/cael<tool>/locales/` and `~/.config/cael/locales/`
  - WebKitGTK data directory: `~/.local/share/cael/cael<tool>/WebKit`

---

## Building from Source

### Windows
**Requirements:** Windows 10/11 (`x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`), Rust toolchain (`rustfmt`, `clippy`), Visual Studio 2022 C++ Build Tools (`vcvars64.bat`), and optional standalone Biome CLI (`winget install biomejs.biome`).

```powershell
Set-Location C:\path\to\cael-kit
powershell -ExecutionPolicy Bypass -File scripts\setup-local.ps1
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
biome lint crates/cael-ui/assets/base-tokens.css crates/cael-ui/assets/fonts.css crates/cael-ui/assets/chrome.css crates/cael-ui/assets/chrome.js crates/cael-ui/assets/i18n.js crates/cael-core/themes
```

### Linux
**Requirements:** Stable Rust toolchain plus GTK 3, WebKitGTK 4.1, libsoup 3, pkg-config, and Fontconfig:

```bash
# Debian / Ubuntu
sudo apt update && sudo apt install -y libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev pkg-config fontconfig

cd /path/to/cael-kit
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
python3 -I scripts/ci/check_locales.py --self-test
python3 -I scripts/ci/check_locales.py --strict crates/cael-core/locales
```

### Keeping `target/` Tidy

Run `python scripts/tidy_builds.py` after the last commit of a ticket or task to keep only the newest 4 dev builds and incremental caches and the newest 1 release build per package (`--look` previews, `--test` runs the self-tests). Do not run it while a build is active on Linux.

---

## Privacy Policy

`cael-kit` performs no analytics, telemetry, crash reporting, or background/startup network requests.

- **User-initiated network requests only:** `cael_core::updater::check_for_updates` sends a single HTTPS request to the GitHub Releases API (`https://api.github.com/repos/<owner>/<repo>/releases/latest`) only when explicitly invoked by a host application in response to a user action.

---

## Code Signing Policy

Official `cael-kit` source releases and tags are maintained in [https://github.com/cael-apps/cael-kit](https://github.com/cael-apps/cael-kit) and verified in CI via GitHub Actions. Downstream CaelApps applications consuming tagged `cael-kit` releases build official release binaries exclusively via GitHub Actions with SLSA build-provenance attestations.

### Team Roles
- **Committers and Reviewers:** Repository administrators of `cael-apps/cael-kit` (`@vrabant`). All external pull requests are reviewed by a maintainer before merging.
- **Approvers:** Repository administrators of `cael-apps/cael-kit` (`@vrabant`), responsible for approving tagged releases.

All accounts with commit, review, or release-approval privileges enforce two-factor authentication (2FA).

---

## License

MIT License — see [LICENSE](LICENSE). Bundled Atkinson Hyperlegible fonts are licensed under SIL OFL 1.1 — see [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
