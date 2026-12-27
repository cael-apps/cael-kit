# CaelApps Localization Architecture Design

## 1. Intent & Why

Expand global appeal across all current (`CaelDIR`, `CaelJSON`, `CaelCSV`, `CaelMark`, `CaelBit`) and future Cael apps by establishing one standard, offline-first, zero-telemetry localization architecture in `cael-kit` and `.github`. Every app adopts `cael-kit` for shared localization, ships with a broad default set of languages and regional flavors, supports RTL layouts and CLDR plurals cleanly, and makes user/community drop-in locales effortless without compiling Rust.

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **One standard across all apps:** All five current apps (`CaelDIR`, `CaelJSON`, `CaelCSV`, `CaelMark`, `CaelBit`) and all future apps depend on `cael-kit` (`cael-core` / `cael-i18n`, with `cael-shell` remaining optional for Tauri v2 and standalone `tao`/`wry` shells).
- **47 default built-in locales:** 40 full base languages + 7 sparse regional delta flavors (explicitly excluding Russian `ru` and Hebrew `he`), validated first with a 5-locale seed (`en-US`, `en-GB`, `ar`, `uk`, `ja`) before expanding in Wave 5.
- **Easy user drop-in locales:** Users can add new languages or sparsely override existing ones via plain UTF-8 JSON files in their app `locales/` folder (or publisher-wide shared `locales/` folder), with Preferences actions (`Open Locales Folder…`, `Export English Template…`, `Export Current Locale…`, `Reload Locales`) and live language switching without restarting.
- **Full RTL & CLDR plural support:** First-class `dir="rtl"` chrome layout (validated with Arabic `ar` and Persian `fa`), CLDR cardinal plural rules (1- to 6-form languages), and locale-aware number/date/byte formatting.
- **Small binaries & minimal dependencies:** Build-time compression of embedded catalogs using `flate2` (pure-Rust `miniz_oxide`, already audited in `caelmark` and `caelbit-core`), zero third-party JS libraries, and lazy decompression of only the active locale + fallback chain.
- **Automated CI validation:** Shared `check_locales.py` + Rust tests catching broken JSON, placeholder mismatches, plural errors, orphan keys, and BiDi/security issues on every PR, with `--strict` completeness gating for releases/waves.

### Non-Goals
- Translating user document/data content (Markdown prose, JSON/CSV payloads, filenames, memory values).
- Online translation downloads, auto-fetching packs, or any network calls for localization.
- Complex grammatical gender/case engines (Fluent-style selectors); UI copy remains concise and direct per CaelApps's voice standard.
- Migrating `CaelBit` off Tauri v2 or rewriting `CaelMark`'s entire `tao`/`wry` shell into `cael-shell`.
- Localizing low-level Rust parser/engine technical details, `CaelBit`'s technical Log stream, `caelbit-mcp`, `caelbit-claude`, or internal panic/debug logs.

### Anti-Goals
- Never insert translated strings via `innerHTML` (drop-in files are untrusted input).
- Never allow symlink, UNC, NTFS-ADS, or device-path traversal or unbounded reads when loading/exporting drop-in locales.
- Never decompress or parse all 47 embedded locales at startup.
- Never break existing `config.toml` files (missing `language` defaults to `"system"`), WCAG 2.1 AA contrast/semantics, or deterministic CLI export output.

## 3. Constraints

- Pure Rust + vanilla JS/CSS (zero Node.js/Electron), Windows MSVC + Linux GTK/WebKitGTK, Forgejo Wine CI compatibility, Biome JS formatting/linting, zero PII, offline-first single portable binaries.
- `CaelJSON`, `CaelCSV`, `CaelDIR` already depend on `cael-kit` (`cael-core`, `cael-shell`, `cael-ui`). `CaelMark` and `CaelBit` share matching dependency versions with `cael-core` and will add `cael-core` / `cael-i18n` / `cael-ui` without pulling `cael-shell` into `CaelBit` or breaking `CaelMark`'s shell.

## 4. Approaches Considered

