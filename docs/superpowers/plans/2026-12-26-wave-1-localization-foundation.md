# Wave 1: CaelApps Localization Foundation (`cael-kit` + `.github`) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the shared localization engine (`cael-i18n`), OS detection / safe drop-in loader / `flate2`-compressed `common.*` catalog embedding (`cael-core::i18n`), localized dialog builders (`cael-shell`), JS runtime / RTL chrome / Language Preferences UI (`cael-ui`), 5-locale validation seed (`en-US`, `en-GB`, `ar`, `uk`, `ja`), and org standard + CI validator (`.github`) ready for `cael-kit v0.3.0`.

**Architecture:** Pure-Rust `cael-i18n` in `cael-kit` handles BCP 47 normalization, fallback chains, CLDR cardinal plural selection, single-pass `{var}` interpolation, BiDi control sanitization, and `flate2` lazy decompression. `cael-core::i18n` adds OS locale detection, safe drop-in loading, build-time minified+gzipped `common.*` embedding, and atomic merged export. `cael-ui` provides `/cael/i18n.js` (`window.CaelI18n`), localized `chrome.js` + `buildLanguagePrefsCategory`, and logical-CSS RTL support. `.github` establishes the normative guideline and Python CI validator.

**Tech Stack:** Rust 2021 (`serde`, `serde_json`, `flate2` with `rust_backend`, `windows` with `Win32_Globalization`), vanilla JS (`Intl.PluralRules`, `Intl.NumberFormat`, `Intl.DateTimeFormat`), vanilla CSS (logical properties), standalone Biome 2.6.10, Python 3 (`check_locales.py`).

**Spec:** `docs/superpowers/specs/2026-12-26-localization-design.md`

## Global Constraints

- Zero Node.js/Electron runtime and zero third-party JS dependencies.
- Only `flate2` (`version = "1"`, `default-features = false`, `features = ["rust_backend"]`) added to `cael-kit` (pure-Rust `miniz_oxide`, zero C deps, matches `caelmark`/`caelbit-core`).
- Windows MSVC (`vcvars64.bat`) + Linux GTK/WebKitGTK + Wine (`x86_64-pc-windows-gnu`) compatibility.
- Drop-in caps: max 512 KiB per file, max 64 `.json` files per dir, max 5,000 keys, max 128-char key, max 4,096-char string value, max 1 MiB decompressed embedded blob, max 8 fallback hops.
- Never inject translated strings via `innerHTML`; strip BiDi override/isolate controls (`U+202A..=U+202E`, `U+2066..=U+2069`) from drop-in values while preserving RTL script + `LRM`/`RLM` (`U+200E`/`U+200F`).
- Zero PII, zero network calls, zero breaking changes to existing `cael-kit` callers (`render_html_root_attrs` and existing `AppDialogSpec` methods remain compatible).
- Wave 1 ships the 5-locale validation seed: `en-US`, `en-GB`, `ar`, `uk`, `ja` (Russian `ru` and Hebrew `he` are explicitly excluded from the default roster).
- Formatting boundary: `formatNumber`, `formatPercent`, `formatDate`, `formatBytes`, and `formatCurrency(amount, currencyCode, opts)` (explicit ISO 4217 code required) delegate to `Intl` with active BCP 47 locale; raw user data and technical literals are never reformatted.

## Review Focus

1. Cyclic or over-deep `_meta.fallback` chains in drop-in JSONs (`a -> b -> a`, or >8 hops) must terminate immediately without hanging and fall back to `en-US` -> pinned in Task 1.
2. Hostile drop-ins (symlinks/UNC targets, >512 KiB files, invalid JSON/UTF-8, >5,000 keys, recursive placeholder payloads `{a}` expanding to `{b}`, RLO `\u{202E}` spoofing alongside valid Arabic + `\u{200F}`) must be rejected/sanitized safely into `load_warnings` without breaking other locales -> pinned in Tasks 1 & 2.
3. Corrupt or bomb gzip streams in embedded blobs must fail cleanly at the 1 MiB decompressed cap without OOM -> pinned in Task 1.
4. CLDR plural edge cases across Arabic (`0, 1, 2, 3, 10, 11, 99, 100, 102, 103, 111`) and Ukrainian (`0, 1, 2, 4, 5, 11, 14, 21, 22, 25, 1.5`) plus missing plural branches falling back to `other` -> pinned in Task 1.
5. XSS payloads (`<img src=x onerror=alert(1)>`, `</script>`) inside drop-in translations and hostile `lang`/`dir` values must render inertly via `textContent`/`escapeHtml`/`safe_json_for_script_tag` with `dir` strictly clamped to `"ltr" | "rtl"` -> pinned in Task 5.

## File Structure

