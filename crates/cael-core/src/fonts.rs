use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::storage::{compute_fingerprint, open_verified_local_file};
use crate::util::{
    has_ntfs_ads_colon, has_relative_symlink_component, is_symlink_or_reparse_path,
    is_unc_or_device_path_str, strip_bidi_controls, symlink_targets_unc,
};

pub const DEFAULT_UI_FONT_FAMILY: &str = "Atkinson Hyperlegible Next";
pub const DEFAULT_MONO_FONT_FAMILY: &str = "Atkinson Hyperlegible Mono";
pub const FONT_VALUE_DEFAULT: &str = "default";
pub const FONT_VALUE_SYSTEM: &str = "system";
pub const USER_FONT_ROUTE_PREFIX: &str = "/cael/user-fonts/";

pub const MAX_FONT_FAMILY_LEN: usize = 100;
pub const MAX_USER_FONT_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_USER_FONT_FILES_PER_DIR: usize = 32;
pub const MAX_USER_FONT_FILES_TOTAL: usize = 64;
pub const MAX_USER_FONT_TOTAL_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_USER_FONT_SCANNED_ENTRIES: usize = 256;
pub const MAX_USER_FONT_WARNINGS: usize = 32;

const MAX_WARNING_FILE_LEN: usize = 128;
const MAX_USER_FONT_ID_LEN: usize = 64;

/// Enumerated OS font families, partitioned into all fonts and monospace fonts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemFonts {
    pub all: Vec<String>,
    pub monospace: Vec<String>,
}

/// Supported portable drop-in font container formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontFormat {
    Woff2,
    TrueType,
    OpenType,
}

impl FontFormat {
    pub fn mime(self) -> &'static str {
        match self {
            FontFormat::Woff2 => "font/woff2",
            FontFormat::TrueType => "font/ttf",
            FontFormat::OpenType => "font/otf",
        }
    }

    pub fn css_format(self) -> &'static str {
        match self {
            FontFormat::Woff2 => "woff2",
            FontFormat::TrueType => "truetype",
            FontFormat::OpenType => "opentype",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            FontFormat::Woff2 => "woff2",
            FontFormat::TrueType => "ttf",
            FontFormat::OpenType => "otf",
        }
    }
}

/// Basename-only warning emitted when a drop-in font file or folder is skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontWarning {
    pub file: String,
    pub message: String,
}

/// Sanitized metadata for one loaded portable drop-in font face.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserFontFace {
    pub id: String,
    pub family: String,
    pub weight: String,
    pub style: String,
    pub format: FontFormat,
    pub source: String,
    pub url: String,
}

/// Frontend-safe description of loaded portable drop-in fonts (zero local filesystem paths).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserFontsPayload {
    pub generation: u64,
    pub families: Vec<String>,
    pub faces: Vec<UserFontFace>,
    pub warnings: Vec<FontWarning>,
}

#[derive(Debug, Default)]
struct UserFontRegistry {
    payload: UserFontsPayload,
    assets: HashMap<String, (Arc<[u8]>, &'static str)>,
}

/// Thread-safe registry of validated drop-in font bytes served via opaque generation-versioned IDs.
pub struct UserFontStore {
    generation: AtomicU64,
    registry: RwLock<Arc<UserFontRegistry>>,
}

impl Default for UserFontStore {
    fn default() -> Self {
        Self::new()
    }
}

impl UserFontStore {
    pub fn new() -> Self {
        Self {
            generation: AtomicU64::new(0),
            registry: RwLock::new(Arc::new(UserFontRegistry::default())),
        }
    }