- **Approach A (Selected): JSON Catalogs + CLDR Plural Objects (`cael-i18n` in `cael-kit` + `cael-ui/assets/i18n.js`).** Uses `serde_json` (already in every app) + pure-Rust CLDR cardinal rules + `flate2` build-time compression for embedded catalogs, and native WebView `Intl.PluralRules` / `Intl.NumberFormat` / `Intl.DateTimeFormat` in JS. Zero third-party JS dependencies, tiny binary footprint, identical Rust & JS format, and plain JSON drop-ins users can edit directly (even in CaelJSON).
- **Approach B (Rejected): Mozilla Fluent (`.ftl`) + `fluent-bundle` + vendored JS Fluent runtime.** Stronger grammatical selectors, but adds ~10+ Rust crates, a vendored third-party JS runtime to audit/maintain, and steeper syntax for casual drop-in editors.
- **Approach C (Rejected): Rust-only HTML/IPC translation.** Avoids JS i18n code, but fights CaelApps's JS-heavy dynamic UI (`chrome.js`, `viewer.js`, `app.js`) and complicates live switching.

## 5. Architecture & Technical Design

### 5.1 `cael-kit` Workspace Layout

1. **New crate `crates/cael-i18n`** (dependencies: `serde`, `serde_json`, `flate2` with `default-features = false, features = ["rust_backend"]`):
   - **BCP 47 normalization & sanitization:** `sanitize_locale_tag` accepts ASCII alphanumeric + `-` (max 35 chars, canonical casing like `en-US`, `es-419`, `zh-CN`; rejects path separators, dots, control chars). `sanitize_config_language` allows `"system"` or a valid sanitized tag.
   - **Alias & fallback chain resolution:**
     - `no` -> `nb`
     - `zh-Hans`, `zh-SG`, bare `zh` -> `zh-CN`; `zh-Hant`, `zh-HK`, `zh-MO` -> `zh-TW`
     - `en-AU` -> `en-GB` -> `en-US`; `en-GB`, `en-CA` -> `en-US`
     - `es-MX`, `es-AR`, `es-CO`, and other Americas `es-*` -> `es-419` -> `es-ES` -> `en-US`; `es-419` -> `es-ES` -> `en-US`
     - `fr-CA` -> `fr-FR` -> `en-US`
     - `de-CH`, `de-AT` -> `de-DE` -> `en-US`
     - `pt-PT` -> `pt-BR` -> `en-US`
     - Any other `<lang>-<region>` -> `<lang>` -> canonical base -> `en-US`.
     - Fallback resolution enforces a visited-set check and a max depth of 8 hops so cyclic or over-deep drop-in `_meta.fallback` values terminate immediately and fall back to `en-US`.
   - **Pure-Rust CLDR cardinal plural classifier:** Covers all 40 base languages (1-form: `ja`/`ko`/`zh`/`id`/`vi`/`th`; 2-form variants: Germanic/Romance/Indic/Swahili/etc.; 3-form/4-form Slavic & Baltic: `uk`/`pl`/`cs`/`sk`/`hr`/`lt`/`ro`; 6-form: `ar`), falling back to `other`.
   - **Single-pass `O(N)` interpolation:** Replaces `{name}` placeholders in one linear scan (`{{` / `}}` emit literal braces); substituted values are never re-scanned.
   - **Compressed embedded blob reader:** Decompresses only the active locale and its fallback chain lazily on demand (with a strict decompressed size cap of 1 MiB per blob).
   - **Drop-in sanitization:** Strips dangerous BiDi override/isolate controls (`U+202A..=U+202E`, `U+2066..=U+2069`) while preserving natural RTL text and `LRM`/`RLM` (`U+200E`/`U+200F`); enforces caps of 5,000 keys, 128-char keys, 4,096-char values.

2. **`crates/cael-core` additions**:
   - `AppMeta::locales_dir(&self) -> PathBuf` (`%APPDATA%\Cael\Cael<Tool>\locales` / `~/.config/cael/cael<tool>/locales`).
   - `AppMeta::shared_locales_dir() -> PathBuf` (`%APPDATA%\Cael\locales` / `~/.config/cael/locales`).
   - `cael_core::i18n` (re-exporting `cael_i18n`):
     - **OS locale detection:** Windows `GetUserDefaultLocaleName` via `windows` (`Win32_Globalization` feature); Linux/Unix `LC_ALL` -> `LC_MESSAGES` -> `LANG` -> `LANGUAGE` (normalizing POSIX `xx_YY.UTF-8@mod` to BCP 47, ignoring `C`/`POSIX`).
     - **Safe drop-in loader:** Uses `cael_core::util` UNC/device/NTFS-ADS/symlink checks, 512 KiB file cap, max 64 `.json` files per directory; malformed files are skipped cleanly and recorded as non-fatal `load_warnings`.
     - **Embedded `common.*` catalogs:** `cael-core/build.rs` minifies and gzip-compresses `locales/*.json` into `OUT_DIR/builtin_locales.rs` (plus a tiny uncompressed metadata index of `(code, name, native_name, dir, fallback)` so listing all 47 locales in the Preferences dropdown requires zero decompression).
     - **Atomic template/current-locale export** via `cael_core::storage`, emitting one pretty-printed merged JSON file containing `_meta` + all `common.*` and `<app>.*` keys.

