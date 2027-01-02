# Changelog

All notable changes to `cael-kit` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.11.0] - 2027-01-01

### Added
- **Wave 1 Graduated Primitives (`0.11.0`):**
  - **`cael_core::chunked_reader` (always-on, zero new deps):** Extracted non-`mmap` shared file opening (`open_file_shared` with Windows `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` and Unix `O_NOFOLLOW`), offset reads (`read_at_offset`), `FileIdentity` header-prefix/inode rotation diffing (`sample_identity`, `inspect_path_identity`), and UTF-8-boundary-safe capped decoding (`decode_utf8_lossy_capped`).
  - **`cael_core::redactor` (feature `redactor`):** Extracted linear-time secret and optional PII redaction (`RedactOptions`, `RedactionResult`, `RedactionPreviewItem`, `redact_text`) masking PEM blocks, JWTs (`.` / `%2E`), Bearer/Basic/Cookie headers, AWS/API key prefixes, key/value secrets (including `%3D`/`%3A`), and opt-in emails/IPs.
  - **`cael_core::secrets` (feature `secrets`):** Extracted fail-closed OS keychain abstraction (`KeyStore`, `OsKeyringStore`), `XChaCha20-Poly1305` AEAD blob store (`EncryptedBlobStore` with 8-byte domain magic AAD binding, atomic write, and `0600` Unix perms), and auto-clearing clipboard helper (`ClipboardBackend`, `SecretClipboard` with Windows history/cloud exclusions, Wayland `--sensitive`, and constant-time SHA-256 ownership checks).
  - **`window.CaelUI.createVirtualGrid` (`cael-ui`):** Added constant-DOM virtualized data grid (`MAX_SPACER_HEIGHT = 8_000_000`, `requestAnimationFrame` scroll coalescing, `ResizeObserver`, sortable columns, keyboard navigation, ARIA grid roles, and RTL logical CSS styling using theme tokens only).

## [0.10.0] - 2026-12-29

### Added
- **Structured Toolbar Slots (`cael-ui`):** Added `standardActions` (`reload`, `sidebar`, `find`, enforced icon-only with canonical icons and auto `.tb-sep`) and `secondaryActions` (auto `.tb-sep`, icon-only by default unless `allowLabel: true`) to `CaelUI.renderStandardToolbar`, plus `activeMenuKind` / `onToggleMenu` / `onCloseMenu` hooks for apps managing custom popovers.
- **Toolbar Conformance Helper (`scripts/ci/cael_ui_conformance.py`):** Added `assert_standard_toolbar()` to verify left/right groups, `Commands` and `About`, icon-only standard actions in canonical order, secondary action divider placement, absent toolbar `#btn-save`, trailing `.zoom-group` → `#btn-theme` → `#btn-pin`, and `#btn-theme` centering and width stability across theme cycles.
- **Downstream Sync Dispatch (`.github/workflows/notify-downstream.yml`):** Added release-tag fan-out dispatching `cael-kit-release` to downstream CaelApps repositories when `CAEL_KIT_SYNC_TOKEN` is configured.

### Changed
- **Stable Theme & Zoom Controls (`cael-ui/assets/chrome.css`):** Standardized `#btn-theme` to `min-width: 84px; padding: 0 8px; justify-content: center;` and `#btn-zoom-reset` to `min-width: 44px; font-variant-numeric: tabular-nums; font-size: 12px;`.

## [0.9.0] - 2026-12-28

### Added
- **Standardized Light & Dark Accent Colors (`cael-core`, `cael-ui`):**
  - Added `ACCENT_VALUE_DEFAULT`, `ACCENT_PRESETS` (8 WCAG 2.1 AA–tuned presets: `blue`, `emerald`, `teal`, `amber`, `coral`, `rose`, `violet`, `slate`), `AccentPreset`, `ResolvedAccent`, `sanitize_accent_pref`, `relative_luminance`, `contrast_ratio`, `best_foreground_hex`, `resolve_accent_override`, `render_accent_override_css`, and `render_theme_style_payload` to `cael_core::themes`.
  - Added `ACCENT_PRESETS`, `normalizeAccentValue`, `resolveAccentHex`, `renderAccentOverrideCss`, `setAccentPreviewCss`, `clearAccentPreviewCss`, and `buildAccentPrefsSection` (supporting both live `onChange` and `controlled` draft modes with `getValues()`) to `window.CaelUI`, plus zero-hardcoded-hex `.accent-*` styles in `chrome.css` with High Contrast and Forced Colors support.
  - Added 18 `common.prefs.accent.*` keys across all 59 full base locales (with sparse regional deltas inheriting cleanly).