    /// Reloads portable drop-in fonts from `shared_dir` and `app_dir` (where `app_dir` overrides
    /// `shared_dir` for matching `(family, weight, style)` entries), minting a new generation so
    /// stale IDs immediately stop resolving.
    pub fn reload(&self, app_dir: &Path, shared_dir: &Path) -> UserFontsPayload {
        self.reload_with_limits(
            app_dir,
            shared_dir,
            MAX_USER_FONT_FILE_BYTES,
            MAX_USER_FONT_FILES_PER_DIR,
            MAX_USER_FONT_FILES_TOTAL,
            MAX_USER_FONT_TOTAL_BYTES,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn reload_with_limits(
        &self,
        app_dir: &Path,
        shared_dir: &Path,
        max_file_bytes: u64,
        max_files_per_dir: usize,
        max_files_total: usize,
        max_total_bytes: usize,
    ) -> UserFontsPayload {
        let mut warnings = Vec::new();
        let mut pending: BTreeMap<(String, String, String), PendingFace> = BTreeMap::new();
        let mut total_bytes: usize = 0;

        load_user_font_dir(
            shared_dir,
            "shared",
            2,
            max_file_bytes,
            max_files_per_dir,
            max_files_total,
            max_total_bytes,
            &mut total_bytes,
            &mut pending,
            &mut warnings,
        );
        load_user_font_dir(
            app_dir,
            "app",
            3,
            max_file_bytes,
            max_files_per_dir,
            max_files_total,
            max_total_bytes,
            &mut total_bytes,
            &mut pending,
            &mut warnings,
        );

        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut assets = HashMap::with_capacity(pending.len());
        let mut faces = Vec::with_capacity(pending.len());
        let mut family_map: BTreeMap<String, String> = BTreeMap::new();

        for (idx, face) in pending.into_values().enumerate() {
            let fp = compute_fingerprint(&face.bytes);
            let id = format!("uf-{generation}-{idx}-{:016x}", fp.hash1);
            let url = format!("{USER_FONT_ROUTE_PREFIX}{id}");
            family_map
                .entry(face.family.to_ascii_lowercase())
                .or_insert_with(|| face.family.clone());
            assets.insert(id.clone(), (face.bytes, face.format.mime()));
            faces.push(UserFontFace {
                id,
                family: face.family,
                weight: face.weight,
                style: face.style,
                format: face.format,
                source: face.source,
                url,
            });
        }

        let payload = UserFontsPayload {
            generation,
            families: family_map.into_values().collect(),
            faces,
            warnings,
        };
        let next = Arc::new(UserFontRegistry {
            payload: payload.clone(),
            assets,
        });
        let mut guard = self.registry.write().unwrap_or_else(|e| e.into_inner());
        *guard = next;
        payload
    }

    pub fn snapshot(&self) -> UserFontsPayload {
        let reg = self
            .registry
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        reg.payload.clone()
    }

    pub fn get_asset(&self, id: &str) -> Option<(Arc<[u8]>, &'static str)> {
        if !is_valid_user_font_id(id) {
            return None;
        }
        let reg = self
            .registry
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        reg.assets.get(id).cloned()
    }
}

struct PendingFace {
    family: String,
    weight: String,
    style: String,
    format: FontFormat,
    source: String,
    bytes: Arc<[u8]>,
}

/// Validates an opaque user-font route ID (`[a-z0-9-]+`, non-empty, `<= 64` bytes).
pub fn is_valid_user_font_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_USER_FONT_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Sanitizes a font family name for safe storage, CSS property assignment, and display.
/// Strips BiDi and control characters, collapses ASCII whitespace, caps length at
/// [`MAX_FONT_FAMILY_LEN`] Unicode scalar values, and rejects CSS/HTML breakout characters
/// (`;`, `{`, `}`, `\`, `"`, `'`, `<`, `>`, `` ` ``, `/*`, `*/`).
pub fn sanitize_font_family(raw: &str) -> Option<String> {
    let stripped = strip_bidi_controls(raw);
    let mut collapsed = String::with_capacity(stripped.len().min(MAX_FONT_FAMILY_LEN));
    let mut prev_ws = true;
    let mut char_count = 0usize;

    for ch in stripped.chars() {
        if matches!(ch, ';' | '{' | '}' | '\\' | '"' | '\'' | '<' | '>' | '`') {
            return None;
        }
        if ch.is_ascii_whitespace() {
            if !prev_ws {
                collapsed.push(' ');
                char_count += 1;
                prev_ws = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        collapsed.push(ch);
        char_count += 1;
        prev_ws = false;
        if char_count > MAX_FONT_FAMILY_LEN + 1 {
            return None;
        }
    }

    let trimmed = collapsed.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_FONT_FAMILY_LEN {
        return None;
    }
    if trimmed.contains("/*") || trimmed.contains("*/") {
        return None;
    }
    Some(trimmed.to_string())
}

/// Sanitizes a persisted UI or monospace font preference value (`"default"`, `"system"`, or a
/// validated family name, falling back to `"default"`).
pub fn sanitize_font_pref(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(FONT_VALUE_DEFAULT) {
        return FONT_VALUE_DEFAULT.to_string();
    }
    if trimmed.eq_ignore_ascii_case(FONT_VALUE_SYSTEM) {
        return FONT_VALUE_SYSTEM.to_string();
    }
    sanitize_font_family(trimmed).unwrap_or_else(|| FONT_VALUE_DEFAULT.to_string())
}

/// Verifies both the allowlisted file extension and container magic bytes.
pub fn detect_font_format(ext: &str, bytes: &[u8]) -> Option<FontFormat> {
    if ext.eq_ignore_ascii_case("woff2") {
        if bytes.len() >= 48 && bytes.starts_with(b"wOF2") {
            return Some(FontFormat::Woff2);
        }
        return None;
    }
    if ext.eq_ignore_ascii_case("ttf") {
        if bytes.len() >= 12
            && (bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) || bytes.starts_with(b"true"))
        {
            return Some(FontFormat::TrueType);
        }
        return None;
    }
    if ext.eq_ignore_ascii_case("otf") {
        if bytes.len() >= 12
            && (bytes.starts_with(b"OTTO") || bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]))
        {
            return Some(FontFormat::OpenType);
        }
        return None;
    }
    None
}

fn is_reserved_font_keyword(lower: &str) -> bool {
    matches!(
        lower,
        "default"
            | "system"
            | "inherit"
            | "initial"
            | "unset"
            | "revert"
            | "revert-layer"
            | "sans-serif"
            | "serif"
            | "monospace"
            | "cursive"
            | "fantasy"
            | "system-ui"
            | "ui-sans-serif"
            | "ui-serif"
            | "ui-monospace"
            | "ui-rounded"
            | "emoji"
            | "math"
            | "fangsong"
    )
}

fn parse_weight_style_suffix(raw_suffix: &str) -> Option<(&'static str, &'static str)> {
    let norm: String = raw_suffix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if norm.is_empty() {
        return None;
    }

    let (base, style) = if let Some(b) = norm.strip_suffix("italic") {
        (b, "italic")
    } else if let Some(b) = norm.strip_suffix("oblique") {
        (b, "italic")
    } else {
        (norm.as_str(), "normal")
    };

    let weight = match base {
        "" => "100 900",
        "thin" | "hairline" => "100",
        "extralight" | "ultralight" => "200",
        "light" => "300",
        "regular" | "normal" | "book" | "roman" => "400",
        "medium" => "500",
        "semibold" | "demibold" => "600",
        "bold" => "700",
        "extrabold" | "ultrabold" => "800",
        "black" | "heavy" => "900",
        "variable" | "vf" => "100 900",
        _ => return None,
    };

    Some((weight, style))
}

fn strip_bracket_axis_tags(stem: &str) -> String {
    let mut out = String::with_capacity(stem.len());
    let mut depth = 0usize;
    for ch in stem.chars() {
        if ch == '[' {
            depth += 1;
        } else if ch == ']' {
            depth = depth.saturating_sub(1);
        } else if depth == 0 {
            out.push(ch);
        }
    }
    out
}

/// Deterministically derives `(family, weight, style)` from a font filename stem without parsing
/// untrusted binary SFNT tables.
pub fn infer_face_metadata(file_stem: &str) -> Option<(String, String, String)> {
    let cleaned = strip_bracket_axis_tags(file_stem);
    let mut base = cleaned.trim().to_string();
    let mut weight = "100 900";
    let mut style = "normal";
    let mut found_weight = false;
    let mut found_style = false;

    // Strip up to two trailing recognized weight/style suffixes (e.g., `-Bold-Italic`, `-Italic`).
    for _ in 0..2 {
        let Some((idx, _)) = base.rmatch_indices(['-', '_', ' ']).next() else {
            break;
        };
        let suffix = base[idx + 1..].trim();
        let Some((w, s)) = parse_weight_style_suffix(suffix) else {
            break;
        };
        let prefix = base[..idx].trim();
        if prefix.is_empty() {
            break;
        }
        if s == "italic" && !found_style {
            style = "italic";
            found_style = true;
        }
        if w != "100 900" && !found_weight {
            weight = w;
            found_weight = true;
        }
        base = prefix.to_string();
    }

    let family = sanitize_font_family(&base.replace('_', " "))?;
    if is_reserved_font_keyword(&family.to_ascii_lowercase()) {
        return None;
    }
    Some((family, weight.to_string(), style.to_string()))
}

fn sanitize_warning_text(raw: &str, max_chars: usize) -> String {
    strip_bidi_controls(raw)
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect()
}

fn warning_file_label(source_label: &str, file_name: &str) -> String {
    let safe_source = sanitize_warning_text(source_label, 16);
    let safe_name = sanitize_warning_text(file_name, MAX_WARNING_FILE_LEN);
    if safe_source.is_empty() {
        safe_name
    } else if safe_name.is_empty() {
        safe_source
    } else {
        format!("{safe_source}/{safe_name}")
    }
}

fn push_warning(warnings: &mut Vec<FontWarning>, file: String, message: &str) {
    if warnings.len() < MAX_USER_FONT_WARNINGS {
        warnings.push(FontWarning {
            file,
            message: message.to_string(),
        });
    }
}

fn is_ignored_os_file(file_name: &str) -> bool {
    matches!(
        file_name.to_ascii_lowercase().as_str(),
        "desktop.ini" | "thumbs.db" | ".ds_store"
    )
}

fn tail_base(dir: &Path, tail_levels: usize) -> Option<&Path> {
    let mut cur = dir;
    for _ in 0..tail_levels {
        cur = cur.parent()?;
    }
    Some(cur)
}

#[allow(clippy::too_many_arguments)]
fn load_user_font_dir(
    dir: &Path,
    source_label: &str,
    tail_levels: usize,
    max_file_bytes: u64,
    max_files_per_dir: usize,
    max_files_total: usize,
    max_total_bytes: usize,
    total_bytes: &mut usize,
    pending: &mut BTreeMap<(String, String, String), PendingFace>,
    warnings: &mut Vec<FontWarning>,
) {
    let dir_str = dir.to_string_lossy();
    if is_unc_or_device_path_str(&dir_str) || has_ntfs_ads_colon(dir) || symlink_targets_unc(dir) {
        push_warning(
            warnings,
            sanitize_warning_text(source_label, 16),
            "Skipped unsafe fonts directory path.",
        );
        return;
    }
    if let Some(base) = tail_base(dir, tail_levels) {
        if has_relative_symlink_component(base, dir) {
            push_warning(
                warnings,
                sanitize_warning_text(source_label, 16),
                "Skipped unsafe fonts directory path.",
            );
            return;
        }
    }

    let dir_meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            push_warning(
                warnings,
                sanitize_warning_text(source_label, 16),
                "Could not inspect fonts directory.",
            );
            return;
        }
    };
    if is_symlink_or_reparse_path(dir, &dir_meta) || !dir_meta.is_dir() {
        push_warning(
            warnings,
            sanitize_warning_text(source_label, 16),
            "Skipped fonts directory (not a regular local directory).",
        );
        return;
    }