3. **`crates/cael-shell` additions**:
   - Localized `AppDialogSpec` builders (`notice_i18n`, `confirm_i18n`, `unsaved_changes_i18n`, `confirm_external_link_i18n` taking `&Localizer`) backed by `common.dialog.*` keys, keeping existing constructors working cleanly during migration.

4. **`crates/cael-ui` additions**:
   - New embedded asset `/cael/i18n.js` (`I18N_JS`), exposing `window.CaelI18n`:
     - `init(payload)`, `t(key, vars)`, `formatNumber(n, opts)`, `formatPercent(n, opts)`, `formatDate(d, opts)`, `formatBytes(n)`, `formatCurrency(amount, currencyCode, opts)`, `applyDom(root)`, `getLocale()`, `getDir()`, `onChange(cb)`.
     - Uses native `Intl.PluralRules`, `Intl.NumberFormat`, and `Intl.DateTimeFormat` bound to the active BCP 47 locale (replacing bare `toLocaleString()` and hardcoded `'en-US'`).
     - `formatCurrency(amount, currencyCode, opts)` is a 3-line future-proof wrapper around `Intl.NumberFormat(activeLocale, { style: "currency", currency: currencyCode })` requiring an explicit ISO 4217 currency code — never inferred from the UI language.
     - `applyDom(root)` updates `[data-i18n]`, `[data-i18n-aria-label]`, `[data-i18n-title]`, `[data-i18n-placeholder]` exclusively via safe DOM APIs (`textContent` / `setAttribute`, never `innerHTML`).
   - `render_html_root_attrs_with_locale(...)` (and updated callers) emits dynamic `lang="{bcp47}" dir="{ltr|rtl}"` (clamping `dir` strictly to `"ltr"` or `"rtl"`), while keeping existing `render_html_root_attrs(...)` intact for backward compatibility.
   - `chrome.js`: reads all shared UI strings (`common.*` for About, Preferences, Command Palette, App Dialogs, Status Bar, Menus, Update Checker) via `CaelI18n.t(...)` with English fallback; adds the standardized `buildLanguagePrefsCategory` helper for Preferences.
   - `base-tokens.css` & `chrome.css`: converts directional physical CSS properties to logical properties (`margin-inline-*`, `padding-inline-*`, `border-inline-*`, `inset-inline-*`, `text-align: start/end`), flips directional icons (chevrons/arrows) under `[dir="rtl"]`, and provides `.cael-ltr-isolate` (`direction: ltr; unicode-bidi: isolate;`) for paths, URLs, code, and version pills.

### 5.2 Catalog JSON Schema & Merge Precedence

```json
{
  "_meta": {
    "code": "en-GB",
    "name": "English (UK)",
    "nativeName": "English (UK)",
    "dir": "ltr",
    "fallback": "en-US"
  },
  "strings": {
    "common.menu.open": "Open…",
    "common.status.items": {
      "one": "{count} item",
      "other": "{count} items"
    }
  }
}
```

- **Namespaces:** `common.*` (owned by `cael-kit`) and `<app>.*` (`caeldir.*`, `caeljson.*`, `caelcsv.*`, `caelmark.*`, `caelbit.*`).
- **Lookup precedence (highest wins):**
  1. App user drop-in (`<app_locales_dir>/<tag>.json`)
  2. Publisher-wide shared user drop-in (`<shared_locales_dir>/<tag>.json`)
  3. Embedded app built-in catalog for `<tag>`
  4. Embedded `cael-kit` `common` built-in catalog for `<tag>`
  5. Repeat 1–4 down the BCP 47 fallback chain, terminating at `en-US`
  6. Raw key string (never empty or panicking).

### 5.3 Localization Scope, Formatting & RTL Content Boundaries