| Repo / File | Action | Responsibility |
| --- | --- | --- |
| `cael-kit/Cargo.toml` | Modify | Add `crates/cael-i18n` workspace member, `flate2` workspace dep, bump version to `0.3.0` (Task 7). |
| `cael-kit/crates/cael-i18n/Cargo.toml` | Create | Pure-Rust crate deps (`serde`, `serde_json`, `flate2`). |
| `cael-kit/crates/cael-i18n/src/{lib,tag,plural,catalog,format}.rs` | Create | BCP 47 normalization/fallback, CLDR cardinal rules, catalog schema/sanitization/gzip reader, single-pass interpolation, `Localizer`. |
| `cael-kit/crates/cael-core/Cargo.toml` | Modify | Add `cael-i18n` dep and Windows `Win32_Globalization` feature. |
| `cael-kit/crates/cael-core/src/app_meta.rs` | Modify | Add `AppMeta::locales_dir` and `AppMeta::shared_locales_dir`. |
| `cael-kit/crates/cael-core/src/i18n.rs` | Create | Re-export `cael_i18n`, OS detection, safe drop-in loader, `build_localizer`, `build_boot_payload`, atomic merged export, `BUILTIN_COMMON_LOCALES` inclusion. |
| `cael-kit/crates/cael-core/src/lib.rs` | Modify | Export `pub mod i18n;`. |
| `cael-kit/crates/cael-core/build.rs` | Modify | Minify & gzip-compress `locales/*.json` into `OUT_DIR/builtin_locales.rs` with uncompressed metadata index. |
| `cael-kit/crates/cael-core/locales/{en-US,en-GB,ar,uk,ja}.json` | Create | 5-locale `common.*` validation seed catalogs. |
| `cael-kit/crates/cael-shell/src/dialog.rs` | Modify | Add `notice_i18n`, `confirm_i18n`, `unsaved_changes_i18n`, `confirm_external_link_i18n`. |
| `cael-kit/crates/cael-ui/src/lib.rs` | Modify | Add `I18N_JS`, `/cael/i18n.js`, `render_html_root_attrs_with_locale`, `render_shared_overlays_html_i18n`. |
| `cael-kit/crates/cael-ui/assets/i18n.js` | Create | `window.CaelI18n` runtime (`init`, `t`, `formatNumber`, `formatPercent`, `formatDate`, `formatBytes`, `formatCurrency`, `applyDom`, `getLocale`, `getDir`, `onChange`). |
| `cael-kit/crates/cael-ui/assets/chrome.js` | Modify | Read `common.*` via `CaelI18n.t` with English fallbacks; add `buildLanguagePrefsCategory`. |
| `cael-kit/crates/cael-ui/assets/{base-tokens,chrome}.css` | Modify | Convert 12 directional properties to logical properties, `[dir="rtl"]` icon mirroring, `.cael-ltr-isolate`. |
| `cael-kit/crates/cael-shell/tests/acceptance_integration.rs` | Modify | Acceptance tests for `/cael/i18n.js`, `dir` clamping, XSS neutralization, and localized dialogs. |
| `.github/guidelines/localization.md` | Create | Normative CaelApps localization guideline, Do-Not-Translate glossary, formatting/RTL/drop-in rules, 47-locale roster. |
| `.github/templates/ci/check_locales.py` | Create | Reusable CI validator (`--self-test`, default PR mode, `--strict`). |
| `.github/guidelines/{README,brand-and-voice,migration-checklist}.md` & `.github/STANDARDS.md` | Modify | Cross-reference `localization.md` and `check_locales.py`. |
| `cael-kit/scripts/ci/check_locales.py` | Create | Copy of `.github/templates/ci/check_locales.py`. |
| `cael-kit/{.github/workflows/ci.yml,.forgejo/workflows/ci.yml,CHANGELOG.md,README.md}` | Modify | Wire `check_locales.py` and `i18n.js` Biome linting into CI; document `v0.3.0`. |

---

### Task 1: Create `crates/cael-i18n` pure-Rust localization engine

**Files:**
- Modify: `cael-kit\Cargo.toml`
- Create: `cael-kit\crates\cael-i18n\Cargo.toml`
- Create: `cael-kit\crates\cael-i18n\src\lib.rs`
- Create: `cael-kit\crates\cael-i18n\src\tag.rs`
- Create: `cael-kit\crates\cael-i18n\src\plural.rs`
- Create: `cael-kit\crates\cael-i18n\src\format.rs`
- Create: `cael-kit\crates\cael-i18n\src\catalog.rs`

