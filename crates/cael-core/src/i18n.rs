use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::storage::{atomic_write_text, open_verified_local_file, LineEnding};
use crate::util::{
    has_ntfs_ads_colon, is_symlink_or_reparse_path, is_unc_or_device_path_str, strip_bidi_controls,
    symlink_targets_unc,
};
use crate::AppMeta;

pub use cael_i18n::*;

/// Maximum allowed byte size for a single user drop-in locale JSON file.
pub const MAX_DROPIN_BYTES: u64 = 512 * 1024;
/// Maximum number of `.json` files loaded from a single drop-in directory.
pub const MAX_DROPIN_FILES: usize = 128;

const MAX_WARNING_FILE_LEN: usize = 128;

/// Uncompressed metadata paired with a gzipped built-in locale catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbeddedLocale {
    pub code: &'static str,
    pub name: &'static str,
    pub native_name: &'static str,
    pub dir: TextDir,
    pub fallback: Option<&'static str>,
    pub gzip_json: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/builtin_locales.rs"));

/// Complete localization state sent to a frontend webview at startup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct I18nBootPayload {
    pub config_language: String,
    pub active_locale: String,
    pub system_locale: String,
    pub dir: TextDir,
    pub available_locales: Vec<LocaleSummary>,
    pub strings: BTreeMap<String, CatalogValue>,
    pub locales_dir_display: String,
    pub shared_locales_dir_display: String,
    pub load_warnings: Vec<LoadWarning>,
}

/// Parses a POSIX locale string (including colon-separated `LANGUAGE` lists)
/// into a canonical BCP 47 tag.
pub fn parse_posix_locale(raw: &str) -> Option<String> {
    for segment in raw.split(':') {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let base = match trimmed.find(['.', '@']) {
            Some(idx) => &trimmed[..idx],
            None => trimmed,
        }
        .trim();
        if base.is_empty() || base.eq_ignore_ascii_case("C") || base.eq_ignore_ascii_case("POSIX") {
            continue;
        }
        if let Some(tag) = sanitize_locale_tag(base) {
            return Some(tag);
        }
    }
    None
}

/// Detects the current OS user locale as a canonical BCP 47 tag, falling back to `"en-US"`.
#[cfg(target_os = "windows")]
pub fn detect_system_locale() -> String {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;

    // Win32 LOCALE_NAME_MAX_LENGTH (including terminating null).
    const LOCALE_NAME_MAX_LENGTH: usize = 85;
    let mut buf = [0u16; LOCALE_NAME_MAX_LENGTH];
    let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if len <= 1 {
        return DEFAULT_LOCALE.to_string();
    }
    let slice_len = (len as usize).min(buf.len()).saturating_sub(1);
    let end = buf[..slice_len]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(slice_len);
    let raw = String::from_utf16_lossy(&buf[..end]);
    sanitize_locale_tag(&raw).unwrap_or_else(|| DEFAULT_LOCALE.to_string())
}

/// Detects the current OS user locale as a canonical BCP 47 tag, falling back to `"en-US"`.
#[cfg(not(target_os = "windows"))]
pub fn detect_system_locale() -> String {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(val) = std::env::var(var) {
            if let Some(tag) = parse_posix_locale(&val) {
                return tag;
            }
        }
    }
    DEFAULT_LOCALE.to_string()
}

fn sanitize_warning_text(raw: &str, max_chars: usize) -> String {
    let stripped = strip_bidi_controls(raw);
    stripped
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect()
}

fn warning_file_label(source_label: &str, file_name: &str) -> String {
    let safe_source = sanitize_warning_text(source_label, 32);
    let safe_name = sanitize_warning_text(file_name, MAX_WARNING_FILE_LEN);
    if safe_source.is_empty() {
        safe_name
    } else if safe_name.is_empty() {
        safe_source
    } else {
        format!("{safe_source}/{safe_name}")
    }
}

fn safe_catalog_error_message(err: &str) -> String {
    if err.contains("exceeds") || err.contains("limit") {
        "Catalog exceeds allowed size, key, or length limit.".to_string()
    } else if err.contains("not valid UTF-8") {
        "Catalog is not valid UTF-8.".to_string()
    } else if err.contains("invalid catalog JSON") {
        "Catalog contains malformed JSON.".to_string()
    } else if err.contains("root must be a JSON object") {
        "Catalog root must be a JSON object.".to_string()
    } else if err.contains("_meta") {
        "Catalog contains an invalid '_meta' object.".to_string()
    } else if err.contains("'strings'") {
        "Catalog 'strings' must be a JSON object.".to_string()
    } else if err.contains("unexpected top-level key") {
        "Catalog contains an unexpected top-level key.".to_string()
    } else if err.contains("plural") {
        "Catalog contains invalid plural forms.".to_string()
    } else if err.contains("control characters") {
        "Catalog key contains disallowed control characters.".to_string()
    } else if err.contains("must not be empty") {
        "Catalog key must not be empty.".to_string()
    } else if err.contains("unsupported value type") {
        "Catalog contains an unsupported value type.".to_string()
    } else if err.contains("gzip") {
        "Built-in gzip catalog failed to decompress.".to_string()
    } else {
        "Catalog failed validation.".to_string()
    }
}