    let Ok(read_dir) = std::fs::read_dir(dir) else {
        push_warning(
            warnings,
            sanitize_warning_text(source_label, 16),
            "Could not read fonts directory.",
        );
        return;
    };

    let mut entries: Vec<_> = read_dir
        .flatten()
        .take(MAX_USER_FONT_SCANNED_ENTRIES + 1)
        .collect();
    if entries.len() > MAX_USER_FONT_SCANNED_ENTRIES {
        entries.truncate(MAX_USER_FONT_SCANNED_ENTRIES);
        push_warning(
            warnings,
            sanitize_warning_text(source_label, 16),
            "Stopped scanning after directory entry limit.",
        );
    }
    entries.sort_by_key(|e| e.file_name());

    let mut loaded_in_dir = 0usize;
    for entry in entries {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if is_ignored_os_file(&file_name) {
            continue;
        }

        let label = warning_file_label(source_label, &file_name);
        let entry_meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => {
                push_warning(warnings, label, "Could not inspect font file.");
                continue;
            }
        };
        if is_symlink_or_reparse_path(&path, &entry_meta) {
            push_warning(warnings, label, "Skipped symlink or reparse point.");
            continue;
        }
        if entry_meta.file_type().is_dir() {
            continue;
        }
        if !entry_meta.file_type().is_file() {
            push_warning(warnings, label, "Skipped non-regular font file.");
            continue;
        }

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "woff2" | "ttf" | "otf") {
            push_warning(
                warnings,
                label,
                "Unsupported file extension (allowed: .woff2, .ttf, .otf).",
            );
            continue;
        }

        if loaded_in_dir >= max_files_per_dir {
            push_warning(
                warnings,
                sanitize_warning_text(source_label, 16),
                "Stopped loading after per-folder font file limit.",
            );
            break;
        }

        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            push_warning(warnings, label, "Skipped font file with invalid name.");
            continue;
        };
        let Some((family, weight, style)) = infer_face_metadata(stem) else {
            push_warning(
                warnings,
                label,
                "Skipped font file with invalid or reserved family name.",
            );
            continue;
        };

        let file = match open_verified_local_file(&path) {
            Ok(f) => f,
            Err(_) => {
                push_warning(warnings, label, "Skipped unsafe or unreadable font file.");
                continue;
            }
        };
        let meta = match file.metadata() {
            Ok(m) => m,
            Err(_) => {
                push_warning(warnings, label, "Could not read font file metadata.");
                continue;
            }
        };
        if !meta.file_type().is_file() {
            push_warning(warnings, label, "Skipped non-regular font file.");
            continue;
        }
        if meta.len() == 0 {
            push_warning(warnings, label, "Skipped empty font file.");
            continue;
        }
        if meta.len() > max_file_bytes {
            push_warning(warnings, label, "Skipped font file exceeding size limit.");
            continue;
        }

        let mut buf = Vec::new();
        if file
            .take(max_file_bytes.saturating_add(1))
            .read_to_end(&mut buf)
            .is_err()
        {
            push_warning(warnings, label, "Failed to read font file.");
            continue;
        }
        if buf.is_empty() {
            push_warning(warnings, label, "Skipped empty font file.");
            continue;
        }
        if buf.len() as u64 > max_file_bytes {
            push_warning(warnings, label, "Skipped font file exceeding size limit.");
            continue;
        }

        let Some(format) = detect_font_format(&ext, &buf) else {
            push_warning(
                warnings,
                label,
                "Skipped invalid font file (header did not match format).",
            );
            continue;
        };

        let key = (family.to_ascii_lowercase(), weight.clone(), style.clone());
        let replacing_bytes = pending.get(&key).map(|f| f.bytes.len()).unwrap_or(0);
        if !pending.contains_key(&key) && pending.len() >= max_files_total {
            push_warning(
                warnings,
                sanitize_warning_text(source_label, 16),
                "Stopped loading after total font file limit.",
            );
            break;
        }
        let next_total = total_bytes
            .saturating_sub(replacing_bytes)
            .saturating_add(buf.len());
        if next_total > max_total_bytes {
            push_warning(warnings, label, "Skipped font file exceeding memory limit.");
            continue;
        }

        *total_bytes = next_total;
        loaded_in_dir += 1;
        pending.insert(
            key,
            PendingFace {
                family,
                weight,
                style,
                format,
                source: source_label.to_string(),
                bytes: Arc::from(buf),
            },
        );
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use windows::core::{w, Interface};
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteFont1, IDWriteFontCollection,
        IDWriteLocalizedStrings, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
        DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    };

    unsafe fn extract_family_name(names: &IDWriteLocalizedStrings) -> Option<String> {
        let mut index = 0u32;
        let mut exists = windows::core::BOOL(0);
        if names
            .FindLocaleName(w!("en-us"), &mut index, &mut exists)
            .is_err()
            || !exists.as_bool()
        {
            index = 0;
        }
        let len = names.GetStringLength(index).ok()?;
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        names.GetString(index, &mut buf).ok()?;
        let trimmed_len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let raw = String::from_utf16_lossy(&buf[..trimmed_len]);
        sanitize_font_family(&raw)
    }

    pub fn list_system_fonts() -> SystemFonts {
        let mut all_map: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut mono_map: BTreeMap<(String, String), String> = BTreeMap::new();

        unsafe {
            let Ok(factory): Result<IDWriteFactory, _> =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
            else {
                return SystemFonts::default();
            };

            let mut collection: Option<IDWriteFontCollection> = None;
            if factory
                .GetSystemFontCollection(&mut collection, false)
                .is_err()
            {
                return SystemFonts::default();
            }
            let Some(collection) = collection else {
                return SystemFonts::default();
            };

            let count = collection.GetFontFamilyCount();
            for i in 0..count {
                let Ok(family) = collection.GetFontFamily(i) else {
                    continue;
                };
                let Ok(names) = family.GetFamilyNames() else {
                    continue;
                };
                let Some(name) = extract_family_name(&names) else {
                    continue;
                };

                let key = (name.to_ascii_lowercase(), name.clone());
                all_map.entry(key.clone()).or_insert_with(|| name.clone());

                if let Ok(font) = family.GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                ) {
                    if let Ok(font1) = font.cast::<IDWriteFont1>() {
                        if font1.IsMonospacedFont().as_bool() {
                            mono_map.entry(key).or_insert(name);
                        }
                    }
                }
            }
        }

        let mut all = Vec::with_capacity(all_map.len());
        let mut last_lower = String::new();
        for ((lower, _), name) in all_map {
            if lower != last_lower {
                last_lower = lower;
                all.push(name);
            }
        }

        let mut monospace = Vec::with_capacity(mono_map.len());
        let mut last_mono_lower = String::new();
        for ((lower, _), name) in mono_map {
            if lower != last_mono_lower {
                last_mono_lower = lower;
                monospace.push(name);
            }
        }

        SystemFonts { all, monospace }
    }
}