**Interfaces:**
- Consumes: `serde = "1"`, `serde_json = "1"`, `flate2 = { version = "1", default-features = false, features = ["rust_backend"] }`.
- Produces:
  - Constants: `DEFAULT_LOCALE: &str = "en-US"`, `MAX_LOCALE_TAG_LEN: usize = 35`, `MAX_FALLBACK_HOPS: usize = 8`, `MAX_CATALOG_KEYS: usize = 5_000`, `MAX_KEY_LEN: usize = 128`, `MAX_VALUE_LEN: usize = 4_096`, `MAX_DECOMPRESSED_BYTES: usize = 1_048_576`.
  - Types: `TextDir { Ltr, Rtl }` (`as_str(&self) -> &'static str`), `LocaleMeta { code, name, native_name, dir, fallback }`, `PluralCategory { Zero, One, Two, Few, Many, Other }`, `PluralForms { zero, one, two, few, many, other }`, `CatalogValue { Text(String), Plural(PluralForms) }`, `RawCatalog { meta: LocaleMeta, strings: BTreeMap<String, CatalogValue> }`, `LocaleSummary { code, name, native_name, dir, source }`, `LoadWarning { file, message }`, `Localizer`.
  - Functions: `sanitize_locale_tag(raw: &str) -> Option<String>`, `sanitize_config_language(raw: &str) -> String`, `resolve_fallback_chain(tag: &str, meta_fallbacks: &HashMap<String, String>) -> Vec<String>`, `cldr_cardinal_category(tag: &str, count: f64) -> PluralCategory`, `strip_unsafe_bidi_controls(input: &str) -> String`, `interpolate(template: &str, vars: &[(&str, &str)]) -> String`, `decompress_catalog_gzip(compressed: &[u8], max_bytes: usize) -> Result<Vec<u8>, String>`, `parse_and_sanitize_catalog(bytes: &[u8], fallback_tag: &str) -> Result<RawCatalog, String>`.
  - `Localizer` methods: `new(active_locale: String, dir: TextDir, strings: BTreeMap<String, CatalogValue>) -> Self`, `active_locale(&self) -> &str`, `dir(&self) -> TextDir`, `strings(&self) -> &BTreeMap<String, CatalogValue>`, `t(&self, key: &str) -> &str`, `t_fmt(&self, key: &str, vars: &[(&str, &str)]) -> String`, `t_plural(&self, key: &str, count: u64, vars: &[(&str, &str)]) -> String`.

- [ ] **Step 1: Add `crates/cael-i18n` to workspace `Cargo.toml` and create `crates/cael-i18n/Cargo.toml`**

Add `"crates/cael-i18n"` to `[workspace].members` and `flate2 = { version = "1", default-features = false, features = ["rust_backend"] }` to `[workspace.dependencies]`. Create `crates/cael-i18n/Cargo.toml` referencing workspace `serde`, `serde_json`, `flate2`.

- [ ] **Step 2: Write failing unit tests across `tag.rs`, `plural.rs`, `format.rs`, and `catalog.rs`**

Cover:
- `test_sanitize_locale_tag_and_config_language`: `"en_gb"` -> `Some("en-GB")`, `"es-419"` -> `Some("es-419")`, `"zh-hans"` -> `Some("zh-Hans")`, `"../en-US"` -> `None`, `"en.US"` -> `None`, `""` -> `None`, over-35-char tag -> `None`; `sanitize_config_language("system")` -> `"system"`, `sanitize_config_language("bad/tag")` -> `"system"`, `sanitize_config_language("NO")` -> `"nb"`.
- `test_fallback_chain_aliases_and_cycles`: `no` -> `["nb", "en-US"]`, `zh-HK` -> `["zh-TW", "en-US"]`, `zh` -> `["zh-CN", "en-US"]`, `en-AU` -> `["en-GB", "en-US"]`, `es-MX` -> `["es-419", "es-ES", "en-US"]`, `pt-PT` -> `["pt-BR", "en-US"]`, `fr-CA` -> `["fr-FR", "en-US"]`, `de-CH` -> `["de-DE", "en-US"]`.
- `test_fallback_chain_cycle_and_depth_cap`: cyclic `_meta.fallback` (`"xx" -> "yy"`, `"yy" -> "xx"`) terminates cleanly and ends with `"en-US"`; 12-hop chain stops at `<= MAX_FALLBACK_HOPS` and ends with `"en-US"`.
- `test_cldr_plurals_arabic_and_ukrainian`:
  - `ar`: `0 -> Zero`, `1 -> One`, `2 -> Two`, `3 -> Few`, `10 -> Few`, `11 -> Many`, `99 -> Many`, `100 -> Other`, `102 -> Other`, `103 -> Few`, `111 -> Many`.
  - `uk`: `0 -> Many`, `1 -> One`, `2 -> Few`, `4 -> Few`, `5 -> Many`, `11 -> Many`, `14 -> Many`, `21 -> One`, `22 -> Few`, `25 -> Many`, `1.5 -> Other`.
  - `ja`: `0, 1, 2, 100 -> Other`.
  - `en-US`: `1 -> One`, `0, 2, 1.5 -> Other`.
  - `pl`, `cs`, `sk`, `hr`, `lt`, `ro` sanity assertions.
- `test_plural_missing_branch_falls_back_to_other`: Arabic plural object with only `one` and `other` returns `other` for `count = 3`.
- `test_interpolate_single_pass_and_escapes`: `interpolate("Hello {a} {{lit}} {b}", &[("a", "{b}"), ("b", "X")]) == "Hello {b} {lit} X"` (no recursive re-scanning).
- `test_strip_unsafe_bidi_preserves_rtl_and_marks`: `"مرحبا\u{200F}\u{202E}evil\u{2066}x\u{2069}"` -> `"مرحبا\u{200F}evilx"`.
- `test_parse_catalog_caps_and_sanitization`: rejects >5,000 keys, >128-char key, >4,096-char value, non-UTF-8/invalid JSON; strips RLO from accepted strings.
- `test_decompress_catalog_gzip_rejects_corrupt_and_bomb`: invalid bytes return `Err`; valid gzip expanding above `max_bytes` (e.g., 2 MiB zeros with 1 MiB cap) returns `Err` without allocating past cap.