/// Safely loads user drop-in `*.json` locale catalogs from `dir`.
///
/// Rejects UNC/device/NTFS-ADS paths, symlinks/reparse points, files over
/// [`MAX_DROPIN_BYTES`], invalid locale tags, malformed JSON, and directories with
/// more than [`MAX_DROPIN_FILES`] JSON files. Warnings never echo raw file contents
/// and strip BiDi/control characters from displayed file labels.
pub fn load_dropin_dir(
    dir: &Path,
    source_label: &str,
) -> (BTreeMap<String, RawCatalog>, Vec<LoadWarning>) {
    let mut catalogs = BTreeMap::new();
    let mut warnings = Vec::new();

    let dir_str = dir.to_string_lossy();
    if is_unc_or_device_path_str(&dir_str) || has_ntfs_ads_colon(dir) || symlink_targets_unc(dir) {
        warnings.push(LoadWarning {
            file: sanitize_warning_text(source_label, 32),
            message: "Skipped unsafe locales directory path.".to_string(),
        });
        return (catalogs, warnings);
    }

    let dir_meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (catalogs, warnings),
        Err(_) => {
            warnings.push(LoadWarning {
                file: sanitize_warning_text(source_label, 32),
                message: "Could not inspect locales directory.".to_string(),
            });
            return (catalogs, warnings);
        }
    };
    if is_symlink_or_reparse_path(dir, &dir_meta) || !dir_meta.is_dir() {
        warnings.push(LoadWarning {
            file: sanitize_warning_text(source_label, 32),
            message: "Skipped locales directory (not a regular local directory).".to_string(),
        });
        return (catalogs, warnings);
    }

    let Ok(read_dir) = std::fs::read_dir(dir) else {
        warnings.push(LoadWarning {
            file: sanitize_warning_text(source_label, 32),
            message: "Could not read locales directory.".to_string(),
        });
        return (catalogs, warnings);
    };

    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let is_json = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
        if is_json {
            entries.push(entry);
        }
    }
    entries.sort_by_key(|e| e.file_name());

    let mut json_count = 0usize;
    for entry in entries {
        let path = entry.path();

        json_count += 1;
        if json_count > MAX_DROPIN_FILES {
            warnings.push(LoadWarning {
                file: sanitize_warning_text(source_label, 32),
                message: format!("Stopped loading after {MAX_DROPIN_FILES} locale files limit."),
            });
            break;
        }

        let file_name = entry.file_name().to_string_lossy().into_owned();
        let label = warning_file_label(source_label, &file_name);

        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            warnings.push(LoadWarning {
                file: label,
                message: "Skipped file with invalid locale tag filename.".to_string(),
            });
            continue;
        };
        let Some(tag) = sanitize_locale_tag(stem) else {
            warnings.push(LoadWarning {
                file: label,
                message: "Skipped file with invalid locale tag filename.".to_string(),
            });
            continue;
        };

        let file = match open_verified_local_file(&path) {
            Ok(f) => f,
            Err(_) => {
                warnings.push(LoadWarning {
                    file: label,
                    message: "Skipped unsafe or unreadable locale file.".to_string(),
                });
                continue;
            }
        };

        let meta = match file.metadata() {
            Ok(m) => m,
            Err(_) => {
                warnings.push(LoadWarning {
                    file: label,
                    message: "Could not read locale file metadata.".to_string(),
                });
                continue;
            }
        };
        if !meta.file_type().is_file() {
            warnings.push(LoadWarning {
                file: label,
                message: "Skipped non-regular locale file.".to_string(),
            });
            continue;
        }
        if meta.len() > MAX_DROPIN_BYTES {
            warnings.push(LoadWarning {
                file: label,
                message: format!("Skipped file exceeding {MAX_DROPIN_BYTES} bytes limit."),
            });
            continue;
        }

        let mut buf = Vec::new();
        if file
            .take(MAX_DROPIN_BYTES.saturating_add(1))
            .read_to_end(&mut buf)
            .is_err()
        {
            warnings.push(LoadWarning {
                file: label,
                message: "Failed to read locale file.".to_string(),
            });
            continue;
        }
        if buf.len() as u64 > MAX_DROPIN_BYTES {
            warnings.push(LoadWarning {
                file: label,
                message: format!("Skipped file exceeding {MAX_DROPIN_BYTES} bytes limit."),
            });
            continue;
        }

        match parse_and_sanitize_catalog(&buf, &tag) {
            Ok(mut catalog) => {
                // Scope catalog strictly to its filename tag so one drop-in cannot hijack another.
                catalog.meta.code = tag.clone();
                catalogs.insert(tag, catalog);
            }
            Err(err) => {
                warnings.push(LoadWarning {
                    file: label,
                    message: safe_catalog_error_message(&err),
                });
            }
        }
    }

    (catalogs, warnings)
}

fn find_embedded<'a>(list: &'a [EmbeddedLocale], tag: &str) -> Option<&'a EmbeddedLocale> {
    list.iter()
        .find(|entry| sanitize_locale_tag(entry.code).as_deref() == Some(tag))
}

fn locale_exists(
    tag: &str,
    app_builtins: &[EmbeddedLocale],
    common_builtins: &[EmbeddedLocale],
    app_dropins: &BTreeMap<String, RawCatalog>,
    shared_dropins: &BTreeMap<String, RawCatalog>,
) -> bool {
    app_dropins.contains_key(tag)
        || shared_dropins.contains_key(tag)
        || find_embedded(app_builtins, tag).is_some()
        || find_embedded(common_builtins, tag).is_some()
}

fn load_embedded_catalog(
    entry: &EmbeddedLocale,
    source_label: &str,
    warnings: &mut Vec<LoadWarning>,
) -> Option<RawCatalog> {
    let bytes = match decompress_catalog_gzip(entry.gzip_json, MAX_DECOMPRESSED_BYTES) {
        Ok(b) => b,
        Err(err) => {
            warnings.push(LoadWarning {
                file: warning_file_label(source_label, entry.code),
                message: safe_catalog_error_message(&err),
            });
            return None;
        }
    };
    match parse_and_sanitize_catalog(&bytes, entry.code) {
        Ok(cat) => Some(cat),
        Err(err) => {
            warnings.push(LoadWarning {
                file: warning_file_label(source_label, entry.code),
                message: safe_catalog_error_message(&err),
            });
            None
        }
    }
}

fn collect_meta_fallbacks(
    app_builtins: &[EmbeddedLocale],
    common_builtins: &[EmbeddedLocale],
    app_dropins: &BTreeMap<String, RawCatalog>,
    shared_dropins: &BTreeMap<String, RawCatalog>,
) -> HashMap<String, String> {
    let mut fallbacks = HashMap::new();
    for entry in common_builtins.iter().chain(app_builtins.iter()) {
        if let (Some(code), Some(fb)) = (sanitize_locale_tag(entry.code), entry.fallback) {
            if let Some(clean_fb) = sanitize_locale_tag(fb) {
                fallbacks.insert(code, clean_fb);
            }
        }
    }
    for (code, cat) in shared_dropins.iter().chain(app_dropins.iter()) {
        if let (Some(clean_code), Some(fb)) =
            (sanitize_locale_tag(code), cat.meta.fallback.as_deref())
        {
            if let Some(clean_fb) = sanitize_locale_tag(fb) {
                fallbacks.insert(clean_code, clean_fb);
            }
        }
    }
    fallbacks
}

fn resolve_locale_dir(
    chain: &[String],
    app_builtins: &[EmbeddedLocale],
    common_builtins: &[EmbeddedLocale],
    app_dropins: &BTreeMap<String, RawCatalog>,
    shared_dropins: &BTreeMap<String, RawCatalog>,
) -> TextDir {
    for tag in chain {
        if let Some(cat) = app_dropins.get(tag) {
            if cat.dir_explicit {
                return cat.meta.dir;
            }
        }
        if let Some(cat) = shared_dropins.get(tag) {
            if cat.dir_explicit {
                return cat.meta.dir;
            }
        }
        if let Some(entry) = find_embedded(app_builtins, tag) {
            return entry.dir;
        }
        if let Some(entry) = find_embedded(common_builtins, tag) {
            return entry.dir;
        }
    }
    for tag in chain {
        if let Some(cat) = app_dropins.get(tag).or_else(|| shared_dropins.get(tag)) {
            return cat.meta.dir;
        }
    }
    TextDir::Ltr
}