- **In scope (localized):** All GUI chrome, toolbars, menus, context menus, modals, Preferences, About dialog, dialog headlines/buttons, top-level error headlines, update-checker statuses, empty states, tooltips, screen-reader announcements (`#sr-announcer`), `aria-label`s, and CLI `--help`/usage text.
- **Out of scope (stays English):** Low-level Rust parser/engine technical diagnostics (placed in monospaced detail blocks per `brand-and-voice.md`), `CaelBit`'s technical Log tab stream, `caelbit-mcp` tool responses, `caelbit-claude` CLI output, and internal panic/debug logs.
- **Number, Decimal Mark, Thousand Separator & Currency Boundaries:**
  - **UI metrics & counts (localized via `Intl.NumberFormat(activeLocale)`):** word/row/node/match counts, file sizes, percentages, durations, RAM metrics, and `CaelCSV` column-profiler summary stats.
  - **Raw user data & technical literals (never reformatted by UI locale):** `CaelJSON` values (RFC 8259), `CaelCSV` raw cell text and exports, `CaelBit` hex addresses/byte dumps/editable scan inputs, `CaelMark` editor line-number gutters, code blocks, and version numbers (`v0.12.0`).
  - **Currency:** No built-in currency UI strings or settings; future apps pass explicit ISO 4217 codes to `CaelI18n.formatCurrency`.
- **RTL directionality:**
  - App chrome (`<html>`, toolbars, sidebars, menus, modals, Preferences, About, status bar, dialogs) flips to `dir="rtl"` for `ar` and `fa`.
  - Structured technical panes (`CaelJSON` tree & raw editor, `CaelCSV` data grid/columns, `CaelBit` hex dump/memory/scan tables, `CaelMark` raw editor, diff pane, and fenced code blocks) stay explicitly `dir="ltr"`.
  - `CaelMark`'s rendered Markdown preview applies `dir="auto"` per block so Arabic/Persian Markdown flows RTL while English Markdown remains LTR even inside an Arabic UI.
  - `CaelMark` GFM alerts (`Note`/`Tip`/`Important`/`Warning`/`Caution`) localize in the live viewer; standalone `--export-html` and `--export-pdf` remain deterministic English (`lang="en"`) by default.

### 5.4 User Drop-In & Live Switching Flow

- `AppConfig` gains `pub language: String` (default `"system"`).
- Boot payload includes `i18n: { config_language, active_locale, system_locale, dir, available_locales, strings, locales_dir_display, shared_locales_dir_display, load_warnings }`.
- **Preferences -> Language:**
  - Selector: `System Default (<Resolved Native Name>)` + all built-in and custom drop-in locales shown in native script (badged `(Custom)` or `(Modified)` when user-provided).
  - Actions: **Open Locales Folder…**, **Export English Template…**, **Export Current Locale…**, **Reload Locales**.
  - Inline non-fatal notice if any drop-in file was skipped due to invalid JSON/oversize/security checks.
- **IPC actions:** `set_language`, `reload_locales`, `open_locales_folder`, `export_locale_template { mode: "english" | "current" }`. Switching updates `<html lang dir>`, swaps `CaelI18n`, re-applies `data-i18n`, and re-renders dynamic chrome live with zero restart.

### 5.5 Default Locale Roster (47 Built-In Locales; Excluding `ru` & `he`)

- **Wave 1 Validation Seed (5):** `en-US` (base), `en-GB` (regional delta), `ar` (RTL + 6-form plural), `uk` (Slavic 4-form plural), `ja` (CJK + 1-form plural).
- **Full Wave 5 Pack (40 full base locales + 7 sparse regional deltas):**
  - **Americas / English / Western regional pairs:** `en-US` *(base)*, `en-GB` *(delta)*, `en-CA` *(delta)*, `en-AU` *(delta -> `en-GB`)*, `es-ES`, `es-419` *(delta)*, `fr-FR`, `fr-CA` *(delta)*, `de-DE`, `de-CH` *(delta)*, `pt-BR`, `pt-PT` *(delta)*, `ht` (Haitian Creole).
  - **Europe:** `uk`, `pl`, `nl`, `it`, `fi`, `sv`, `nb` *(alias `no`)*, `da`, `cs`, `tr`, `el`, `hu`, `ro`, `ca`, `sk`, `bg`, `hr`, `lt`, `et`.
  - **Middle East (RTL):** `ar` (Arabic), `fa` (Persian / Farsi).
  - **Africa:** `sw` (Swahili), `af` (Afrikaans), `am` (Amharic), `ha` (Hausa), `yo` (Yoruba).
  - **Asia:** `ja`, `ko`, `zh-CN` *(alias `zh-Hans`)*, `zh-TW` *(alias `zh-Hant`)*, `hi`, `id`, `vi`, `th`.

### 5.6 Org Standard, Glossary & CI Validation (`.github`)