/// Parses `fc-list : family spacing` output into sorted, deduplicated, sanitized font lists.
pub fn parse_fc_list_output(raw: &str) -> SystemFonts {
    let mut entries: BTreeMap<String, (String, bool)> = BTreeMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (families_part, attrs_part) = match trimmed.split_once(':') {
            Some((f, a)) => (f, a),
            None => (trimmed, ""),
        };
        let spacing_mono = attrs_part.split(':').any(|attr| {
            attr.split(',').any(|token| {
                let t = token.trim();
                matches!(t, "spacing=90" | "spacing=100" | "spacing=110")
            })
        });

        for raw_name in families_part.split(',') {
            let trimmed_name = raw_name.trim();
            if trimmed_name.is_empty() || trimmed_name.starts_with('.') {
                continue;
            }
            let Some(name) = sanitize_font_family(trimmed_name) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            let is_mono = spacing_mono || lower.contains("mono");
            entries
                .entry(lower)
                .and_modify(|(_, existing_mono)| {
                    if is_mono {
                        *existing_mono = true;
                    }
                })
                .or_insert_with(|| (name, is_mono));
        }
    }

    let mut all = Vec::with_capacity(entries.len());
    let mut monospace = Vec::new();
    for (_, (name, is_mono)) in entries {
        if is_mono {
            monospace.push(name.clone());
        }
        all.push(name);
    }

    SystemFonts { all, monospace }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;
    use std::process::Command;

    fn fallback_fonts() -> SystemFonts {
        SystemFonts {
            all: vec![
                "DejaVu Sans".into(),
                "DejaVu Sans Mono".into(),
                "DejaVu Serif".into(),
                "Liberation Mono".into(),
                "Liberation Sans".into(),
                "Noto Sans".into(),
            ],
            monospace: vec!["DejaVu Sans Mono".into(), "Liberation Mono".into()],
        }
    }

    pub fn list_system_fonts() -> SystemFonts {
        let mut cmd = Command::new("fc-list");
        crate::util::scrub_child_env(&mut cmd);
        let Ok(output) = cmd.args([":", "family", "spacing"]).output() else {
            return fallback_fonts();
        };
        if !output.status.success() {
            return fallback_fonts();
        }
        let parsed = parse_fc_list_output(&String::from_utf8_lossy(&output.stdout));
        if parsed.all.is_empty() {
            fallback_fonts()
        } else {
            parsed
        }
    }
}