- [ ] **Step 3: Run tests to verify they fail**

Run: `cargo test -p cael-i18n` (via VS 2022 `vcvars64.bat` on Windows).
Expected: FAIL (modules/functions not implemented).

- [ ] **Step 4: Implement `tag.rs`, `plural.rs`, `format.rs`, `catalog.rs`, and `lib.rs`**

Key notes:
- `tag.rs`: normalize `_` -> `-`, canonicalize BCP 47 casing (2–3 letter lang lowercase, 4-letter script TitleCase, 2-letter/3-digit region uppercase), map aliases (`no -> nb`, `zh-Hans`/`zh-SG`/`zh -> zh-CN`, `zh-Hant`/`zh-HK`/`zh-MO -> zh-TW`).
- `plural.rs`: pure integer/fractional CLDR cardinal matchers for all 40 base languages (no regex, no heap alloc).
- `format.rs`: single-pass char/byte scanner replacing `{name}` and collapsing `{{`/`}}`; `strip_unsafe_bidi_controls` filters only `U+202A..=U+202E` and `U+2066..=U+2069`.
- `catalog.rs`: `flate2::read::GzDecoder` wrapped with `.take((max_bytes + 1) as u64)` so decompression strictly bounds memory and errors if `bytes.len() > max_bytes`.

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cael-i18n`
Expected: PASS (all unit tests green).

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/cael-i18n
git commit -m "feat(cael-i18n): add pure-Rust catalog, CLDR plural, and BiDi-safe i18n engine"
```

---

### Task 2: Add `AppMeta` locale paths, OS detection, safe drop-in loader & atomic export in `crates/cael-core`

**Files:**
- Modify: `cael-kit\crates\cael-core\Cargo.toml`
- Modify: `cael-kit\crates\cael-core\src\app_meta.rs`
- Create: `cael-kit\crates\cael-core\src\i18n.rs`
- Modify: `cael-kit\crates\cael-core\src\lib.rs`

**Interfaces:**
- Consumes: `cael_i18n::*`, `cael_core::util::{is_symlink_or_reparse_path, is_unc_or_device_path_str, has_ntfs_ads_colon, strip_bidi_controls}`, `cael_core::storage::{open_verified_local_file, atomic_write_file, LineEnding}`.
- Produces:
  - `AppMeta::locales_dir(&self) -> PathBuf` and `AppMeta::shared_locales_dir() -> PathBuf` (plus `locales_dir_with_base` / `shared_locales_dir_with_base` for deterministic unit tests).
  - `pub use cael_i18n::*;` inside `cael_core::i18n`.
  - Constants: `MAX_DROPIN_BYTES: u64 = 512 * 1024`, `MAX_DROPIN_FILES: usize = 64`.
  - Structs: `EmbeddedLocale { code: &'static str, name: &'static str, native_name: &'static str, dir: TextDir, fallback: Option<&'static str>, gzip_json: &'static [u8] }`, `I18nBootPayload { config_language, active_locale, system_locale, dir, available_locales, strings, locales_dir_display, shared_locales_dir_display, load_warnings }`.
  - Functions:
    - `detect_system_locale() -> String`
    - `parse_posix_locale(raw: &str) -> Option<String>`
    - `load_dropin_dir(dir: &Path, source_label: &str) -> (BTreeMap<String, RawCatalog>, Vec<LoadWarning>)`
    - `build_localizer(config_language: &str, system_locale: &str, app_builtins: &[EmbeddedLocale], common_builtins: &[EmbeddedLocale], app_dropins: &BTreeMap<String, RawCatalog>, shared_dropins: &BTreeMap<String, RawCatalog>) -> (Localizer, Vec<LoadWarning>)`
    - `list_available_locales(app_builtins: &[EmbeddedLocale], common_builtins: &[EmbeddedLocale], app_dropins: &BTreeMap<String, RawCatalog>, shared_dropins: &BTreeMap<String, RawCatalog>) -> Vec<LocaleSummary>`
    - `build_boot_payload(...) -> I18nBootPayload`
    - `export_merged_locale_json(localizer: &Localizer, meta: &LocaleMeta) -> Result<String, String>`
    - `write_exported_locale_atomic(target: &Path, json: &str) -> std::io::Result<()>`

- [ ] **Step 1: Add `cael-i18n` dependency and `Win32_Globalization` feature in `crates/cael-core/Cargo.toml`**

- [ ] **Step 2: Write failing tests in `app_meta.rs` and `crates/cael-core/src/i18n.rs`**

Cover:
- `test_locales_dir_paths`: Windows `Cael\CaelFoo\locales` and `Cael\locales`; Unix `cael/caelfoo/locales` and `cael/locales`.
- `test_parse_posix_locale`: `"en_GB.UTF-8"` -> `Some("en-GB")`, `"uk_UA.UTF-8@euro"` -> `Some("uk-UA")`, `"zh_CN.UTF-8"` -> `Some("zh-CN")`, `"C"` -> `None`, `"POSIX"` -> `None`, `"fr_CA:fr:en"` (first valid segment) -> `Some("fr-CA")`.
- `test_dropin_loader_caps_and_hostile_files`: oversize (>512 KiB) file skipped with warning; malformed JSON skipped with warning; invalid tag filename skipped with warning; valid file in same dir still loads; >64 `.json` files capped with warning; symlink/reparse target rejected (guarded appropriately for Wine/Windows).
- `test_merge_precedence_all_layers`: verifies exact priority `app drop-in > shared drop-in > app builtin > common builtin > fallback chain > en-US > raw key`.
- `test_export_merged_locale_json_roundtrip`: exported JSON re-parses cleanly via `parse_and_sanitize_catalog` and preserves `_meta`, `common.*`, and `<app>.*`.

