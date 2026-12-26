# Changelog

All notable changes to `cael-kit` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.2] - 2026-12-25

### Added
- **`cael-core::updater` Throttling & In-Flight Guard:** Added a process-wide RAII in-flight guard and response cache (**5 min** for `up_to_date` / `update_available`, **60 s** for `error`) returning `retry_after_secs` so repeated clicks never hammer GitHub's Releases API.

### Changed
- **`cael-ui` About Modal:** Simplified the default license footer to just the linked **`MIT License`** (`https://opensource.org/license/mit`), removing the offline tagline. Added persistent frontend update-check state with a 30-second countdown cooldown across modal close/reopen.

## [0.2.1] - 2026-12-25

### Changed
- **`cael-ui` Standardized About Modal Footer:** Defaulted the About dialog license footer to `MIT License · Offline & zero telemetry.` with an inline link to the official OSI MIT License (`https://opensource.org/license/mit`), routed through the app's safe external-link confirmation handler. Hidden the separate `License` action button by default (opt-in via `showLicenseButton: true`).

## [0.2.0] - 2026-12-25

### Added
- **`cael-ui` Standardized Chrome Helpers:** Extracted CaelMark's canonical desktop chrome into `window.CaelUI`:
  - `ICONS`: Shared 16×16 `currentColor` SVGs (`back`, `fwd`, `reload`, `toc`, `code`, `sun`, `pin`, `search`, `folder`, `up`, `chevronRight`, `chevronDown`, `expandAll`, `collapseAll`, `filter`, `export`, `copy`).
  - `openMenuPopover`, `closeMenuPopover`, `getActivePopover`: Anchored `#popover-root` menu popovers with hover switching, Left/Right menu cycling, keyboard navigation (Arrow Up, Arrow Down, Home, End, and Esc), focus restore, and outside-click dismissal.
  - `renderStandardToolbar`: Left-anchored menu bar (`File`, optional `Edit`, `View`, `Commands`, `About`) + icon quick actions, and right-aligned app controls + optional zoom group (`− 100% +`) + theme cycle + Always-on-Top pushpin icon button.
  - `renderStandardStatusBar`: Two-zone `#status-bar` placing opt-in RAM metrics, encoding, line endings, and diagnostics on the left and primary counts/size on the right.
  - `spinIconButton`: Reduced-motion-safe spin helper for Reload / Rescan icon buttons.

## [0.1.0] - 2026-12-25

### Added
- **Initial Workspace Extraction:** Extracted and generalized shared infrastructure into three crates:
  - **`cael-core`:** Stack-agnostic foundation providing `AppMeta` runtime path derivation (`%APPDATA%\Cael\Cael<Tool>\` / `%LOCALAPPDATA%\Cael\Cael<Tool>\` on Windows; `~/.config/cael/cael<tool>/` / `~/.local/share/cael/cael<tool>/` on Linux), safe `storage` (atomic writes, `CRLF`/`LF` + UTF-8 BOM preservation, 128-bit content fingerprinting), `single_instance` IPC, 12 WCAG-verified built-in `themes` + user theme/CSS loading, debounced `watcher`, opt-in `updater`, on-demand `metrics`, per-user `windows_assoc` (`--register`/`--unregister`), and `util` helpers.
  - **`cael-shell`:** `tao`/`wry` desktop runtime providing zero-flash window creation, monitor-clamped geometry restore, Always-on-Top, DWM/GTK `appearance` sync, `webview` low-memory and ephemeral defaults, per-render `csp` nonce builder, debounced off-UI-thread `config_store` with synchronous exit flush, and `dialog` specifications with `(nav_version, tab_id)` continuation guards.
  - **`cael-ui`:** Zero-build embedded vanilla CSS/JS chrome assets (`base-tokens.css`, `chrome.css`, `chrome.js`) providing `#skip-link`, `#sr-announcer`, focus-trapped themed dialogs, Preferences and About modal shells, `Ctrl+K` Command Palette, roving-tabindex tab bar, and toast/shortcut helpers.
- **Automated Verification:** Added WCAG 2.1 AA contrast tests across all 12 built-in themes (`theme_contrast_test`), hostile-input tests (`hostile_input_tests`), Biome linting for `cael-ui` and theme CSS, and cross-platform Windows/Linux CI workflows.

### Security
- Pre-open validation blocks UNC shares, raw device paths, NTFS Alternate Data Stream colons, reserved Windows device names, and disallowed symlinks/reparse tags before filesystem canonicalization or open calls.
- Owner-only single-instance IPC restricts connections to the current user SID on Windows named pipes (`PIPE_REJECT_REMOTE_CLIENTS`) and EUID-verified `0600` Unix domain sockets on Linux.
- CSP builder generates fresh 128-bit nonces (`default-src 'none'`; no `'unsafe-inline'` scripts), validates origin inputs against directive injection, and escapes JSON embedded inside `<script>` elements.
- Unicode BiDi controls are stripped from error text, external URLs, and dialog specs; Linux `WEBKIT_DISABLE_COMPOSITING_MODE` is configured before thread creation and scrubbed from spawned child processes.