- New guideline `.github/guidelines/localization.md` (linked from `guidelines/README.md`, `STANDARDS.md`, `brand-and-voice.md`, and `migration-checklist.md`).
- Shared **Do-Not-Translate Technical Glossary** in `localization.md` (app brand names `CaelMark`/`CaelJSON`/`CaelCSV`/`CaelDIR`/`CaelBit`/`CaelApps`, `MIT License`, `GitHub`, `JSON`, `JSONL`, `NDJSON`, `JSONPath`, `CSV`, `TSV`, `UTF-8`, `BOM`, `CRLF`, `LF`, `KaTeX`, `Mermaid`, `Mica`, `Rhai`, `Cheat Engine`, `MCP`, `CLI`, `URL`, `HTML`, `PDF`, `SVG`).
- Shared CI validator `templates/ci/check_locales.py`:
  - **Default PR mode (hard-fail):** invalid UTF-8/JSON, invalid `_meta`, placeholder mismatches (`{var}` sets differ from `en-US`), missing required CLDR plural categories for a pluralized key, orphan keys not present in `en-US`, forbidden BiDi override characters, disallowed HTML tags, oversize files. Missing keys in non-`en-US` catalogs emit warnings and fall back cleanly to `en-US`.
  - **`--strict` mode (Wave 5 & releases):** additionally fails if any of the 40 full base locales is missing any `en-US` key.

### 5.7 5-Wave Rollout

1. **Wave 1 — `cael-kit` (`v0.3.0`) & `.github` Standard:** Implement `cael-i18n`, `cael-core::i18n` (OS detection, safe drop-ins, `flate2` build-time embedding, atomic export), `cael-shell` localized dialogs, `cael-ui` `i18n.js` + `chrome.js` + RTL logical CSS + Preferences Language UI, `.github/guidelines/localization.md` + `check_locales.py`, and the 5-locale seed (`en-US`, `en-GB`, `ar`, `uk`, `ja`).
2. **Wave 2 — Pilot App (`CaelDIR`):** Upgrade `caeldir` to `cael-kit v0.3.0`, extract all strings to `locales/*.json` (5-locale seed), wire IPC/Preferences/RTL/number formatting, verify drop-ins & live switching end-to-end.
3. **Wave 3 — `cael-kit` Siblings (`CaelJSON` & `CaelCSV`):** Roll out the proven Wave 2 pattern to both apps.
4. **Wave 4 — Standalone Apps Adopt `cael-kit` (`CaelMark` & `CaelBit`):** Add `cael-core` / `cael-i18n` / `cael-ui` to both (keeping `CaelMark`'s custom `tao`/`wry` shell and `CaelBit`'s Tauri v2 runtime intact), wire `I18N_JS` (served via `/cael/i18n.js` in `CaelMark` and injected via Tauri `initialization_script` or asset bundle in `CaelBit`), extract strings, add Preferences/drop-ins/RTL (`dir="auto"` preview in `CaelMark`, `dir="ltr"` hex/scan tables in `CaelBit`).
5. **Wave 5 — Full 47-Locale Pack:** Author all 47 locale catalogs across `cael-kit` and all 5 apps using the shared do-not-translate glossary and pass `check_locales.py --strict` across every repo.

## 6. Left to the Builder

- Internal module layout inside `cael-i18n`, exact per-app key names under `<app>.*`, exact CSS rule-by-rule logical property conversion, unit/integration test decomposition, and `cael-kit` tag/release mechanics.

## 7. Design Calls Made

- **`cael-i18n` as its own crate inside `cael-kit`** (re-exported by `cael-core`): keeps pure catalog/plural/fallback logic reusable by any future CLI/TUI/native app without pulling in OS/filesystem dependencies.
- **`en-AU` falls back to `en-GB` -> `en-US`**: avoids duplicating Commonwealth spellings between UK and Australian English.
- **Drop-in safety caps:** 512 KiB per file, max 64 `.json` files per directory, max 5,000 keys, 128-char max key, 4,096-char max string value, max 1 MiB decompressed embedded blob, max 8 fallback hops, stripping BiDi override controls (`U+202A..=U+202E`, `U+2066..=U+2069`) while preserving normal RTL text and `LRM`/`RLM`.
- **Single merged file for user exports:** `Export Template` / `Export Current Locale` writes one JSON file containing both `common.*` and `<app>.*` so a user never has to hunt across two files to translate an app.
- **`CaelBit` JS delivery:** Inject `cael_ui::I18N_JS` via Tauri's `initialization_script` (or build-synced UI script) so `CaelBit` consumes the exact same `window.CaelI18n` runtime from `cael-kit` without duplicating code.