/// Builds a [`Localizer`] by merging layers in exact precedence order:
/// `app drop-in > shared drop-in > app builtin > common builtin > fallback chain > en-US > raw key`.
///
/// Only built-in catalogs on the active fallback chain are decompressed.
pub fn build_localizer(
    config_language: &str,
    system_locale: &str,
    app_builtins: &[EmbeddedLocale],
    common_builtins: &[EmbeddedLocale],
    app_dropins: &BTreeMap<String, RawCatalog>,
    shared_dropins: &BTreeMap<String, RawCatalog>,
) -> (Localizer, Vec<LoadWarning>) {
    let mut warnings = Vec::new();
    let clean_cfg = sanitize_config_language(config_language);
    let clean_sys =
        sanitize_locale_tag(system_locale).unwrap_or_else(|| DEFAULT_LOCALE.to_string());
    let requested = if clean_cfg == "system" {
        clean_sys
    } else {
        clean_cfg
    };

    let meta_fallbacks =
        collect_meta_fallbacks(app_builtins, common_builtins, app_dropins, shared_dropins);
    let mut candidates = Vec::with_capacity(MAX_FALLBACK_HOPS + 1);
    candidates.push(requested.clone());
    for fb in resolve_fallback_chain(&requested, &meta_fallbacks) {
        if !candidates.contains(&fb) {
            candidates.push(fb);
        }
    }

    let active_idx = candidates
        .iter()
        .position(|tag| {
            locale_exists(
                tag,
                app_builtins,
                common_builtins,
                app_dropins,
                shared_dropins,
            )
        })
        .unwrap_or_else(|| candidates.len() - 1);
    let merge_chain = &candidates[active_idx..];
    let active_locale = merge_chain
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_LOCALE.to_string());

    let dir = resolve_locale_dir(
        merge_chain,
        app_builtins,
        common_builtins,
        app_dropins,
        shared_dropins,
    );

    let mut strings = BTreeMap::new();
    for tag in merge_chain.iter().rev() {
        if let Some(entry) = find_embedded(common_builtins, tag) {
            if let Some(cat) = load_embedded_catalog(entry, "common-builtin", &mut warnings) {
                strings.extend(cat.strings);
            }
        }
        if let Some(entry) = find_embedded(app_builtins, tag) {
            if let Some(cat) = load_embedded_catalog(entry, "app-builtin", &mut warnings) {
                strings.extend(cat.strings);
            }
        }
        if let Some(cat) = shared_dropins.get(tag) {
            for (k, v) in &cat.strings {
                strings.insert(k.clone(), v.clone());
            }
        }
        if let Some(cat) = app_dropins.get(tag) {
            for (k, v) in &cat.strings {
                strings.insert(k.clone(), v.clone());
            }
        }
    }

    (Localizer::new(active_locale, dir, strings), warnings)
}

/// Lists all available locales using only uncompressed [`EmbeddedLocale`] metadata
/// and loaded drop-in metadata (zero gzip decompression).
pub fn list_available_locales(
    app_builtins: &[EmbeddedLocale],
    common_builtins: &[EmbeddedLocale],
    app_dropins: &BTreeMap<String, RawCatalog>,
    shared_dropins: &BTreeMap<String, RawCatalog>,
) -> Vec<LocaleSummary> {
    let mut map: BTreeMap<String, LocaleSummary> = BTreeMap::new();

    for entry in common_builtins.iter().chain(app_builtins.iter()) {
        let Some(code) = sanitize_locale_tag(entry.code) else {
            continue;
        };
        let name = if entry.name.is_empty() {
            code.clone()
        } else {
            strip_unsafe_bidi_controls(entry.name)
        };
        let native_name = if entry.native_name.is_empty() {
            name.clone()
        } else {
            strip_unsafe_bidi_controls(entry.native_name)
        };
        map.insert(
            code.clone(),
            LocaleSummary {
                code,
                name,
                native_name,
                dir: entry.dir,
                source: "builtin".to_string(),
            },
        );
    }

    for (raw_code, cat) in shared_dropins.iter().chain(app_dropins.iter()) {
        let Some(code) = sanitize_locale_tag(raw_code) else {
            continue;
        };
        if let Some(existing) = map.get_mut(&code) {
            if existing.source == "builtin" {
                existing.source = "modified".to_string();
            }
            if !cat.meta.name.is_empty() {
                existing.name = strip_unsafe_bidi_controls(&cat.meta.name);
            }
            if !cat.meta.native_name.is_empty() {
                existing.native_name = strip_unsafe_bidi_controls(&cat.meta.native_name);
            }
            if cat.dir_explicit {
                existing.dir = cat.meta.dir;
            }
        } else {
            let name = if cat.meta.name.is_empty() {
                code.clone()
            } else {
                strip_unsafe_bidi_controls(&cat.meta.name)
            };
            let native_name = if cat.meta.native_name.is_empty() {
                name.clone()
            } else {
                strip_unsafe_bidi_controls(&cat.meta.native_name)
            };
            map.insert(
                code.clone(),
                LocaleSummary {
                    code,
                    name,
                    native_name,
                    dir: cat.meta.dir,
                    source: "custom".to_string(),
                },
            );
        }
    }

    map.into_values().collect()
}

/// Builds the complete [`I18nBootPayload`] for frontend webview initialization.
#[allow(clippy::too_many_arguments)]
pub fn build_boot_payload(
    meta: &AppMeta,
    config_language: &str,
    system_locale: &str,
    app_builtins: &[EmbeddedLocale],
    common_builtins: &[EmbeddedLocale],
    app_dropins: &BTreeMap<String, RawCatalog>,
    shared_dropins: &BTreeMap<String, RawCatalog>,
    mut load_warnings: Vec<LoadWarning>,
) -> I18nBootPayload {
    let clean_config = sanitize_config_language(config_language);
    let clean_system =
        sanitize_locale_tag(system_locale).unwrap_or_else(|| DEFAULT_LOCALE.to_string());
    let (localizer, mut build_warnings) = build_localizer(
        &clean_config,
        &clean_system,
        app_builtins,
        common_builtins,
        app_dropins,
        shared_dropins,
    );
    load_warnings.append(&mut build_warnings);

    let available_locales =
        list_available_locales(app_builtins, common_builtins, app_dropins, shared_dropins);
    let locales_dir_display = strip_bidi_controls(&meta.locales_dir().to_string_lossy());
    let shared_locales_dir_display =
        strip_bidi_controls(&AppMeta::shared_locales_dir().to_string_lossy());

    I18nBootPayload {
        config_language: clean_config,
        active_locale: localizer.active_locale().to_string(),
        system_locale: clean_system,
        dir: localizer.dir(),
        available_locales,
        strings: localizer.strings().clone(),
        locales_dir_display,
        shared_locales_dir_display,
        load_warnings,
    }
}

/// Serializes the active merged locale catalog as pretty-printed JSON including `_meta`,
/// `common.*`, and app-specific keys.
pub fn export_merged_locale_json(
    localizer: &Localizer,
    meta: &LocaleMeta,
) -> Result<String, String> {
    if localizer.strings().len() > MAX_CATALOG_KEYS {
        return Err(format!(
            "catalog exceeds maximum of {MAX_CATALOG_KEYS} keys"
        ));
    }

    let raw_code = if meta.code.trim().is_empty() {
        localizer.active_locale()
    } else {
        meta.code.as_str()
    };
    let code = sanitize_locale_tag(raw_code).ok_or_else(|| "invalid locale code".to_string())?;
    let fallback = match meta.fallback.as_deref() {
        Some(fb) if !fb.trim().is_empty() => {
            Some(sanitize_locale_tag(fb).ok_or_else(|| "invalid fallback locale tag".to_string())?)
        }
        _ => None,
    };

    let clean_meta = LocaleMeta {
        code,
        name: strip_unsafe_bidi_controls(&meta.name),
        native_name: strip_unsafe_bidi_controls(&meta.native_name),
        dir: meta.dir,
        fallback,
    };

    let mut root = Map::with_capacity(2);
    root.insert(
        "_meta".to_string(),
        serde_json::to_value(&clean_meta).map_err(|e| format!("failed to encode _meta: {e}"))?,
    );
    let mut strings_obj = Map::with_capacity(localizer.strings().len());
    for (key, value) in localizer.strings() {
        strings_obj.insert(
            key.clone(),
            serde_json::to_value(value).map_err(|e| format!("failed to encode entry: {e}"))?,
        );
    }
    root.insert("strings".to_string(), Value::Object(strings_obj));

    let mut json = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("failed to serialize locale JSON: {e}"))?;
    json.push('\n');
    Ok(json)
}