- [ ] **Step 3: Run tests to verify they fail**

Run: `cargo test -p cael-core i18n`
Expected: FAIL (module/methods missing).

- [ ] **Step 4: Implement `AppMeta` helpers, `crates/cael-core/src/i18n.rs`, and export `pub mod i18n;` in `lib.rs`**

Implementation notes:
- Windows `detect_system_locale()` calls `GetUserDefaultLocaleName` into an 85-char UTF-16 buffer (`LOCALE_NAME_MAX_LENGTH`), falling back to `"en-US"`.
- Non-Windows checks `LC_ALL`, `LC_MESSAGES`, `LANG`, `LANGUAGE` in order via `parse_posix_locale`, falling back to `"en-US"`.
- `load_dropin_dir` opens each `.json` file via `cael_core::storage::open_verified_local_file` and checks `file.metadata()?.len() <= MAX_DROPIN_BYTES` before reading with `.take(MAX_DROPIN_BYTES + 1)`.
- `list_available_locales` uses only the uncompressed metadata fields of `EmbeddedLocale` (zero gzip decompression to populate the Preferences dropdown) and marks `source` as `"builtin"`, `"modified"`, or `"custom"`.

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cael-core`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/cael-core/Cargo.toml crates/cael-core/src/app_meta.rs crates/cael-core/src/i18n.rs crates/cael-core/src/lib.rs Cargo.lock
git commit -m "feat(cael-core): add locale paths, OS detection, safe drop-in loader, and atomic export"
```

---

### Task 3: Author 5-locale `common.*` seed catalogs & `flate2` build-time embedding

**Files:**
- Create: `cael-kit\crates\cael-core\locales\en-US.json`
- Create: `cael-kit\crates\cael-core\locales\en-GB.json`
- Create: `cael-kit\crates\cael-core\locales\ar.json`
- Create: `cael-kit\crates\cael-core\locales\uk.json`
- Create: `cael-kit\crates\cael-core\locales\ja.json`
- Modify: `cael-kit\crates\cael-core\Cargo.toml` (add `[build-dependencies]` `serde_json`, `flate2`)
- Modify: `cael-kit\crates\cael-core\build.rs`
- Modify: `cael-kit\crates\cael-core\src\i18n.rs` (include `builtin_locales.rs`)

**Interfaces:**
- Consumes: `EmbeddedLocale`, `TextDir` from Task 2.
- Produces: `pub const BUILTIN_COMMON_LOCALES: &[EmbeddedLocale]` generated into `OUT_DIR/builtin_locales.rs` and re-exported by `cael_core::i18n`.
- `common.*` key groups required across Tasks 4–5:
  - `common.a11y.*` (`skip_to_content`, `context_menu`, `command_palette`, `command_palette_results`, `close_dialog`, `close_preferences`, `close_about`, `pref_sections`)
  - `common.dialog.*` (`ok`, `cancel`, `close`, `save`, `dont_save`, `notice_title`, `unsaved_title`, `unsaved_message_closing`, `unsaved_message_continuing`, `external_link_title`, `external_link_message`, `external_link_open`)
  - `common.prefs.*` (`title`, `language.tab`, `language.heading`, `language.label`, `language.system_default`, `language.badge_custom`, `language.badge_modified`, `language.description`, `language.open_folder`, `language.export_template`, `language.export_current`, `language.reload`, `language.warnings_title`, `language.reloaded`, `language.changed`)
  - `common.about.*` (`check_updates`, `checking`, `checking_github`, `checked_wait`, `update_available`, `update_finished`, `view_release`, `github_repo`, `license`, `mit_license`)
  - `common.palette.*` (`placeholder`, `no_results`, `no_results_status`, `badge_cmd`, `hint_commands`, `hint_themes`, `hint_headings`, `result_count` plural object)
  - `common.status.*` (`items` plural object, `ready`)

- [ ] **Step 1: Create the 5 seed JSON files under `crates/cael-core/locales/`**

- `en-US.json`: full base catalog with all `common.*` keys (`dir: "ltr"`, `fallback: null`).
- `en-GB.json`: sparse regional delta (`dir: "ltr"`, `fallback: "en-US"`) overriding at least `common.prefs.language.label` / spelling-distinct keys (e.g., color/behaviour/check/customise wording where present, or `common.prefs.language.badge_custom` / region label) while inheriting the rest from `en-US`.
- `ar.json`: full Arabic translation (`dir: "rtl"`, `fallback: "en-US"`) with **all 6 CLDR plural forms** (`zero`, `one`, `two`, `few`, `many`, `other`) on `common.palette.result_count` and `common.status.items`.
- `uk.json`: full Ukrainian translation (`dir: "rtl"`? No, `dir: "ltr"`, `fallback: "en-US"`) with **4 CLDR plural forms** (`one`, `few`, `many`, `other`).
- `ja.json`: full Japanese translation (`dir: "ltr"`, `fallback: "en-US"`) with `other` plural form.