## [0.8.0] - 2026-12-28

### Changed
- **Standardized External Link Confirmation Dialog (Option A):** Updated `AppDialogSpec::confirm_external_link` / `confirm_external_link_i18n` (`cael-shell`) to present three consistent actions—**Open in Browser** (`open`, primary, default focus), **Copy Link** (`copy`, default), and **Cancel** (`cancel`, default)—across the exact BiDi-stripped destination URL.
- **Shared Clipboard Handling & About Hover Tooltips (`cael-ui`):** Added clipboard copy with `<textarea>` fallback and localized confirmation/error toast handling in `chrome.js`'s `closeAppDialog("copy")` path, and added `title` URL hover tooltips on `#btn-about-repo`, `#btn-about-license`, `#link-about-license`, `#link-about-ofl`, and `#btn-open-release`.
- **66-Locale Catalog Update (`cael-core`):** Updated `common.dialog.external_link_open` ("Open in Browser") and added `common.dialog.external_link_copy`, `common.dialog.external_link_copied`, and `common.dialog.external_link_copy_failed` across all 59 full locales plus sparse delta `pt-PT`.

## [0.7.0] - 2026-12-27

### Added
- **66-Locale Baseline (`crates/cael-core/locales`):** Expanded embedded `common.*` catalogs from 47 → **66 locales** (**59 full base catalogs + 7 sparse regional deltas**, **3 RTL**: `ar`, `fa`, `ur`; `ru` and `he` remain excluded) by adding `bn`, `ur` (RTL), `fil`, `ms`, `ta`, `te`, `mr`, `gu`, `pa`, `sr` (Cyrillic), `sl`, `lv`, `sq`, `ka`, `az`, `kk`, `is`, `eu`, and `gl`.
- **Filipino & Tagalog Alias (`cael-i18n`):** Added `tl`/`tl-PH` → `fil` canonical alias and exact CLDR cardinal plural rule for `fil`/`tl`, plus `is` (`i % 10 == 1 && i % 100 != 11`) and `pa` (`0..1` → `one`).

### Fixed
- **CLDR Plural Alignment (`cael-i18n`):** Aligned `ka`, `az`, and `kk` to `one`/`other` (matching ICU `Intl.PluralRules`).
- **Drop-In Directory Cap (`cael-core::i18n`):** Raised `MAX_DROPIN_FILES` from `64` → `128` to support the 66-locale baseline and user drop-in catalogs.
- **Forgejo CI Wine & Playwright Guards (`.forgejo/workflows/ci.yml`):** Skipped `hostile_user_font_store_blocks_unc_ads_symlinks_and_bidi_warnings` under Wine (passes on real Windows GitHub CI) and hardened Playwright Chromium / `rustup` install guards with `set -euo pipefail`.

### Changed
- **UI Conformance & Validator Scripts (`scripts/ci/`):** Synced `check_locales.py` (`MAX_DIR_FILES = 128`) and `cael_ui_conformance.py` (`CANONICAL_66_LOCALES`, `assert_66_locale_selector`, `ur` RTL, `sl`/`sr`/`lv`/`ms` plural checks).

## [0.6.2] - 2026-12-27

### Fixed
- **Preferences Language Selector Sorting (`cael-ui/assets/chrome.js`):** Sorted `#pref-language-select` options alphabetically after `System default` by displayed label using `Intl.Collator(activeLocale, { sensitivity: "base", numeric: true })` (tie-breaking on BCP 47 tag), and exported `orderPrefsCategories` and `orderLocales` on `window.CaelUI`.

### Changed
- **UI Conformance Suite (`scripts/ci/cael_ui_conformance.py`, `ui-test/run_ui_test.py`):** Updated `assert_47_locale_selector` to verify locale-aware alphabetical ordering of the 47 language options, and asserted language option ordering across `ar`, `fa`, `fr-FR`, `de-DE`, and `ja` live switches.

## [0.6.1] - 2026-12-27

### Added
- **Shared Playwright UI Conformance Suite (`scripts/ci/cael_ui_conformance.py`, `ui-test/`):**
  - Added reusable stdlib-first conformance module (`LocalAssetServer`, `UiConformanceSession`, locale chain merging, raw-key leak and BiDi detectors, and shared assertions for 47 locales, RTL/LTR isolation, CLDR plurals, 12 themes, Atkinson/drop-in fonts, focus traps, `forced-colors`, and `prefers-reduced-motion`).
  - Added Tier 1 fixture shell (`ui-test/fixture.{html,js}`) and runner (`ui-test/run_ui_test.py`) wired into Forgejo CI as a deduplicated `ui` job with failure screenshot uploads.