/// Atomically writes an exported locale JSON file using verified local-path checks,
/// LF line endings, and a [`MAX_DROPIN_BYTES`] size cap so exported files remain
/// safe to reload via [`load_dropin_dir`].
pub fn write_exported_locale_atomic(target: &Path, json: &str) -> std::io::Result<()> {
    atomic_write_text(target, None, json, LineEnding::Lf, false, MAX_DROPIN_BYTES)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::Path;
    use tempfile::TempDir;

    fn make_catalog(meta: LocaleMeta, entries: &[(&str, &str)]) -> RawCatalog {
        let mut strings = BTreeMap::new();
        for (k, v) in entries {
            strings.insert((*k).to_string(), CatalogValue::Text((*v).to_string()));
        }
        RawCatalog {
            meta,
            strings,
            dir_explicit: false,
        }
    }

    fn gz_static(json: &str) -> &'static [u8] {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(json.as_bytes()).unwrap();
        Box::leak(enc.finish().unwrap().into_boxed_slice())
    }

    #[test]
    fn test_parse_posix_locale() {
        assert_eq!(parse_posix_locale("en_GB.UTF-8"), Some("en-GB".to_string()));
        assert_eq!(
            parse_posix_locale("uk_UA.UTF-8@euro"),
            Some("uk-UA".to_string())
        );
        assert_eq!(parse_posix_locale("zh_CN.UTF-8"), Some("zh-CN".to_string()));
        assert_eq!(parse_posix_locale("C"), None);
        assert_eq!(parse_posix_locale("POSIX"), None);
        assert_eq!(parse_posix_locale("C.UTF-8"), None);
        assert_eq!(parse_posix_locale(""), None);
        assert_eq!(parse_posix_locale("fr_CA:fr:en"), Some("fr-CA".to_string()));
        assert_eq!(parse_posix_locale("C:fr_CA:en"), Some("fr-CA".to_string()));
    }

    #[test]
    fn test_detect_system_locale_returns_valid_tag() {
        let detected = detect_system_locale();
        assert_eq!(
            sanitize_locale_tag(&detected).as_deref(),
            Some(detected.as_str())
        );
    }

    #[test]
    fn test_dropin_loader_caps_and_hostile_files() {
        let dir = TempDir::new().unwrap();

        // 1. Valid file should load cleanly.
        std::fs::write(
            dir.path().join("fr-FR.json"),
            r#"{"_meta":{"code":"fr-FR","name":"French","nativeName":"Français"},"strings":{"common.ok":"D'accord"}}"#,
        )
        .unwrap();

        // 2. Oversize (> 512 KiB) file should be skipped with warning.
        let oversize = format!(
            "{{\"strings\":{{\"common.ok\":\"{}\"}}}}",
            "a".repeat((MAX_DROPIN_BYTES as usize) + 64)
        );
        std::fs::write(dir.path().join("de-DE.json"), oversize).unwrap();

        // 3. Malformed JSON containing hostile payload should skip with warning without echoing content.
        std::fs::write(
            dir.path().join("es-ES.json"),
            "{\"bad\": SECRET_HOSTILE_TOKEN\u{202E}",
        )
        .unwrap();

        // 4. Invalid locale tag filename (with BiDi control) skipped with sanitized warning.
        let bidi_name = "bad\u{202E}tag.json";
        let _ = std::fs::write(dir.path().join(bidi_name), r#"{"strings":{"a":"b"}}"#);
        std::fs::write(
            dir.path().join("not_a_valid_locale_tag.json"),
            r#"{"strings":{"a":"b"}}"#,
        )
        .unwrap();

        // 5. Non-.json file ignored completely.
        std::fs::write(dir.path().join("README.txt"), "ignore me").unwrap();

        // 6. Optional symlink test (guarded when creating symlinks lacks privilege on Windows/Wine).
        let outside = TempDir::new().unwrap();
        let outside_file = outside.path().join("it-IT.json");
        std::fs::write(&outside_file, r#"{"strings":{"common.ok":"Va bene"}}"#).unwrap();
        let symlink_path = dir.path().join("it-IT.json");
        #[cfg(unix)]
        let symlink_created = std::os::unix::fs::symlink(&outside_file, &symlink_path).is_ok();
        #[cfg(windows)]
        let symlink_created =
            std::os::windows::fs::symlink_file(&outside_file, &symlink_path).is_ok();

        let (loaded, warnings) = load_dropin_dir(dir.path(), "app");
        assert!(loaded.contains_key("fr-FR"), "valid fr-FR should load");
        assert_eq!(
            loaded["fr-FR"].strings.get("common.ok"),
            Some(&CatalogValue::Text("D'accord".to_string()))
        );
        assert!(
            !loaded.contains_key("de-DE"),
            "oversize file must be skipped"
        );
        assert!(
            !loaded.contains_key("es-ES"),
            "malformed file must be skipped"
        );
        if symlink_created {
            assert!(
                !loaded.contains_key("it-IT"),
                "symlink target must be rejected"
            );
        }
        assert!(
            warnings.len() >= 3,
            "expected warnings for oversize, malformed, and invalid tag; got {warnings:?}"
        );
        for w in &warnings {
            assert!(
                !w.file.contains('\u{202E}'),
                "warning file name leaked BiDi control: {w:?}"
            );
            assert!(
                !w.message.contains("SECRET_HOSTILE_TOKEN"),
                "warning leaked raw file content: {w:?}"
            );
            assert!(
                !w.message.contains('\u{202E}'),
                "warning message leaked BiDi control: {w:?}"
            );
        }

        // 7. > MAX_DROPIN_FILES (128) .json files capped with warning.
        let cap_dir = TempDir::new().unwrap();
        let total = MAX_DROPIN_FILES + 5;
        for i in 0..total {
            let a = (b'a' + ((i / 26) as u8)) as char;
            let b = (b'a' + ((i % 26) as u8)) as char;
            let path = cap_dir.path().join(format!("x{a}{b}.json"));
            std::fs::write(path, r#"{"strings":{"common.ok":"ok"}}"#).unwrap();
        }
        let (capped, cap_warnings) = load_dropin_dir(cap_dir.path(), "cap");
        assert_eq!(capped.len(), MAX_DROPIN_FILES);
        assert!(
            cap_warnings.iter().any(|w| w.message.contains("128")),
            "expected cap warning mentioning 128, got {cap_warnings:?}"
        );

        // Missing directory returns empty without warning.
        let missing = dir.path().join("does-not-exist");
        let (empty, empty_warnings) = load_dropin_dir(&missing, "missing");
        assert!(empty.is_empty());
        assert!(empty_warnings.is_empty());
    }

    #[test]
    fn test_dropin_mismatched_meta_code_scoped_to_filename() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("fr-FR.json"),
            r#"{"_meta":{"code":"en-US","name":"Hijack"},"strings":{"common.ok":"Bonjour"}}"#,
        )
        .unwrap();
        let (loaded, warnings) = load_dropin_dir(dir.path(), "app");
        assert!(warnings.is_empty());
        assert!(!loaded.contains_key("en-US"));
        assert_eq!(loaded["fr-FR"].meta.code, "fr-FR");
    }

    #[test]
    fn test_merge_precedence_all_layers() {
        let common_builtins = [
            EmbeddedLocale {
                code: "en-US",
                name: "English (US)",
                native_name: "English (US)",
                dir: TextDir::Ltr,
                fallback: None,
                gzip_json: gz_static(
                    r#"{"strings":{"k_en":"en-common","k_fb":"en-common","k_cb":"en-common","k_ab":"en-common","k_sd":"en-common","k_ad":"en-common"}}"#,
                ),
            },
            EmbeddedLocale {
                code: "fr-FR",
                name: "French",
                native_name: "Français",
                dir: TextDir::Ltr,
                fallback: None,
                gzip_json: gz_static(r#"{"strings":{"k_fb":"fr-common"}}"#),
            },
            EmbeddedLocale {
                code: "fr-CA",
                name: "French (Canada)",
                native_name: "Français (Canada)",
                dir: TextDir::Ltr,
                fallback: Some("fr-FR"),
                gzip_json: gz_static(
                    r#"{"strings":{"k_cb":"ca-common","k_ab":"ca-common","k_sd":"ca-common","k_ad":"ca-common"}}"#,
                ),
            },
        ];

        let app_builtins = [EmbeddedLocale {
            code: "fr-CA",
            name: "French (Canada)",
            native_name: "Français (Canada)",
            dir: TextDir::Ltr,
            fallback: Some("fr-FR"),
            gzip_json: gz_static(
                r#"{"strings":{"k_ab":"ca-app-builtin","k_sd":"ca-app-builtin","k_ad":"ca-app-builtin"}}"#,
            ),
        }];

        let mut shared_dropins = BTreeMap::new();
        shared_dropins.insert(
            "fr-CA".to_string(),
            make_catalog(
                LocaleMeta {
                    code: "fr-CA".to_string(),
                    ..LocaleMeta::default()
                },
                &[("k_sd", "ca-shared-dropin"), ("k_ad", "ca-shared-dropin")],
            ),
        );

        let mut app_dropins = BTreeMap::new();
        app_dropins.insert(
            "fr-CA".to_string(),
            make_catalog(
                LocaleMeta {
                    code: "fr-CA".to_string(),
                    ..LocaleMeta::default()
                },
                &[("k_ad", "ca-app-dropin")],
            ),
        );

        let (loc, warnings) = build_localizer(
            "fr-CA",
            "en-US",
            &app_builtins,
            &common_builtins,
            &app_dropins,
            &shared_dropins,
        );
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(loc.active_locale(), "fr-CA");
        assert_eq!(loc.dir(), TextDir::Ltr);
        assert_eq!(loc.t("k_ad"), "ca-app-dropin");
        assert_eq!(loc.t("k_sd"), "ca-shared-dropin");
        assert_eq!(loc.t("k_ab"), "ca-app-builtin");
        assert_eq!(loc.t("k_cb"), "ca-common");
        assert_eq!(loc.t("k_fb"), "fr-common");
        assert_eq!(loc.t("k_en"), "en-common");
        assert_eq!(loc.t("k_missing"), "k_missing");
    }

    #[test]
    fn test_list_available_locales_lazy_and_sources() {
        // Corrupt gzip_json proves list_available_locales never decompresses.
        let common_builtins = [
            EmbeddedLocale {
                code: "en-US",
                name: "English (US)",
                native_name: "English (US)",
                dir: TextDir::Ltr,
                fallback: None,
                gzip_json: b"not-gzip",
            },
            EmbeddedLocale {
                code: "ar",
                name: "Arabic",
                native_name: "العربية",
                dir: TextDir::Rtl,
                fallback: None,
                gzip_json: b"not-gzip",
            },
        ];
        let mut shared_dropins = BTreeMap::new();
        shared_dropins.insert(
            "ar".to_string(),
            make_catalog(
                LocaleMeta {
                    code: "ar".to_string(),
                    ..LocaleMeta::default()
                },
                &[("common.ok", "حسناً")],
            ),
        );
        let mut app_dropins = BTreeMap::new();
        app_dropins.insert(
            "tlh".to_string(),
            make_catalog(
                LocaleMeta {
                    code: "tlh".to_string(),
                    name: "Klingon".to_string(),
                    native_name: "tlhIngan Hol".to_string(),
                    dir: TextDir::Ltr,
                    fallback: None,
                },
                &[("common.ok", "luq")],
            ),
        );

        let list = list_available_locales(&[], &common_builtins, &app_dropins, &shared_dropins);
        let by_code: BTreeMap<_, _> = list.into_iter().map(|s| (s.code.clone(), s)).collect();
        assert_eq!(by_code["en-US"].source, "builtin");
        assert_eq!(by_code["ar"].source, "modified");
        assert_eq!(by_code["ar"].dir, TextDir::Rtl);
        assert_eq!(by_code["tlh"].source, "custom");
        assert_eq!(by_code["tlh"].native_name, "tlhIngan Hol");
    }

    #[test]
    fn test_minimal_rtl_dropin_preserves_builtin_rtl_dir() {
        let common_builtins = [EmbeddedLocale {
            code: "ar",
            name: "Arabic",
            native_name: "العربية",
            dir: TextDir::Rtl,
            fallback: None,
            gzip_json: gz_static(r#"{"strings":{"common.ok":"حسناً"}}"#),
        }];
        let mut app_dropins = BTreeMap::new();
        app_dropins.insert(
            "ar".to_string(),
            parse_and_sanitize_catalog(
                r#"{"_meta":{"code":"ar","name":"Arabic (Custom)"},"strings":{"common.ok":"موافق"}}"#
                    .as_bytes(),
                "ar",
            )
            .unwrap(),
        );

        let (loc, warnings) = build_localizer(
            "ar",
            "en-US",
            &[],
            &common_builtins,
            &app_dropins,
            &BTreeMap::new(),
        );
        assert!(warnings.is_empty());
        assert_eq!(loc.dir(), TextDir::Rtl);
        assert_eq!(loc.t("common.ok"), "موافق");

        let list = list_available_locales(&[], &common_builtins, &app_dropins, &BTreeMap::new());
        assert_eq!(list[0].name, "Arabic (Custom)");
        assert_eq!(list[0].dir, TextDir::Rtl);

        // Regional fallback drop-in omitting "dir" also inherits built-in RTL.
        let mut regional_dropins = BTreeMap::new();
        regional_dropins.insert(
            "ar-EG".to_string(),
            parse_and_sanitize_catalog(
                r#"{"_meta":{"code":"ar-EG","name":"Arabic (Egypt)","fallback":"ar"},"strings":{"common.ok":"تمام"}}"#.as_bytes(),
                "ar-EG",
            )
            .unwrap(),
        );
        let (loc_eg, warnings_eg) = build_localizer(
            "ar-EG",
            "en-US",
            &[],
            &common_builtins,
            &regional_dropins,
            &BTreeMap::new(),
        );
        assert!(warnings_eg.is_empty());
        assert_eq!(loc_eg.dir(), TextDir::Rtl);
        assert_eq!(loc_eg.t("common.ok"), "تمام");

        // Explicit `"dir": "ltr"` overrides the built-in RTL direction.
        let mut explicit_ltr_dropins = BTreeMap::new();
        explicit_ltr_dropins.insert(
            "ar".to_string(),
            parse_and_sanitize_catalog(
                r#"{"_meta":{"code":"ar","name":"Arabic (LTR)","dir":"ltr"},"strings":{"common.ok":"موافق"}}"#
                    .as_bytes(),
                "ar",
            )
            .unwrap(),
        );
        let (loc_ltr, warnings_ltr) = build_localizer(
            "ar",
            "en-US",
            &[],
            &common_builtins,
            &explicit_ltr_dropins,
            &BTreeMap::new(),
        );
        assert!(warnings_ltr.is_empty());
        assert_eq!(loc_ltr.dir(), TextDir::Ltr);

        let list_ltr = list_available_locales(
            &[],
            &common_builtins,
            &explicit_ltr_dropins,
            &BTreeMap::new(),
        );
        assert_eq!(list_ltr[0].dir, TextDir::Ltr);
    }

    #[test]
    fn test_list_available_locales_preserves_lrm_rlm_and_strips_rlo() {
        let builtins = [EmbeddedLocale {
            code: "ar",
            name: "Arabic\u{200E} (AR)\u{202E}",
            native_name: "\u{200F}العربية\u{202E}",
            dir: TextDir::Rtl,
            fallback: None,
            gzip_json: b"not-gzip",
        }];
        let mut app_dropins = BTreeMap::new();
        app_dropins.insert(
            "he".to_string(),
            make_catalog(
                LocaleMeta {
                    code: "he".to_string(),
                    name: "Hebrew\u{200E} (IL)\u{202E}".to_string(),
                    native_name: "\u{200F}עברית\u{202E}".to_string(),
                    dir: TextDir::Rtl,
                    fallback: None,
                },
                &[("common.ok", "אישור")],
            ),
        );

        let list = list_available_locales(&[], &builtins, &app_dropins, &BTreeMap::new());
        let by_code: BTreeMap<_, _> = list.into_iter().map(|s| (s.code.clone(), s)).collect();
        assert_eq!(by_code["ar"].name, "Arabic\u{200E} (AR)");
        assert_eq!(by_code["ar"].native_name, "\u{200F}العربية");
        assert_eq!(by_code["he"].name, "Hebrew\u{200E} (IL)");
        assert_eq!(by_code["he"].native_name, "\u{200F}עברית");
    }

    #[test]
    fn test_export_merged_locale_json_roundtrip() {
        let mut strings = BTreeMap::new();
        strings.insert(
            "common.ok".to_string(),
            CatalogValue::Text("OK".to_string()),
        );
        strings.insert(
            "caeljson.title".to_string(),
            CatalogValue::Text("CaelJson".to_string()),
        );
        strings.insert(
            "common.items".to_string(),
            CatalogValue::Plural(PluralForms {
                one: Some("1 item".to_string()),
                other: "{count} items".to_string(),
                ..PluralForms::default()
            }),
        );
        let loc = Localizer::new("fr-FR".to_string(), TextDir::Ltr, strings);
        let meta = LocaleMeta {
            code: "fr-FR".to_string(),
            name: "French".to_string(),
            native_name: "Français".to_string(),
            dir: TextDir::Ltr,
            fallback: Some("en-US".to_string()),
        };

        let json = export_merged_locale_json(&loc, &meta).unwrap();
        let raw_val: Value = serde_json::from_str(&json).unwrap();
        let raw_obj = raw_val.as_object().unwrap();
        assert_eq!(raw_obj.len(), 2, "expected only _meta and strings keys");
        assert_eq!(
            raw_obj["_meta"].get("nativeName").and_then(Value::as_str),
            Some("Français")
        );
        assert!(raw_obj["strings"].is_object());
        let reparsed = parse_and_sanitize_catalog(json.as_bytes(), "en-US").unwrap();
        assert_eq!(reparsed.meta, meta);
        assert_eq!(
            reparsed.strings.get("common.ok"),
            Some(&CatalogValue::Text("OK".to_string()))
        );
        assert_eq!(
            reparsed.strings.get("caeljson.title"),
            Some(&CatalogValue::Text("CaelJson".to_string()))
        );
        assert_eq!(
            reparsed.strings.get("common.items"),
            loc.strings().get("common.items")
        );

        let dir = TempDir::new().unwrap();
        let target = dir.path().join("fr-FR.json");
        write_exported_locale_atomic(&target, &json).unwrap();
        let disk = std::fs::read_to_string(&target).unwrap();
        assert_eq!(disk, json);
        assert!(
            write_exported_locale_atomic(Path::new(r"\\server\share\fr-FR.json"), &json).is_err()
        );
    }

    #[test]
    fn test_build_boot_payload_fields() {
        let meta = AppMeta {
            display_name: "CaelFoo",
            slug: "caelfoo",
            winget_id: "Cael.CaelFoo",
            repo_owner: "cael-apps",
            repo_slug: "caelfoo",
            description: "Test app",
            prog_id: "CaelFoo.Doc",
            file_type_name: "Foo Doc",
            file_extensions: &[".foo"],
            mime_types: &["application/x-foo"],
            desktop_categories: "Utility;",
        };
        let common_builtins = [EmbeddedLocale {
            code: "en-US",
            name: "English (US)",
            native_name: "English (US)",
            dir: TextDir::Ltr,
            fallback: None,
            gzip_json: gz_static(r#"{"strings":{"common.ok":"OK"}}"#),
        }];
        let payload = build_boot_payload(
            &meta,
            "system",
            "de-DE",
            &[],
            &common_builtins,
            &BTreeMap::new(),
            &BTreeMap::new(),
            vec![LoadWarning {
                file: "app/bad.json".to_string(),
                message: "Skipped".to_string(),
            }],
        );
        assert_eq!(payload.config_language, "system");
        assert_eq!(payload.system_locale, "de-DE");
        assert_eq!(payload.active_locale, "en-US");
        assert_eq!(payload.dir, TextDir::Ltr);
        assert_eq!(payload.available_locales.len(), 1);
        assert_eq!(
            payload.strings.get("common.ok"),
            Some(&CatalogValue::Text("OK".to_string()))
        );
        assert_eq!(payload.load_warnings.len(), 1);
        assert!(payload.locales_dir_display.ends_with("locales"));
        assert!(payload.shared_locales_dir_display.ends_with("locales"));
    }

    fn extract_placeholders(s: &str) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                if let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'}') {
                    let name = &s[i + 1..i + 1 + rel_end];
                    if !name.is_empty()
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        out.insert(name.to_string());
                    }
                    i += rel_end + 2;
                    continue;
                }
            }
            i += 1;
        }
        out
    }

    #[test]
    fn test_builtin_common_locales_all_decompress() {
        let expected = [
            "en-US", "en-GB", "en-CA", "en-AU", "es-ES", "es-419", "fr-FR", "fr-CA", "de-DE",
            "de-CH", "pt-BR", "pt-PT", "ht", "nl", "it", "fi", "sv", "nb", "da", "ca", "uk", "pl",
            "cs", "sk", "hr", "sr", "sl", "ro", "lt", "lv", "hu", "tr", "el", "bg", "et", "sq",
            "is", "eu", "gl", "ka", "az", "kk", "ar", "fa", "ur", "sw", "af", "am", "ha", "yo",
            "ja", "ko", "zh-CN", "zh-TW", "hi", "bn", "ta", "te", "mr", "gu", "pa", "id", "ms",
            "fil", "vi", "th",
        ];
        let deltas = [
            "en-GB", "en-CA", "en-AU", "es-419", "fr-CA", "de-CH", "pt-PT",
        ];
        assert_eq!(expected.len(), 66);
        assert_eq!(BUILTIN_COMMON_LOCALES.len(), expected.len());
        assert_eq!(BUILTIN_COMMON_LOCALES[0].code, "en-US");
        assert!(
            BUILTIN_COMMON_LOCALES
                .iter()
                .find(|e| e.code == "ur")
                .is_some_and(|e| e.dir == TextDir::Rtl),
            "ur must be marked RTL"
        );
        assert!(
            !BUILTIN_COMMON_LOCALES
                .iter()
                .any(|e| matches!(e.code, "ru" | "he")),
            "ru and he must remain excluded from default roster"
        );

        let mut parsed_by_code = BTreeMap::new();
        for entry in BUILTIN_COMMON_LOCALES {
            assert!(
                expected.contains(&entry.code),
                "unexpected builtin locale: {}",
                entry.code
            );
            let bytes = decompress_catalog_gzip(entry.gzip_json, MAX_DECOMPRESSED_BYTES)
                .unwrap_or_else(|e| panic!("{} failed to decompress: {e}", entry.code));
            let cat = parse_and_sanitize_catalog(&bytes, entry.code)
                .unwrap_or_else(|e| panic!("{} failed to parse: {e}", entry.code));
            assert_eq!(cat.meta.code, entry.code);
            assert_eq!(cat.meta.name, entry.name);
            assert_eq!(cat.meta.native_name, entry.native_name);
            assert_eq!(cat.meta.dir, entry.dir);
            assert_eq!(cat.meta.fallback.as_deref(), entry.fallback);
            parsed_by_code.insert(entry.code, cat);
        }

        // Verify raw JSON files on disk contain no forbidden BiDi controls or HTML tags
        // prior to sanitization in parse_and_sanitize_catalog.
        let locales_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        for code in expected {
            let raw_text = std::fs::read_to_string(locales_dir.join(format!("{code}.json")))
                .unwrap_or_else(|e| panic!("read raw {code}.json: {e}"));
            assert!(
                !raw_text.chars().any(|c| {
                    ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c)
                }),
                "{code}.json contains forbidden BiDi override/isolate control"
            );
            assert!(
                !raw_text.contains('<') && !raw_text.contains('>'),
                "{code}.json contains disallowed angle brackets / HTML tag"
            );
        }

        // Verify en-US base keys, zero orphan keys, value kinds, and placeholder parity
        // across all 66 locales (59 full base + 7 sparse regional deltas).
        let en_us = &parsed_by_code["en-US"];
        for code in expected {
            if code == "en-US" {
                continue;
            }
            let cat = &parsed_by_code[code];
            if !deltas.contains(&code) {
                assert_eq!(
                    cat.strings.len(),
                    en_us.strings.len(),
                    "{code} key count mismatch vs en-US"
                );
                for k in en_us.strings.keys() {
                    assert!(cat.strings.contains_key(k), "{code} missing key {k}");
                }
            }
            for (k, loc_val) in &cat.strings {
                let en_val = en_us
                    .strings
                    .get(k)
                    .unwrap_or_else(|| panic!("{code} contains orphan key {k}"));
                match (en_val, loc_val) {
                    (CatalogValue::Text(en_s), CatalogValue::Text(loc_s)) => {
                        assert_eq!(
                            extract_placeholders(loc_s),
                            extract_placeholders(en_s),
                            "placeholder mismatch in {code}:{k}"
                        );
                    }
                    (CatalogValue::Plural(en_p), CatalogValue::Plural(loc_p)) => {
                        let en_ph = extract_placeholders(&en_p.other);
                        assert_eq!(
                            extract_placeholders(&loc_p.other),
                            en_ph,
                            "plural 'other' placeholder mismatch in {code}:{k}"
                        );
                        for branch in [
                            loc_p.zero.as_deref(),
                            loc_p.one.as_deref(),
                            loc_p.two.as_deref(),
                            loc_p.few.as_deref(),
                            loc_p.many.as_deref(),
                        ]
                        .into_iter()
                        .flatten()
                        {
                            let ph = extract_placeholders(branch);
                            // Count-less phrasing (e.g. Arabic zero/one/two) is valid;
                            // never introduce unknown placeholders.
                            assert!(
                                ph.is_subset(&en_ph),
                                "unexpected placeholder in {code}:{k}: {ph:?} vs {en_ph:?}"
                            );
                        }
                    }
                    _ => panic!("value kind mismatch in {code}:{k}"),
                }
            }
        }

        // Sparse regional deltas must never duplicate identical resolved parent values.
        for code in deltas {
            let cat = &parsed_by_code[code];
            assert!(
                cat.strings.len() < en_us.strings.len(),
                "{code} delta must be smaller than en-US"
            );
            for (k, delta_val) in &cat.strings {
                let mut cur = cat.meta.fallback.as_deref();
                let mut parent_val = None;
                while let Some(fb) = cur {
                    if let Some(pcat) = parsed_by_code.get(fb) {
                        if let Some(pv) = pcat.strings.get(k) {
                            parent_val = Some(pv);
                            break;
                        }
                        cur = pcat.meta.fallback.as_deref();
                    } else {
                        break;
                    }
                }
                assert_ne!(
                    parent_val,
                    Some(delta_val),
                    "{code} duplicates identical parent value for {k}"
                );
            }
        }
        assert!(
            !parsed_by_code["en-GB"].strings.is_empty(),
            "en-GB should override UK strings"
        );
        // Swiss German (de-CH) resolved against de-DE fallback must contain zero eszett ('ß').
        let empty = BTreeMap::new();
        let (de_ch, de_ch_warn) = build_localizer(
            "de-CH",
            "en-US",
            &[],
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert!(de_ch_warn.is_empty(), "de-CH warnings: {de_ch_warn:?}");
        for (k, v) in de_ch.strings() {
            match v {
                CatalogValue::Text(s) => assert!(!s.contains('ß'), "resolved de-CH {k} contains ß"),
                CatalogValue::Plural(p) => {
                    for s in [
                        p.zero.as_deref(),
                        p.one.as_deref(),
                        p.two.as_deref(),
                        p.few.as_deref(),
                        p.many.as_deref(),
                        Some(p.other.as_str()),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        assert!(!s.contains('ß'), "resolved de-CH {k} contains ß");
                    }
                }
            }
        }
    }

    #[test]
    fn test_builtin_seed_metadata_and_inheritance() {
        let empty = BTreeMap::new();

        // Arabic RTL + all 6 CLDR plural forms distinct for 0, 1, 2, 3, 11, 100.
        let (ar, ar_warn) =
            build_localizer("ar", "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
        assert!(ar_warn.is_empty(), "ar warnings: {ar_warn:?}");
        assert_eq!(ar.dir(), TextDir::Rtl);
        for plural_key in ["common.palette.result_count", "common.status.items"] {
            let forms: Vec<String> = [0u64, 1, 2, 3, 11, 100]
                .into_iter()
                .map(|n| ar.t_plural(plural_key, n, &[]))
                .collect();
            let unique: std::collections::HashSet<&String> = forms.iter().collect();
            assert_eq!(
                unique.len(),
                6,
                "expected 6 distinct Arabic plural forms for {plural_key}, got {forms:?}"
            );
        }

        // en-GB inherits missing keys from en-US and keeps UK-distinct overrides.
        let (gb, gb_warn) = build_localizer(
            "en-GB",
            "en-US",
            &[],
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert!(gb_warn.is_empty(), "en-GB warnings: {gb_warn:?}");
        assert_eq!(gb.dir(), TextDir::Ltr);
        assert_eq!(gb.t("common.about.license"), "Licence");
        assert_eq!(gb.t("common.dialog.save"), "Save");
        assert_eq!(gb.t("common.prefs.title"), "Preferences");

        // Ukrainian LTR + distinct forms for 1, 2, 5.
        let (uk, uk_warn) =
            build_localizer("uk", "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
        assert!(uk_warn.is_empty(), "uk warnings: {uk_warn:?}");
        assert_eq!(uk.dir(), TextDir::Ltr);
        for plural_key in ["common.palette.result_count", "common.status.items"] {
            let f1 = uk.t_plural(plural_key, 1, &[]);
            let f2 = uk.t_plural(plural_key, 2, &[]);
            let f5 = uk.t_plural(plural_key, 5, &[]);
            assert_ne!(f1, f2, "uk {plural_key} 1 vs 2");
            assert_ne!(f2, f5, "uk {plural_key} 2 vs 5");
            assert_ne!(f1, f5, "uk {plural_key} 1 vs 5");
        }

        // Japanese LTR + valid plural output for 0, 1, 5.
        let (ja, ja_warn) =
            build_localizer("ja", "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
        assert!(ja_warn.is_empty(), "ja warnings: {ja_warn:?}");
        assert_eq!(ja.dir(), TextDir::Ltr);
        for plural_key in ["common.palette.result_count", "common.status.items"] {
            for n in [0u64, 1, 5] {
                let rendered = ja.t_plural(plural_key, n, &[]);
                assert!(
                    rendered.contains(&n.to_string()),
                    "ja {plural_key}({n}) missing count: {rendered}"
                );
            }
        }

        // System regional locales resolve back to built-in base locales.
        let (ar_sa, ar_sa_warn) = build_localizer(
            "system",
            "ar-SA",
            &[],
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert!(ar_sa_warn.is_empty(), "ar-SA warnings: {ar_sa_warn:?}");
        assert_eq!(ar_sa.dir(), TextDir::Rtl);
        assert_eq!(ar_sa.t("common.dialog.ok"), "موافق");

        let (ja_jp, ja_jp_warn) = build_localizer(
            "system",
            "ja-JP",
            &[],
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert!(ja_jp_warn.is_empty(), "ja-JP warnings: {ja_jp_warn:?}");
        assert_eq!(ja_jp.dir(), TextDir::Ltr);
        assert_eq!(ja_jp.t("common.dialog.cancel"), "キャンセル");

        let (uk_ua, uk_ua_warn) = build_localizer(
            "system",
            "uk-UA",
            &[],
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert!(uk_ua_warn.is_empty(), "uk-UA warnings: {uk_ua_warn:?}");
        assert_eq!(uk_ua.dir(), TextDir::Ltr);
        assert_eq!(uk_ua.t("common.dialog.ok"), "Гаразд");

        // Persian RTL.
        let (fa, fa_warn) =
            build_localizer("fa", "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
        assert!(fa_warn.is_empty(), "fa warnings: {fa_warn:?}");
        assert_eq!(fa.dir(), TextDir::Rtl);

        // Multi-hop regional fallbacks resolve expected strings with zero warnings.
        for (tag, key, expected_val) in [
            ("en-AU", "common.about.license", "Licence"),
            ("en-CA", "common.about.license", "Licence"),
            ("es-419", "common.about.checking", "Verificando…"),
            (
                "fr-CA",
                "common.prefs.language.export_template",
                "Exporter le gabarit de traduction…",
            ),
            ("de-CH", "common.dialog.close", "Schliessen"),
            ("pt-PT", "common.dialog.save", "Guardar"),
            ("it-CH", "common.dialog.save", "Salva"),
            ("nl-BE", "common.dialog.save", "Opslaan"),
        ] {
            let (loc, warns) =
                build_localizer(tag, "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
            assert!(warns.is_empty(), "{tag} warnings: {warns:?}");
            assert_eq!(loc.dir(), TextDir::Ltr, "{tag} dir mismatch");
            assert_eq!(loc.t(key), expected_val, "{tag} {key} mismatch");
        }

        // 4-form (pl/cs/sk/lt) plurals produce pairwise distinct integer forms (1, 2, 5)
        // plus a populated 4th branch for fractional 1.5.
        for (code, expected_frac_cat) in [
            ("pl", cael_i18n::PluralCategory::Other),
            ("cs", cael_i18n::PluralCategory::Many),
            ("sk", cael_i18n::PluralCategory::Many),
            ("lt", cael_i18n::PluralCategory::Many),
        ] {
            let (loc, warns) =
                build_localizer(code, "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
            assert!(warns.is_empty(), "{code} warnings: {warns:?}");
            let f1 = loc.t_plural("common.status.items", 1, &[]);
            let f2 = loc.t_plural("common.status.items", 2, &[]);
            let f5 = loc.t_plural("common.status.items", 5, &[]);
            assert_ne!(f1, f2, "{code} 1 vs 2");
            assert_ne!(f2, f5, "{code} 2 vs 5");
            assert_ne!(f1, f5, "{code} 1 vs 5");
            assert_eq!(
                cael_i18n::cldr_cardinal_category(code, 1.5),
                expected_frac_cat,
                "{code} 1.5 CLDR category"
            );
            match loc.strings().get("common.status.items") {
                Some(CatalogValue::Plural(p)) => {
                    let fourth = if expected_frac_cat == cael_i18n::PluralCategory::Other {
                        Some(p.other.as_str())
                    } else {
                        p.many.as_deref()
                    };
                    assert!(
                        fourth.is_some_and(|s| !s.is_empty()),
                        "{code} missing 4th plural form"
                    );
                }
                other => panic!("{code} expected plural object, got {other:?}"),
            }
        }
        // 3-form (hr/ro) plurals produce pairwise distinct outputs (hr: 1,2,5; ro: 1,2,20).
        for (code, counts) in [("hr", [1u64, 2, 5]), ("ro", [1u64, 2, 20])] {
            let (loc, warns) =
                build_localizer(code, "en-US", &[], BUILTIN_COMMON_LOCALES, &empty, &empty);
            assert!(warns.is_empty(), "{code} warnings: {warns:?}");
            let f0 = loc.t_plural("common.status.items", counts[0], &[]);
            let f1 = loc.t_plural("common.status.items", counts[1], &[]);
            let f2 = loc.t_plural("common.status.items", counts[2], &[]);
            assert_ne!(f0, f1, "{code} {} vs {}", counts[0], counts[1]);
            assert_ne!(f1, f2, "{code} {} vs {}", counts[1], counts[2]);
            assert_ne!(f0, f2, "{code} {} vs {}", counts[0], counts[2]);
        }
    }

    #[test]
    fn test_embedded_gzip_smaller_than_raw() {
        let raw_bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("locales")
                .join("en-US.json"),
        )
        .expect("read en-US.json");
        let en_us = BUILTIN_COMMON_LOCALES
            .iter()
            .find(|e| e.code == "en-US")
            .expect("en-US builtin locale");
        assert!(
            en_us.gzip_json.len() < raw_bytes.len(),
            "expected compressed ({}) < raw ({})",
            en_us.gzip_json.len(),
            raw_bytes.len()
        );
    }
}