- [ ] **Step 2: Write failing tests in `crates/cael-core/src/i18n.rs`**

Cover:
- `test_builtin_common_locales_all_decompress`: asserts all 5 codes (`en-US`, `en-GB`, `ar`, `uk`, `ja`) exist in `BUILTIN_COMMON_LOCALES`, decompress cleanly, and parse via `parse_and_sanitize_catalog`.
- `test_builtin_seed_metadata_and_inheritance`: `ar` has `TextDir::Rtl`; `en-GB` resolves missing keys via `en-US`; `ar` returns distinct forms for `0, 1, 2, 3, 11, 100`; `uk` returns distinct forms for `1, 2, 5`; `ja` returns valid string for `0, 1, 5`.
- `test_embedded_gzip_smaller_than_raw`: `gzip_json.len() < raw_len` for `en-US.json` (verifies compression is active).

- [ ] **Step 3: Run tests to verify they fail**

Run: `cargo test -p cael-core builtin_common`
Expected: FAIL (`BUILTIN_COMMON_LOCALES` not defined).

- [ ] **Step 4: Update `crates/cael-core/build.rs` and include `builtin_locales.rs` in `i18n.rs`**

`build.rs` parses each `locales/*.json` with `serde_json::Value`, extracts `_meta.{code, name, nativeName, dir, fallback}`, serializes minified JSON with `serde_json::to_vec`, compresses with `flate2::write::GzEncoder` at `Compression::best()`, writes raw `.gz` files into `OUT_DIR`, and emits `BUILTIN_COMMON_LOCALES` using `include_bytes!` sorted by `code` (with `"en-US"` first). Adds `cargo:rerun-if-changed=locales` and per-file `rerun-if-changed`.

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cael-core`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/cael-core/Cargo.toml crates/cael-core/build.rs crates/cael-core/locales crates/cael-core/src/i18n.rs Cargo.lock
git commit -m "feat(cael-core): embed flate2-compressed 5-locale common seed catalogs"
```

---

### Task 4: Add localized `AppDialogSpec` builders in `crates/cael-shell`

**Files:**
- Modify: `cael-kit\crates\cael-shell\src\dialog.rs`

**Interfaces:**
- Consumes: `cael_core::i18n::Localizer`, `cael_core::util::strip_bidi_controls`.
- Produces on `AppDialogSpec`:
  - `pub fn notice_i18n(i18n: &Localizer, level: &'static str, title: impl Into<String>, message: impl Into<String>, detail: Option<String>) -> Self`
  - `pub fn confirm_i18n(i18n: &Localizer, id: u64, level: &'static str, title: impl Into<String>, message: impl Into<String>, detail: Option<String>, confirm_id: impl Into<String>, confirm_label: impl Into<String>, confirm_variant: &'static str) -> Self`
  - `pub fn unsaved_changes_i18n(i18n: &Localizer, id: u64, title: &str, closing: bool) -> Self`
  - `pub fn confirm_external_link_i18n(i18n: &Localizer, id: u64, url: &str) -> Self`
  (Existing non-`_i18n` methods remain unchanged for backward compatibility.)

- [ ] **Step 1: Write failing tests in `dialog.rs`**