/// Lazily enumerates and caches installed OS fonts (DirectWrite on Windows, `fc-list` on Linux).
pub fn list_system_fonts() -> SystemFonts {
    static CACHED_FONTS: OnceLock<SystemFonts> = OnceLock::new();
    CACHED_FONTS
        .get_or_init(platform::list_system_fonts)
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn fake_woff2(len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len];
        let n = len.min(4);
        v[0..n].copy_from_slice(&b"wOF2"[..n]);
        v
    }

    fn fake_ttf(len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len.max(12)];
        v[0..4].copy_from_slice(&[0x00, 0x01, 0x00, 0x00]);
        v
    }

    fn fake_otf(len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len.max(12)];
        v[0..4].copy_from_slice(b"OTTO");
        v
    }

    #[test]
    fn test_list_system_fonts_returns_sanitized_sorted_fonts() {
        let fonts = list_system_fonts();
        assert!(!fonts.all.is_empty(), "expected installed system fonts");
        assert!(
            !fonts.monospace.is_empty(),
            "expected installed monospace fonts"
        );
        for name in &fonts.all {
            assert_eq!(sanitize_font_family(name).as_deref(), Some(name.as_str()));
        }
        for w in fonts.all.windows(2) {
            assert!(
                w[0].to_ascii_lowercase() < w[1].to_ascii_lowercase()
                    || (w[0].eq_ignore_ascii_case(&w[1]) && w[0] < w[1]),
                "not strictly sorted/deduped: {:?} vs {:?}",
                w[0],
                w[1]
            );
        }
    }

    #[test]
    fn test_parse_fc_list_output_dedupes_sorts_and_detects_monospace() {
        let sample = "\
Noto Sans,Noto Sans Regular:
DejaVu Sans Mono:spacing=100
liberation sans:
Liberation Mono:spacing=110
DejaVu Sans Mono:
.Hidden System Font:
JetBrains Mono NL:spacing=100
Bad;Font}:
";
        let parsed = parse_fc_list_output(sample);
        assert_eq!(
            parsed.all,
            vec![
                "DejaVu Sans Mono",
                "JetBrains Mono NL",
                "Liberation Mono",
                "liberation sans",
                "Noto Sans",
                "Noto Sans Regular",
            ]
        );
        assert_eq!(
            parsed.monospace,
            vec!["DejaVu Sans Mono", "JetBrains Mono NL", "Liberation Mono"]
        );
    }

    #[test]
    fn test_sanitize_font_family_and_pref() {
        assert_eq!(
            sanitize_font_family("  Atkinson   Hyperlegible\tNext  "),
            Some("Atkinson Hyperlegible Next".to_string())
        );
        assert_eq!(
            sanitize_font_family("Roboto\u{202E}Bold\u{2066}"),
            Some("RobotoBold".to_string())
        );
        assert_eq!(
            sanitize_font_family(&"あ".repeat(100)),
            Some("あ".repeat(100))
        );
        assert_eq!(sanitize_font_family(&"あ".repeat(101)), None);

        for hostile in [
            "",
            "   ",
            "Arial; background: url(evil)",
            "Arial}",
            "{Arial",
            "Arial\" onclick=x",
            "Arial' + x",
            "Arial<script>",
            "Arial>x",
            "Arial\\x",
            "Arial`x`",
            "Arial/*comment*/",
        ] {
            assert_eq!(
                sanitize_font_family(hostile),
                None,
                "must reject {hostile:?}"
            );
        }

        assert_eq!(sanitize_font_pref(""), "default");
        assert_eq!(sanitize_font_pref("DEFAULT"), "default");
        assert_eq!(sanitize_font_pref("System"), "system");
        assert_eq!(sanitize_font_pref("Inter"), "Inter");
        assert_eq!(sanitize_font_pref("Bad;Font"), "default");
    }

    #[test]
    fn test_detect_font_format_magic_bytes_and_truncation() {
        assert_eq!(
            detect_font_format("woff2", &fake_woff2(48)),
            Some(FontFormat::Woff2)
        );
        assert_eq!(detect_font_format("woff2", &fake_woff2(47)), None);
        assert_eq!(detect_font_format("woff2", b"wOF2"), None);
        assert_eq!(detect_font_format("woff2", &fake_ttf(64)), None);
        assert_eq!(detect_font_format("woff2", b"<svg></svg>"), None);
        assert_eq!(detect_font_format("woff2", &[]), None);

        assert_eq!(
            detect_font_format("ttf", &fake_ttf(12)),
            Some(FontFormat::TrueType)
        );
        let mut apple_ttf = vec![0u8; 12];
        apple_ttf[0..4].copy_from_slice(b"true");
        assert_eq!(
            detect_font_format("ttf", &apple_ttf),
            Some(FontFormat::TrueType)
        );
        assert_eq!(detect_font_format("ttf", &fake_woff2(64)), None);

        assert_eq!(
            detect_font_format("otf", &fake_otf(12)),
            Some(FontFormat::OpenType)
        );
        assert_eq!(
            detect_font_format("otf", &fake_ttf(12)),
            Some(FontFormat::OpenType)
        );
        assert_eq!(detect_font_format("svg", &fake_woff2(64)), None);
        assert_eq!(detect_font_format("eot", &fake_ttf(64)), None);
        assert_eq!(detect_font_format("woff", &fake_woff2(64)), None);
    }

    #[test]
    fn test_infer_face_metadata() {
        assert_eq!(
            infer_face_metadata("Inter[wght]"),
            Some(("Inter".into(), "100 900".into(), "normal".into()))
        );
        assert_eq!(
            infer_face_metadata("Inter-Italic[wght]"),
            Some(("Inter".into(), "100 900".into(), "italic".into()))
        );
        assert_eq!(
            infer_face_metadata("Open-Sans-BoldItalic"),
            Some(("Open-Sans".into(), "700".into(), "italic".into()))
        );
        assert_eq!(
            infer_face_metadata("FiraCode-Regular"),
            Some(("FiraCode".into(), "400".into(), "normal".into()))
        );
        assert_eq!(
            infer_face_metadata("My_Custom_Font-BoldItalic"),
            Some(("My Custom Font".into(), "700".into(), "italic".into()))
        );
        assert_eq!(infer_face_metadata("default"), None);
        assert_eq!(infer_face_metadata("sans-serif"), None);
        assert_eq!(infer_face_metadata("Evil;Font-Bold"), None);
    }

    #[test]
    fn test_user_font_store_app_overrides_shared_and_never_leaks_paths() {
        let tmp = TempDir::new().unwrap();
        let shared = tmp.path().join("Cael").join("fonts");
        let app = tmp.path().join("Cael").join("CaelApp").join("fonts");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        let shared_bytes = fake_woff2(64);
        let mut app_bytes = fake_woff2(80);
        app_bytes[48] = 0xAA;

        std::fs::write(shared.join("MyFace-Regular.woff2"), &shared_bytes).unwrap();
        std::fs::write(app.join("MyFace-Regular.woff2"), &app_bytes).unwrap();
        std::fs::write(shared.join("Bad.svg"), b"<svg/>").unwrap();
        std::fs::write(shared.join("Fake.woff2"), b"not a font at all").unwrap();
        std::fs::write(shared.join("Empty.ttf"), b"").unwrap();
        std::fs::write(shared.join("desktop.ini"), b"ignored").unwrap();

        let store = UserFontStore::new();
        let payload = store.reload(&app, &shared);

        assert_eq!(payload.generation, 1);
        assert_eq!(payload.families, vec!["MyFace"]);
        assert_eq!(payload.faces.len(), 1);
        assert_eq!(payload.faces[0].source, "app");
        assert!(payload.faces[0].url.starts_with(USER_FONT_ROUTE_PREFIX));
        assert_eq!(
            store.get_asset(&payload.faces[0].id).unwrap().0.as_ref(),
            app_bytes.as_slice()
        );
        assert_eq!(
            store.get_asset(&payload.faces[0].id).unwrap().1,
            "font/woff2"
        );

        let json = serde_json::to_string(&payload).unwrap();
        assert!(!json.contains(&tmp.path().to_string_lossy().to_string()));
        assert!(!json.contains("file://"));
        assert!(!json.contains('\u{202E}'));
        assert!(payload.warnings.iter().any(|w| w.file == "shared/Bad.svg"));
        assert!(payload
            .warnings
            .iter()
            .any(|w| w.file == "shared/Fake.woff2"));
        assert!(payload
            .warnings
            .iter()
            .any(|w| w.file == "shared/Empty.ttf"));
        assert!(!payload
            .warnings
            .iter()
            .any(|w| w.file.contains("desktop.ini")));
    }

    #[test]
    fn test_user_font_store_enforces_size_count_and_memory_caps() {
        let tmp = TempDir::new().unwrap();
        let shared = tmp.path().join("Cael").join("fonts");
        let app = tmp.path().join("Cael").join("CaelApp").join("fonts");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        std::fs::write(shared.join("0Big.woff2"), fake_woff2(200)).unwrap();
        std::fs::write(shared.join("A.woff2"), fake_woff2(60)).unwrap();
        std::fs::write(shared.join("B.woff2"), fake_woff2(60)).unwrap();
        std::fs::write(app.join("C.woff2"), fake_woff2(60)).unwrap();
        std::fs::write(app.join("D.woff2"), fake_woff2(60)).unwrap();

        let store = UserFontStore::new();
        let payload = store.reload_with_limits(&app, &shared, 100, 2, 3, 150);
        assert!(payload.faces.len() <= 2);
        assert!(payload
            .warnings
            .iter()
            .any(|w| w.message.contains("size limit")));
    }

    #[test]
    fn test_user_font_store_concurrent_reload_and_stale_id_rejection() {
        let tmp = TempDir::new().unwrap();
        let shared = tmp.path().join("Cael").join("fonts");
        let app = tmp.path().join("Cael").join("CaelApp").join("fonts");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Safe.woff2"), fake_woff2(64)).unwrap();

        let store = Arc::new(UserFontStore::new());
        let first = store.reload(&app, &shared);
        let stale_id = first.faces[0].id.clone();

        let mut handles = Vec::new();
        for _ in 0..4 {
            let s = Arc::clone(&store);
            let a = app.clone();
            let sh = shared.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..15 {
                    let p = s.reload(&a, &sh);
                    if let Some(face) = p.faces.first() {
                        let _ = s.get_asset(&face.id);
                    }
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        assert!(
            store.get_asset(&stale_id).is_none(),
            "stale generation ID must return None after reload"
        );
        let latest = store.snapshot();
        assert_eq!(latest.faces.len(), 1);
        assert!(store.get_asset(&latest.faces[0].id).is_some());
        assert!(store.get_asset("../secret").is_none());
        assert!(store.get_asset("UF-1-0").is_none());
    }
}