### Fixed
- **Modal Focus Trap (`cael-ui/assets/chrome.js`):** Excluded elements with `tabIndex < 0` (such as Command Palette `role="option"` buttons with `tabindex="-1"`) from `getFocusableElements()` so `Tab` and `Shift+Tab` stay trapped inside `#palette-modal` and other modals instead of escaping to browser chrome.

## [0.6.0] - 2026-12-27

### Added
- **Hardened Dual-Dir Drop-In Themes (`cael-core::themes` & `AppMeta`):**
  - Added `AppMeta::themes_dir_with_base`, `shared_themes_dir`, and `shared_themes_dir_with_base` (`%APPDATA%\Cael\themes\` / `~/.config/cael/themes/`), matching `locales/` and `fonts/`.
  - Added `ThemeWarning`, `ThemeCatalog`, `load_themes`, `load_themes_with_dirs`, `resolve_theme_css_with_dirs`, `valid_theme_slug`, and `sanitize_theme_display_name` with app-over-shared-over-builtin precedence.
  - Hardened directory/file scanning and `load_custom_css_from` with pre-open UNC/device/NTFS-ADS/symlink/reparse validation, `open_verified_local_file`, UTF-8 checks, `2 MiB` / `32 per dir` / `64 total` / `256 scanned` / `32 warnings` caps, OS junk + `README.md` ignore list, and basename-only BiDi-stripped warnings.
  - Added `format_exported_theme_css`, `build_export_theme_css`, and `write_exported_theme_atomic` helpers.
- **Shared Theme Drop-In Preferences UI (`cael-ui`):** Added `window.CaelUI.renderThemeWarnings` and `window.CaelUI.buildThemeActionsSection` (`#btn-themes-open-folder`, optional `#btn-themes-open-custom-css`, `#btn-themes-export`, `#btn-themes-reload`, `#pref-themes-status`, `#pref-themes-warnings`).
- **Theme Drop-In Localization Keys (`cael-core/locales`):** Added 8 `common.prefs.theme.*` keys across all 40 full base locales (plus `en-GB`/`en-CA` spelling deltas).

## [0.5.0] - 2026-12-27

### Added
- **Shared Font System (`cael-core::fonts`):**
  - Lifted lazy OS font enumeration (DirectWrite `IDWriteFactory` + `IsMonospacedFont()` on Windows; `fc-list` parsing with `scrub_child_env` on Linux) into `cael_core::fonts::list_system_fonts`.
  - Added hardened portable drop-in `fonts/` loader (`UserFontStore`) supporting shared (`%APPDATA%\Cael\fonts\` / `~/.config/cael/fonts/`) and app-specific (`%APPDATA%\Cael\Cael<Tool>\fonts\` / `~/.config/cael/cael<tool>/fonts/`, overriding shared) folders with generation-versioned opaque IDs (`/cael/user-fonts/<id>`), strict `.woff2`/`.ttf`/`.otf` allowlist, container magic-byte verification, resource caps (`8 MiB`/file, `32`/dir, `64` total, `64 MiB` total), and basename-only BiDi-stripped warnings.
  - Added `sanitize_font_family`, `sanitize_font_pref`, `is_valid_user_font_id`, `detect_font_format`, `infer_face_metadata`, and `AppMeta::fonts_dir*` / `shared_fonts_dir*`.
- **Shared Safe Directory Helpers (`cael-core::util`):** Added `ensure_safe_dir_with_base`, `ensure_safe_dir` (3-level app-owned tail), and `ensure_safe_shared_dir` (2-level publisher-owned tail) with pre/post `create_dir_all` symlink/reparse checks and non-leaking errors.
- **Bundled Atkinson Hyperlegible Fonts (`cael-ui`):**
  - Embedded official **Atkinson Hyperlegible Next** and **Atkinson Hyperlegible Mono** variable `.woff2` fonts (upright + italic, weights `200 800`, SIL OFL 1.1) plus `fonts/OFL.txt` and standalone `/cael/fonts.css`.
  - Updated `base-tokens.css` with `@font-face` declarations and `--ui-font`, `--body-font`, `--content-font`, and `--code-font` stacks keeping native OS fallbacks for non-Latin scripts.
  - Added `window.CaelUI` helpers: `FONT_STACKS`, `sanitizeFontFamily`, `resolveFontStack`, `applyFontPreferences` (using `removeProperty` for `"default"` so `custom.css` overrides win without `!important`), `syncUserFontFaces`, and `buildFontPrefsSection`.
  - Updated default About modal credits to include linked `SIL OFL 1.1` attribution for Atkinson Hyperlegible fonts.
- **Shared Custom-Protocol Asset Helper (`cael-shell::protocol`):** Added `resolve_cael_asset` (serving `/cael/*` embedded assets and opaque `/cael/user-fonts/<id>` drop-ins) and `build_asset_response` (`X-Content-Type-Options: nosniff`, `Cache-Control: no-store`).
- **Font Localization Keys (`cael-core/locales`):** Added 20 `common.prefs.font.*` and `common.about.fonts_credit` keys across all 40 full base locales (7 sparse regional deltas inherit cleanly).
- **Third-Party Notices:** Added `THIRD_PARTY_LICENSES.md` documenting bundled Atkinson Hyperlegible fonts and workspace Rust crates.

## [0.4.0] - 2026-12-27

### Added
- **47-Locale Full Common Pack (`cael-core`):** Expanded `crates/cael-core/locales/` from the 5-locale seed to the full **47-locale** default roster (**40 full base locales + 7 sparse regional deltas**: `en-GB`, `en-CA`, `en-AU`, `es-419`, `fr-CA`, `de-CH`, `pt-PT`; explicitly excluding `ru` and `he`), covering Americas, Europe, Middle East (`ar`, `fa` RTL), Africa (`sw`, `af`, `am`, `ha`, `yo`), and Asia (`ja`, `ko`, `zh-CN`, `zh-TW`, `hi`, `id`, `vi`, `th`).
- **Expanded Locale Coverage Tests (`cael-core::i18n`):** Verified all 47 embedded catalogs decompress cleanly, contain zero `<`/`>` or BiDi override/isolate controls, satisfy strict non-duplicating sparse-delta inheritance, keep `de-CH` free of `ß`, verify `fa` RTL and multi-hop fallbacks, and produce distinct 3-form (`hr`/`ro`) and 4-form (`pl`/`cs`/`sk`/`lt`) plural outputs.

### Fixed
- **Regional Fallback Resolution (`cael-i18n`):** Mapped `it-CH`/`it-IT` → `it` and `nl-BE`/`nl-NL` → `nl` in `resolve_fallback_chain` so Swiss Italian and Belgian Dutch resolve cleanly to the built-in `it` and `nl` catalogs.

## [0.3.3] - 2026-12-27

### Added
- **Preferences → Language Globe Icon (`cael-ui`):** Added `ICONS.globe` to `chrome.js`, wired `icon: "globe"` on `buildLanguagePrefsCategory`, allowlisted `c.icon` against `ICONS` inside `renderPrefsModal`, and added `.prefs-nav-icon` / `.prefs-nav-label` styling in `chrome.css` so users can recognize the Language tab regardless of the active UI language.

## [0.3.2] - 2026-12-27

### Added
- **Functional Theme Name Localization (`cael-core` / `cael-ui`):** Added `common.theme.default` and `common.theme.high_contrast` across `en-US`, `ar`, `uk`, and `ja` (`en-GB` inherits `en-US`), keeping named palette themes and user custom `.css` themes verbatim.
- **Shared Theme Helpers (`cael-ui`):** Exported `CaelUI.themeDisplayName(theme)` and `CaelUI.orderThemes(themes)` to localize built-in functional theme names (preserving `is_user` overrides), pin `default` first, and sort remaining built-in/custom themes via `Intl.Collator`.

## [0.3.1] - 2026-12-27

### Added
- **Shared Toolbar, Menu, & Tab Bar Localization (`cael-core` / `cael-ui`):** Added 25 `common.toolbar.*`, `common.menu.fallback_aria`, and `common.tabs.*` keys across `en-US`, `ar`, `uk`, and `ja`, and wired `renderStandardToolbar`, `openMenuPopover`, and `renderTabBar` in `chrome.js` to `tr(...)`.

### Changed
- **Alphabetical Preferences Category Ordering:** `orderPrefsCategories` in `chrome.js` now sorts sidebar tabs alphabetically by their localized display label using `Intl.Collator(activeLocale, { sensitivity: "base", numeric: true })`.
- **Auto-Formatted Plural `{count}`:** `window.CaelI18n.t(key, vars)` now formats numeric `{count}` with `Intl.NumberFormat(activeLocale)` after CLDR plural category selection (without mutating `vars`).
- **Live Preferences Refresh:** `openPrefsModal` accepts `opts.preserveFocus` to keep keyboard focus on `#pref-language-select` during live language changes.
- **Language Description Copy:** Updated `common.prefs.language.description` across all 5 seed locales to reflect that changes apply immediately.

### Fixed
- **RTL Popovers & Status Bar Metrics:** `openMenuPopover` aligns popovers from `rect.right` and mirrors `ArrowLeft`/`ArrowRight` menu cycling under `dir="rtl"`. Added `direction: ltr; unicode-bidi: isolate;` to `.sb-metrics` and `.cael-ltr-isolate` on `#btn-zoom-reset`.

## [0.3.0] - 2026-12-26

### Added
- **`cael-i18n` Pure-Rust Localization Engine:** Added the `cael-i18n` workspace crate providing BCP 47 tag canonicalization and fallback-chain resolution (`resolve_fallback_chain`), CLDR cardinal plural selection (`cldr_cardinal_category`), `O(N)` single-pass `{name}` placeholder interpolation (`interpolate`), gzipped catalog decompression (`decompress_catalog_gzip`), and strict JSON catalog parsing/sanitization (`parse_and_sanitize_catalog`, `Localizer`).
- **`cael-core::i18n` & Embedded 5-Locale Seed:** Added `cael-core/locales/` embedding `flate2`-compressed common UI catalogs for `en-US`, `en-GB`, `ar`, `ja`, and `uk` via `build.rs`, along with OS locale detection (`detect_system_locale`, `parse_posix_locale`), safe drop-in directory loading (`load_dropin_dir`, bounded to 64 files and 512 KiB per file), `build_localizer`, `build_boot_payload` (`I18nBootPayload`), and atomic locale template/override export (`export_merged_locale_json`, `write_exported_locale_atomic`).
- **`cael-shell::dialog` Localized Dialog Builders:** Added `AppDialogSpec::notice_i18n`, `confirm_i18n`, `unsaved_changes_i18n`, and `confirm_external_link_i18n` builders using `Localizer` common dialog labels.
- **`cael-ui` Frontend Localization, RTL CSS, & Language Preferences:**
  - Added embedded `/cael/i18n.js` (`I18N_JS` / `window.CaelI18n`) with `init`, `t`, `applyDom` (`data-i18n`, `data-i18n-aria-label`, `data-i18n-title`, `data-i18n-placeholder`), `Intl`-backed `formatNumber`/`formatPercent`/`formatDate`/`formatCurrency`, `formatBytes`, `getLocale`/`getDir`, and `onChange` notifications.
  - Updated `base-tokens.css` and `chrome.css` with CSS logical properties (`inset-inline-*`, `margin-inline-*`, `padding-inline-*`, `border-inline-*`) and `[dir="rtl"]` icon mirroring support.
  - Added `buildLanguagePrefsCategory` to `chrome.js` (`openPrefsModal`) with System Default / locale picker, Custom/Modified badges, Open Locales Folder, Export Template, Export Current, Reload Locales, and load warning display.
- **Locale Catalog CI Validation:** Added `scripts/ci/check_locales.py` and wired `--self-test` plus `--strict crates/cael-core/locales` and `crates/cael-ui/assets/i18n.js` Biome linting into GitHub Actions and Forgejo CI workflows.

### Security
- **`cael-i18n` & `cael-core::i18n`:** Enforced catalog caps (`MAX_CATALOG_KEYS` = 5,000, `MAX_KEY_LEN` = 128, `MAX_VALUE_LEN` = 4,096, `MAX_FALLBACK_HOPS` = 8, `MAX_DROPIN_BYTES` = 512 KiB, `MAX_DROPIN_FILES` = 64), `strip_unsafe_bidi_controls` (`U+202A..=U+202E`, `U+2066..=U+2069`), `dir_explicit` direction preservation across drop-in overrides, `open_verified_local_file` pre-open symlink/UNC/NTFS ADS checks, and `flate2` decompression bounded to `MAX_DECOMPRESSED_BYTES` (1 MiB).
- **`cael-ui` (`/cael/i18n.js`):** Enforced `FORBIDDEN_KEYS` prototype-pollution guards (`__proto__`, `constructor`, `prototype`) and DOM updates strictly via `textContent` and `setAttribute` in `applyDom`.
- **CI (`scripts/ci/check_locales.py`):** Enforced duplicate-key rejection, disallowed HTML-tag rejection, BiDi override/isolate rejection, and CLDR plural / placeholder parity checks.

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