Cover:
- `test_dialog_specs_i18n_en_ar_uk`: verifies `unsaved_changes_i18n`, `confirm_external_link_i18n`, `notice_i18n`, and `confirm_i18n` pull labels/messages from `Localizer` for `en-US`, `ar`, and `uk` (not hardcoded English for `ar`/`uk`) and still strip `\u{202E}` from untrusted filenames/URLs.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cael-shell dialog`
Expected: FAIL (`*_i18n` methods missing).

- [ ] **Step 3: Implement the four `*_i18n` builders in `crates/cael-shell/src/dialog.rs`**

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p cael-shell dialog`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/cael-shell/src/dialog.rs
git commit -m "feat(cael-shell): add localized AppDialogSpec builders"
```

---

### Task 5: Add `/cael/i18n.js`, localized `chrome.js` + Language Preferences UI, RTL logical CSS & dynamic `<html lang dir>` in `crates/cael-ui`

**Files:**
- Modify: `cael-kit\crates\cael-ui\src\lib.rs`
- Create: `cael-kit\crates\cael-ui\assets\i18n.js`
- Modify: `cael-kit\crates\cael-ui\assets\chrome.js`
- Modify: `cael-kit\crates\cael-ui\assets\base-tokens.css`
- Modify: `cael-kit\crates\cael-ui\assets\chrome.css`
- Modify: `cael-kit\crates\cael-shell\tests\acceptance_integration.rs`

**Interfaces:**
- Consumes: `common.*` keys from Task 3, `I18nBootPayload` JSON shape from Task 2.
- Produces:
  - Rust (`cael_ui`):
    - `pub const I18N_JS: &str = include_str!("../assets/i18n.js");`
    - `get_asset("/cael/i18n.js")` -> `application/javascript; charset=utf-8`
    - `pub fn render_html_root_attrs_with_locale(lang: &str, dir: &str, effective_theme: &str, theme_mode: &str, boost_contrast: bool, backdrop_blur: bool) -> String` (`dir` strictly clamped to `"rtl"` if `eq_ignore_ascii_case("rtl")` else `"ltr"`; `lang` sanitized to ASCII alphanumeric/`-` else `"en-US"`).
    - `pub fn render_shared_overlays_html_i18n(context_menu_label: &str, palette_label: &str) -> String` (existing `render_html_root_attrs` and `render_shared_overlays_html` retained unchanged).
  - JS (`window.CaelI18n`):
    - `init(payload)`, `t(key, vars)`, `formatNumber(n, opts)`, `formatPercent(n, opts)`, `formatDate(d, opts)`, `formatBytes(n)`, `formatCurrency(amount, currencyCode, opts)`, `applyDom(root)`, `getLocale()`, `getDir()`, `onChange(cb)`.
    - `formatCurrency` throws/returns plain formatted fallback without inferring currency if `currencyCode` is missing or not a 3-letter ISO 4217 code.
    - `applyDom(root)` updates `[data-i18n]`, `[data-i18n-aria-label]`, `[data-i18n-title]`, `[data-i18n-placeholder]` using `textContent` / `setAttribute` only (never `innerHTML`).
  - JS (`window.CaelUI`):
    - `buildLanguagePrefsCategory(opts)` returning a Preferences category (`id: "language"`) rendering: `System Default (<Resolved Native Name>)` + native names + `(Custom)`/`(Modified)` badges, **Open Locales Folder…**, **Export English Template…**, **Export Current Locale…**, **Reload Locales**, and non-fatal `load_warnings` inline notice.
    - `chrome.js` internal `tr(key, fallback, vars)` helper calling `window.CaelI18n?.t(key, vars)` with English fallback for About, Update Checker, Preferences, Command Palette, App Dialogs, and Status Bar strings.
  - CSS:
    - Convert all 12 directional properties in `base-tokens.css` (lines 137, 209, 273, 278) and `chrome.css` (lines 252, 271, 303, 389, 481, 978, 999, 1172) to CSS logical properties (`inset-inline-start`, `inset-inline-end`, `border-inline-start`, `border-inline-end`, `margin-inline-start`, `margin-inline-end`, `text-align: start`).
    - Add `[dir="rtl"] .cael-icon-directional { transform: scaleX(-1); }` and `.cael-ltr-isolate { direction: ltr; unicode-bidi: isolate; }`.

- [ ] **Step 1: Write failing Rust tests in `crates/cael-ui/src/lib.rs` and `crates/cael-shell/tests/acceptance_integration.rs`**

Cover:
- `test_get_asset_lookup` extended to verify `/cael/i18n.js` mime/bytes and `window.CaelI18n` exports (`init`, `t`, `formatNumber`, `formatPercent`, `formatDate`, `formatBytes`, `formatCurrency`, `applyDom`, `getLocale`, `getDir`, `onChange`).
- `test_render_html_root_attrs_with_locale_clamps_dir_and_lang`: hostile `dir = "rtl\" onclick=\"alert(1)"` clamps to `"ltr"`; valid `"rtl"` emits `dir="rtl"`; hostile `lang = "en\"><script>"` falls back to `"en-US"`.
- `acceptance_i18n_boot_payload_escapes_xss_and_bidi`: `BootPayload` containing `<img src=x onerror=alert(1)>`, `</script>`, and `\u{202E}` inside a drop-in string survives `safe_json_for_script_tag` inertly with no raw `</script>` or RLO character.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p cael-ui ; cargo test -p cael-shell acceptance`
Expected: FAIL (`I18N_JS` and `render_html_root_attrs_with_locale` not defined).

- [ ] **Step 3: Create `crates/cael-ui/assets/i18n.js` and update `crates/cael-ui/src/lib.rs`**

- [ ] **Step 4: Update `chrome.js`, `base-tokens.css`, and `chrome.css`**

- Keep `chrome.js` free of `innerHTML` for translated text (use `escapeHtml` when composing modal templates and `textContent` when updating live nodes).
- Register `"language"` cleanly in `CANONICAL_PREFS_TRAILING` right after `"appearance"` (or in `orderPrefsCategories`).
- Zero remaining physical directional properties in `base-tokens.css` and `chrome.css` for the 12 audited lines.

- [ ] **Step 5: Run Rust tests and Biome lint**

Run:
- `cargo test -p cael-ui`
- `cargo test -p cael-shell`
- `biome lint crates/cael-ui/assets/base-tokens.css crates/cael-ui/assets/chrome.css crates/cael-ui/assets/chrome.js crates/cael-ui/assets/i18n.js crates/cael-core/themes`
Expected: PASS (0 errors).

- [ ] **Step 6: Commit**

```bash
git add crates/cael-ui crates/cael-shell/tests/acceptance_integration.rs
git commit -m "feat(cael-ui): add /cael/i18n.js runtime, Language prefs UI, and RTL logical CSS"
```

---

### Task 6 (`.github`): Author `guidelines/localization.md`, `templates/ci/check_locales.py`, and update org handbook

**Files:**
- Create: `.github\guidelines\localization.md`
- Create: `.github\templates\ci\check_locales.py`
- Modify: `.github\guidelines\README.md`
- Modify: `.github\STANDARDS.md`
- Modify: `.github\guidelines\brand-and-voice.md`
- Modify: `.github\guidelines\migration-checklist.md`

**Interfaces:**
- Produces:
  - `.github/guidelines/localization.md`: catalog schema, key namespaces (`common.*` vs `<app>.*`), CLDR plural rules, Do-Not-Translate glossary, formatting boundaries (decimals/thousands/currency), RTL/logical CSS & content-pane rules, drop-in security caps, 47-locale default roster (excluding `ru` and `he`), and Preferences UX contract.
  - `.github/templates/ci/check_locales.py`: CLI supporting `--self-test`, `--strict`, `<locales_dir> [...]`. Default PR mode hard-fails on invalid UTF-8/JSON, invalid `_meta`, placeholder mismatches, missing required CLDR plural categories on pluralized keys, orphan keys not in `en-US`, forbidden BiDi override/isolate controls (`U+202A..=U+202E`, `U+2066..=U+2069`), disallowed HTML tags, and >512 KiB files; warns on missing keys in non-`en-US` catalogs. `--strict` additionally fails if any full base locale (non-delta) is missing any `en-US` key.

- [ ] **Step 1: Write `templates/ci/check_locales.py` with built-in `--self-test` covering valid catalogs, missing key warn vs `--strict` fail, placeholder mismatch, missing Arabic plural branch, orphan key, forbidden RLO, disallowed HTML tag, and oversize file**

- [ ] **Step 2: Author `guidelines/localization.md` and add cross-references in `guidelines/README.md`, `STANDARDS.md`, `brand-and-voice.md`, and `migration-checklist.md`**

- [ ] **Step 3: Run `check_locales.py --self-test` and validate `cael-kit/crates/cael-core/locales` in `--strict` mode**

Run (in Python 3 environment, e.g. `py -3` or `python3`):
- `python3 -I .github\templates\ci\check_locales.py --self-test`
- `python3 -I .github\templates\ci\check_locales.py --strict cael-kit\crates\cael-core\locales`
Expected: PASS (exit 0).

- [ ] **Step 4: Commit in `.github`**

```bash
git add guidelines/localization.md guidelines/README.md guidelines/brand-and-voice.md guidelines/migration-checklist.md STANDARDS.md templates/ci/check_locales.py
git commit -m "docs: add CaelApps localization guideline and check_locales.py CI validator"
```

---

### Task 7 (`cael-kit`): Wire `check_locales.py` & `i18n.js` into CI, update docs/CHANGELOG, and bump `cael-kit` to `v0.3.0`

**Files:**
- Create: `cael-kit\scripts\ci\check_locales.py` (exact copy from `.github/templates/ci/check_locales.py`)
- Modify: `cael-kit\.github\workflows\ci.yml`
- Modify: `cael-kit\.forgejo\workflows\ci.yml`
- Modify: `cael-kit\Cargo.toml` (bump `version = "0.2.2"` -> `"0.3.0"`)
- Modify: `cael-kit\CHANGELOG.md`
- Modify: `cael-kit\README.md`

- [ ] **Step 1: Copy `check_locales.py` into `cael-kit/scripts/ci/check_locales.py`**

- [ ] **Step 2: Wire `check_locales.py` (`--self-test` and `crates/cael-core/locales`) into `.github/workflows/ci.yml` and `.forgejo/workflows/ci.yml`, and add `crates/cael-ui/assets/i18n.js` to the Biome lint step**

- [ ] **Step 3: Bump workspace version to `0.3.0` in `Cargo.toml` and update `CHANGELOG.md` + `README.md` documenting `cael-i18n`, `cael-core::i18n`, `cael-ui` `I18N_JS`/RTL/Language prefs, and the 5-locale seed**

- [ ] **Step 4: Run full local verification suite**

Run:
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings` (via VS 2022 `vcvars64.bat`)
- `cargo test --workspace` (via VS 2022 `vcvars64.bat`)
- `biome lint crates/cael-ui/assets/base-tokens.css crates/cael-ui/assets/chrome.css crates/cael-ui/assets/chrome.js crates/cael-ui/assets/i18n.js crates/cael-core/themes`
- `python3 -I scripts/ci/check_locales.py --self-test`
- `python3 -I scripts/ci/check_locales.py --strict crates/cael-core/locales`
- `python3 -I scripts/ci/privacy_check.py --self-test`
Expected: ALL PASS (exit 0, zero warnings).

- [ ] **Step 5: Commit (do NOT push or tag until user confirms)**

```bash
git add scripts/ci/check_locales.py .github/workflows/ci.yml .forgejo/workflows/ci.yml Cargo.toml Cargo.lock CHANGELOG.md README.md
git commit -m "chore: wire check_locales CI, update docs, and bump cael-kit to 0.3.0"
```
