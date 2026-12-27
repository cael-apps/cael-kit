use crate::storage::{atomic_write_file, open_verified_local_file};
use crate::util::{
    has_ntfs_ads_colon, has_relative_symlink_component, is_symlink_or_reparse_path,
    is_unc_or_device_path_str, strip_bidi_controls, symlink_targets_unc,
};
use crate::AppMeta;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/builtin_themes.rs"));

pub const MAX_USER_CSS_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_USER_THEME_FILES_PER_DIR: usize = 32;
pub const MAX_USER_THEME_FILES_TOTAL: usize = 64;
pub const MAX_USER_THEME_SCANNED_ENTRIES: usize = 256;
pub const MAX_USER_THEME_WARNINGS: usize = 32;
pub const MAX_THEME_ID_LEN: usize = 64;
pub const MAX_THEME_DISPLAY_NAME_CHARS: usize = 64;

const MAX_WARNING_FILE_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeInfo {
    pub id: String,
    pub name: String,
    pub is_user: bool,
}

/// Basename-only warning emitted when a drop-in theme file or folder is skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeWarning {
    pub file: String,
    pub message: String,
}

/// Discovered built-in and drop-in themes plus any non-fatal load warnings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ThemeCatalog {
    pub themes: Vec<ThemeInfo>,
    pub warnings: Vec<ThemeWarning>,
}

pub fn user_themes_dir(meta: &AppMeta) -> PathBuf {
    meta.themes_dir()
}

pub fn shared_themes_dir() -> PathBuf {
    AppMeta::shared_themes_dir()
}

pub fn custom_css_path(meta: &AppMeta) -> PathBuf {
    meta.custom_css_path()
}

/// Validates a theme filename stem as a strict ASCII slug (`1..=64` chars of `[a-z0-9_-]`).
pub fn valid_theme_slug(stem: &str) -> Option<String> {
    let trimmed = stem.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > MAX_THEME_ID_LEN {
        return None;
    }
    if trimmed
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        Some(trimmed)
    } else {
        None
    }
}

pub fn sanitize_theme_id(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(MAX_THEME_ID_LEN)
        .collect();
    if clean.is_empty() {
        "default".to_string()
    } else {
        clean
    }
}

/// Sanitizes a theme display name by stripping BiDi/control characters, collapsing whitespace,
/// and bounding length to [`MAX_THEME_DISPLAY_NAME_CHARS`] Unicode scalar values.
pub fn sanitize_theme_display_name(raw: &str) -> String {
    let stripped = strip_bidi_controls(raw);
    let mut out = String::new();
    let mut count = 0usize;
    let mut last_space = false;
    for ch in stripped.chars() {
        if ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            if last_space || out.is_empty() {
                continue;
            }
            if count >= MAX_THEME_DISPLAY_NAME_CHARS {
                break;
            }
            out.push(' ');
            count += 1;
            last_space = true;
        } else {
            last_space = false;
            if count >= MAX_THEME_DISPLAY_NAME_CHARS {
                break;
            }
            out.push(ch);
            count += 1;
        }
    }
    out.trim_end().to_string()
}

pub fn parse_theme_display_name(id: &str, css: &str) -> String {
    for line in css.lines().take(5) {
        let trimmed = line.trim();
        if let Some(inner) = trimmed
            .strip_prefix("/*")
            .and_then(|rest| rest.strip_suffix("*/"))
        {
            if let Some(name) = inner.trim().strip_prefix("@name:") {
                let clean = sanitize_theme_display_name(name);
                if !clean.is_empty() {
                    return clean;
                }
            }
        }
    }
    let derived = id
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_uppercase().to_string();
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let clean = sanitize_theme_display_name(&derived);
    if clean.is_empty() {
        sanitize_theme_display_name(id)
    } else {
        clean
    }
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

fn push_warning(warnings: &mut Vec<ThemeWarning>, file: String, message: &str) {
    if warnings.len() < MAX_USER_THEME_WARNINGS {
        warnings.push(ThemeWarning {
            file,
            message: message.to_string(),
        });
    }
}

fn is_ignored_theme_dir_file(file_name: &str) -> bool {
    matches!(
        file_name.to_ascii_lowercase().as_str(),
        "desktop.ini" | "thumbs.db" | ".ds_store" | "readme.md"
    )
}

fn tail_base(dir: &Path, tail_levels: usize) -> Option<&Path> {
    let mut cur = dir;
    for _ in 0..tail_levels {
        cur = cur.parent()?;
    }
    Some(cur)
}

fn is_safe_theme_dir_path(dir: &Path, tail_levels: usize) -> bool {
    let dir_str = dir.to_string_lossy();
    if is_unc_or_device_path_str(&dir_str) || has_ntfs_ads_colon(dir) || symlink_targets_unc(dir) {
        return false;
    }
    if let Some(base) = tail_base(dir, tail_levels) {
        if has_relative_symlink_component(base, dir) {
            return false;
        }
    }
    true
}

fn read_verified_capped_css(path: &Path, max_bytes: usize) -> Result<String, &'static str> {
    let file = open_verified_local_file(path).map_err(|_| "Could not safely open theme file.")?;
    let meta = file
        .metadata()
        .map_err(|_| "Could not inspect theme file.")?;
    if !meta.is_file() {
        return Err("Skipped non-regular theme file.");
    }
    let mut bytes = Vec::new();
    let cap = (max_bytes as u64).saturating_add(1);
    file.take(cap)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read theme file.")?;
    if bytes.is_empty() {
        return Err("Skipped empty theme file.");
    }
    if bytes.len() > max_bytes {
        return Err("Skipped theme file exceeding size limit.");
    }
    String::from_utf8(bytes).map_err(|_| "Skipped theme file (invalid UTF-8).")
}

#[allow(clippy::too_many_arguments)]
fn load_user_theme_dir(
    dir: &Path,
    source_label: &str,
    tail_levels: usize,
    max_file_bytes: usize,
    max_files_per_dir: usize,
    max_files_total: usize,
    loaded_total: &mut usize,
    themes: &mut [ThemeInfo],
    extra_user: &mut Vec<ThemeInfo>,
    warnings: &mut Vec<ThemeWarning>,
) {
    if dir.as_os_str().is_empty() {
        return;
    }
    if !is_safe_theme_dir_path(dir, tail_levels) {
        push_warning(
            warnings,
            sanitize_warning_text(source_label, 16),
            "Skipped unsafe themes directory path.",
        );
        return;
    }

    let dir_meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            push_warning(
                warnings,
                sanitize_warning_text(source_label, 16),
                "Could not inspect themes directory.",
            );
            return;
        }
    };
    if is_symlink_or_reparse_path(dir, &dir_meta) || !dir_meta.is_dir() {
        push_warning(
            warnings,
            sanitize_warning_text(source_label, 16),
            "Skipped themes directory (not a regular local directory).",
        );
        return;
    }

    let Ok(read_dir) = std::fs::read_dir(dir) else {
        push_warning(
            warnings,
            sanitize_warning_text(source_label, 16),
            "Could not read themes directory.",
        );
        return;
    };

    let mut entries: Vec<_> = read_dir
        .flatten()
        .take(MAX_USER_THEME_SCANNED_ENTRIES + 1)
        .collect();
    if entries.len() > MAX_USER_THEME_SCANNED_ENTRIES {
        entries.truncate(MAX_USER_THEME_SCANNED_ENTRIES);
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
        if is_ignored_theme_dir_file(&file_name) {
            continue;
        }

        let label = warning_file_label(source_label, &file_name);
        let entry_meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => {
                push_warning(warnings, label, "Could not inspect theme file.");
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
            push_warning(warnings, label, "Skipped non-regular theme file.");
            continue;
        }

        let is_css = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("css"));
        if !is_css {
            push_warning(
                warnings,
                label,
                "Unsupported file extension (allowed: .css).",
            );
            continue;
        }

        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            push_warning(warnings, label, "Invalid theme filename.");
            continue;
        };
        let Some(id) = valid_theme_slug(stem) else {
            push_warning(
                warnings,
                label,
                "Invalid theme filename (use 1-64 ASCII letters, digits, '-' or '_').",
            );
            continue;
        };

        if loaded_in_dir >= max_files_per_dir {
            push_warning(
                warnings,
                sanitize_warning_text(source_label, 16),
                "Stopped loading after per-folder theme file limit.",
            );
            break;
        }
        if *loaded_total >= max_files_total {
            push_warning(
                warnings,
                sanitize_warning_text(source_label, 16),
                "Stopped loading after total theme file limit.",
            );
            break;
        }

        let css = match read_verified_capped_css(&path, max_file_bytes) {
            Ok(c) => c,
            Err(msg) => {
                push_warning(warnings, label, msg);
                continue;
            }
        };

        let name = parse_theme_display_name(&id, &css);
        if let Some(existing) = themes.iter_mut().find(|t| t.id == id) {
            existing.name = name;
            existing.is_user = true;
        } else if let Some(existing) = extra_user.iter_mut().find(|t| t.id == id) {
            existing.name = name;
            existing.is_user = true;
        } else {
            extra_user.push(ThemeInfo {
                id,
                name,
                is_user: true,
            });
        }
        loaded_in_dir += 1;
        *loaded_total += 1;
    }
}

fn load_themes_with_limits(
    app_dir: &Path,
    shared_dir: &Path,
    max_file_bytes: usize,
    max_files_per_dir: usize,
    max_files_total: usize,
) -> ThemeCatalog {
    let mut themes: Vec<ThemeInfo> = BUILTIN_THEMES
        .iter()
        .map(|(id, name, _)| ThemeInfo {
            id: (*id).to_string(),
            name: (*name).to_string(),
            is_user: false,
        })
        .collect();
    let mut extra_user = Vec::new();
    let mut warnings = Vec::new();
    let mut loaded_total = 0usize;

    load_user_theme_dir(
        shared_dir,
        "shared",
        2,
        max_file_bytes,
        max_files_per_dir,
        max_files_total,
        &mut loaded_total,
        &mut themes,
        &mut extra_user,
        &mut warnings,
    );
    load_user_theme_dir(
        app_dir,
        "app",
        3,
        max_file_bytes,
        max_files_per_dir,
        max_files_total,
        &mut loaded_total,
        &mut themes,
        &mut extra_user,
        &mut warnings,
    );

    extra_user.sort_by(|a, b| a.id.cmp(&b.id));
    themes.extend(extra_user);
    ThemeCatalog { themes, warnings }
}

/// Loads built-in and drop-in themes from `shared_dir` and `app_dir` (`app_dir` overrides
/// `shared_dir`, and both override built-in themes).
pub fn load_themes_with_dirs(app_dir: &Path, shared_dir: &Path) -> ThemeCatalog {
    load_themes_with_limits(
        app_dir,
        shared_dir,
        MAX_USER_CSS_BYTES,
        MAX_USER_THEME_FILES_PER_DIR,
        MAX_USER_THEME_FILES_TOTAL,
    )
}

pub fn list_themes_with_dir(user_dir: &Path) -> Vec<ThemeInfo> {
    load_themes_with_dirs(user_dir, Path::new("")).themes
}

type ThemeCacheMap = HashMap<(PathBuf, PathBuf), (Instant, ThemeCatalog)>;
static THEMES_CACHE: OnceLock<Mutex<ThemeCacheMap>> = OnceLock::new();
const THEMES_CACHE_TTL: Duration = Duration::from_secs(5);

pub fn invalidate_themes_cache() {
    if let Some(lock) = THEMES_CACHE.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.clear();
        }
    }
}

pub fn load_themes(meta: &AppMeta) -> ThemeCatalog {
    let app_dir = user_themes_dir(meta);
    let shared_dir = shared_themes_dir();
    let key = (app_dir.clone(), shared_dir.clone());
    let lock = THEMES_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = lock.lock() {
        if let Some((ts, cached)) = guard.get(&key) {
            if ts.elapsed() < THEMES_CACHE_TTL {
                return cached.clone();
            }
        }
    }
    let fresh = load_themes_with_dirs(&app_dir, &shared_dir);
    if let Ok(mut guard) = lock.lock() {
        if guard.len() >= 32 {
            guard.retain(|_, (ts, _)| ts.elapsed() < THEMES_CACHE_TTL);
        }
        guard.insert(key, (Instant::now(), fresh.clone()));
    }
    fresh
}

pub fn list_themes(meta: &AppMeta) -> Vec<ThemeInfo> {
    load_themes(meta).themes
}

fn try_read_theme_in_dir(dir: &Path, tail_levels: usize, clean_id: &str) -> Option<String> {
    if dir.as_os_str().is_empty() || !is_safe_theme_dir_path(dir, tail_levels) {
        return None;
    }
    let dir_meta = std::fs::symlink_metadata(dir).ok()?;
    if is_symlink_or_reparse_path(dir, &dir_meta) || !dir_meta.is_dir() {
        return None;
    }
    let candidate = dir.join(format!("{clean_id}.css"));
    let entry_meta = std::fs::symlink_metadata(&candidate).ok()?;
    if is_symlink_or_reparse_path(&candidate, &entry_meta) || !entry_meta.is_file() {
        return None;
    }
    read_verified_capped_css(&candidate, MAX_USER_CSS_BYTES).ok()
}

pub fn resolve_theme_css_with_dirs(id: &str, app_dir: &Path, shared_dir: &Path) -> String {
    let clean = sanitize_theme_id(id);
    if let Some(css) = try_read_theme_in_dir(app_dir, 3, &clean) {
        return css;
    }
    if let Some(css) = try_read_theme_in_dir(shared_dir, 2, &clean) {
        return css;
    }
    if let Some((_, _, css)) = BUILTIN_THEMES.iter().find(|(bid, _, _)| *bid == clean) {
        return (*css).to_string();
    }
    BUILTIN_THEMES
        .iter()
        .find(|(bid, _, _)| *bid == "default")
        .map(|(_, _, css)| (*css).to_string())
        .unwrap_or_default()
}

pub fn resolve_theme_css_with_dir(id: &str, user_dir: &Path) -> String {
    resolve_theme_css_with_dirs(id, user_dir, Path::new(""))
}

pub fn resolve_theme_css(meta: &AppMeta, id: &str) -> String {
    resolve_theme_css_with_dirs(id, &user_themes_dir(meta), &shared_themes_dir())
}

pub fn load_custom_css_from(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return String::new();
    }
    let path_str = path.to_string_lossy();
    if is_unc_or_device_path_str(&path_str) || has_ntfs_ads_colon(path) || symlink_targets_unc(path)
    {
        return String::new();
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return String::new();
    };
    if is_symlink_or_reparse_path(path, &meta) || !meta.is_file() {
        return String::new();
    }
    read_verified_capped_css(path, MAX_USER_CSS_BYTES).unwrap_or_default()
}

pub fn load_custom_css(meta: &AppMeta) -> String {
    load_custom_css_from(&custom_css_path(meta))
}

/// Formats an exported theme `.css` file with a safe `(Custom)` `@name:` header and suggested
/// filename (`<id>-custom.css`).
pub fn format_exported_theme_css(id: &str, css: &str) -> (String, String) {
    let clean = sanitize_theme_id(id);
    let suggested = if clean.ends_with("-custom") {
        format!("{clean}.css")
    } else {
        format!("{clean}-custom.css")
    };

    let base_name = parse_theme_display_name(&clean, css);
    let export_name = if base_name.to_ascii_lowercase().ends_with("(custom)") {
        base_name
    } else {
        let candidate = format!("{base_name} (Custom)");
        sanitize_theme_display_name(&candidate)
    };
    let header_line = format!("/* @name: {export_name} */");

    let mut lines: Vec<String> = css.lines().map(str::to_string).collect();
    let mut replaced = false;
    for line in lines.iter_mut().take(5) {
        let trimmed = line.trim();
        if let Some(inner) = trimmed
            .strip_prefix("/*")
            .and_then(|rest| rest.strip_suffix("*/"))
        {
            if inner.trim().starts_with("@name:") {
                *line = header_line.clone();
                replaced = true;
                break;
            }
        }
    }

    let out_css = if replaced {
        let mut joined = lines.join("\n");
        if css.ends_with('\n') {
            joined.push('\n');
        }
        joined
    } else {
        let mut prefixed = format!("{header_line}\n\n{css}");
        if !prefixed.ends_with('\n') {
            prefixed.push('\n');
        }
        prefixed
    };
    (suggested, out_css)
}

/// Resolves the active theme (app/shared/built-in) and prepares a copy ready for export.
pub fn build_export_theme_css(meta: &AppMeta, active_theme_id: &str) -> (String, String) {
    let css = resolve_theme_css(meta, active_theme_id);
    format_exported_theme_css(active_theme_id, &css)
}

/// Atomically writes an exported theme `.css` file with pre-open path validation and size cap.
pub fn write_exported_theme_atomic(target: &Path, css: &str) -> Result<(), String> {
    atomic_write_file(target, None, css.as_bytes(), MAX_USER_CSS_BYTES as u64)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn neutralize_style_close(css: &str) -> String {
    let lower = css.to_ascii_lowercase();
    let needle = "</style";
    if !lower.contains(needle) {
        return css.to_string();
    }
    let mut out = String::with_capacity(css.len() + 8);
    let mut last = 0;
    for (idx, _) in lower.match_indices(needle) {
        out.push_str(&css[last..idx]);
        out.push_str(r"<\/style");
        last = idx + needle.len();
    }
    out.push_str(&css[last..]);
    out
}

pub fn parse_hex_rgb(raw: &str) -> Option<(u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some((r, g, b))
    } else if hex.len() == 3 {
        let r1 = u8::from_str_radix(&hex[0..1], 16).ok()?;
        let g1 = u8::from_str_radix(&hex[1..2], 16).ok()?;
        let b1 = u8::from_str_radix(&hex[2..3], 16).ok()?;
        Some((r1 * 17, g1 * 17, b1 * 17))
    } else {
        None
    }
}

pub fn parse_hex_colorref(raw: &str) -> Option<u32> {
    let (r, g, b) = parse_hex_rgb(raw)?;
    Some(((b as u32) << 16) | ((g as u32) << 8) | (r as u32))
}

fn skip_css_comment(bytes: &[u8], i: usize) -> Option<usize> {
    if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
        let mut j = i + 2;
        while j + 1 < bytes.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
            j += 1;
        }
        return Some((j + 2).min(bytes.len()));
    }
    None
}

fn skip_css_string(s: &str, i: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let quote = bytes[i];
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let mut j = i + 1;
    while j < bytes.len() {
        if bytes[j] == b'\\' {
            j += 1;
            if j < bytes.len() {
                let ch = s[j..].chars().next().unwrap();
                j += ch.len_utf8();
            }
            continue;
        }
        if bytes[j] == quote {
            return Some(j + 1);
        }
        let ch = s[j..].chars().next().unwrap();
        j += ch.len_utf8();
    }
    Some(bytes.len())
}

fn strip_css_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(next) = skip_css_comment(bytes, i) {
            i = next;
            out.push(' ');
        } else if let Some(next) = skip_css_string(input, i) {
            out.push_str(&input[i..next]);
            i = next;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn find_matching_brace(after_open: &str) -> Option<usize> {
    let bytes = after_open.as_bytes();
    let mut depth = 1usize;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(next) = skip_css_comment(bytes, i) {
            i = next;
            continue;
        }
        if let Some(next) = skip_css_string(after_open, i) {
            i = next;
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
            i += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
            i += 1;
        } else {
            let ch = after_open[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
    }
    None
}

/// Extracts the body of the `html[data-theme="light"]` or `html[data-theme="dark"]` block,
/// ignoring CSS comments (including braces inside comments before or inside the rule body)
/// and quoted strings, while supporting nested braces.
pub fn find_theme_block(theme_css: &str, dark: bool) -> Option<&str> {
    let needle = if dark {
        "data-theme=\"dark\""
    } else {
        "data-theme=\"light\""
    };
    let bytes = theme_css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(next) = skip_css_comment(bytes, i) {
            i = next;
            continue;
        }
        if theme_css[i..].starts_with(needle) {
            let mut j = i + needle.len();
            let mut hit_sep = false;
            while j < bytes.len() {
                if let Some(next) = skip_css_comment(bytes, j) {
                    j = next;
                    continue;
                }
                if let Some(next) = skip_css_string(theme_css, j) {
                    j = next;
                    continue;
                }
                if bytes[j] == b'{' {
                    let rest = &theme_css[j + 1..];
                    let close = find_matching_brace(rest)?;
                    return Some(&rest[..close]);
                }
                if bytes[j] == b';' || bytes[j] == b'}' {
                    hit_sep = true;
                    break;
                }
                let ch = theme_css[j..].chars().next().unwrap();
                j += ch.len_utf8();
            }
            if !hit_sep {
                return None;
            }
            i = j + 1;
            continue;
        }
        if let Some(next) = skip_css_string(theme_css, i) {
            i = next;
            continue;
        }
        let ch = theme_css[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    None
}

/// Finds the value of a CSS custom property (`--name`) inside a declaration block,
/// ignoring CSS comments.
pub fn find_css_var_in_block(block: &str, var_name: &str) -> Option<String> {
    let clean = strip_css_comments(block);
    for decl in clean.split(';') {
        if let Some((lhs, rhs)) = decl.split_once(':') {
            if lhs.trim() == var_name {
                let value = rhs.trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

pub fn extract_theme_bg_rgb(theme_css: &str, dark: bool) -> (u8, u8, u8) {
    let fallback = if dark { (0, 0, 0) } else { (255, 255, 255) };
    let Some(block) = find_theme_block(theme_css, dark) else {
        return fallback;
    };
    find_css_var_in_block(block, "--bg")
        .and_then(|v| parse_hex_rgb(&v))
        .unwrap_or(fallback)
}

pub fn extract_theme_titlebar_colors(theme_css: &str, dark: bool) -> (Option<u32>, Option<u32>) {
    let Some(block) = find_theme_block(theme_css, dark) else {
        return (None, None);
    };
    let bg = find_css_var_in_block(block, "--bg-toolbar")
        .or_else(|| find_css_var_in_block(block, "--bg"))
        .and_then(|v| parse_hex_colorref(&v));
    let fg = find_css_var_in_block(block, "--text").and_then(|v| parse_hex_colorref(&v));
    (bg, fg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const MINIMAL_CSS: &str = r#"html[data-theme="light"] { --bg: #ffffff; }
html[data-theme="dark"] { --bg: #000000; }"#;

    #[test]
    fn test_builtin_themes_discovered_with_default_first() {
        let dir = TempDir::new().unwrap();
        let list = list_themes_with_dir(dir.path());
        assert_eq!(list.len(), 12);
        assert_eq!(list[0].id, "default");
        assert_eq!(list[0].name, "Default");
        assert!(!list[0].is_user);
    }

    #[test]
    fn test_comment_safe_theme_block_extraction() {
        let css = r#"
/* data-theme="dark" { --bg: #123456; } */
html[data-theme="dark"] {
  /* --bg: #999999; */
  --bg: #0a0b0c;
  --bg-toolbar: #111213;
  --text: #f0f0f0;
}
"#;
        assert_eq!(extract_theme_bg_rgb(css, true), (0x0a, 0x0b, 0x0c));
        assert_eq!(
            extract_theme_titlebar_colors(css, true),
            (Some(0x00131211), Some(0x00f0f0f0))
        );
    }

    #[test]
    fn test_shared_and_app_theme_precedence_and_builtin_override() {
        let tmp = TempDir::new().unwrap();
        let shared = tmp.path().join("Cael").join("themes");
        let app = tmp.path().join("Cael").join("CaelApp").join("themes");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        std::fs::write(
            shared.join("ocean.css"),
            "/* @name: Ocean Shared */\nhtml[data-theme=\"light\"] { --bg: #111111; }\n",
        )
        .unwrap();
        std::fs::write(
            app.join("ocean.css"),
            "/* @name: Ocean App */\nhtml[data-theme=\"light\"] { --bg: #222222; }\n",
        )
        .unwrap();
        std::fs::write(
            shared.join("nord.css"),
            "/* @name: Nord Shared */\nhtml[data-theme=\"light\"] { --bg: #333333; }\n",
        )
        .unwrap();
        std::fs::write(
            shared.join("shared-only.css"),
            "/* @name: Shared Only */\nhtml[data-theme=\"light\"] { --bg: #444444; }\n",
        )
        .unwrap();

        let catalog = load_themes_with_dirs(&app, &shared);
        assert!(catalog.warnings.is_empty(), "{:?}", catalog.warnings);

        let ocean = catalog.themes.iter().find(|t| t.id == "ocean").unwrap();
        assert_eq!(ocean.name, "Ocean App");
        assert!(ocean.is_user);
        assert!(resolve_theme_css_with_dirs("ocean", &app, &shared).contains("#222222"));

        let nord = catalog.themes.iter().find(|t| t.id == "nord").unwrap();
        assert_eq!(nord.name, "Nord Shared");
        assert!(nord.is_user);
        assert!(resolve_theme_css_with_dirs("nord", &app, &shared).contains("#333333"));

        let shared_only = catalog
            .themes
            .iter()
            .find(|t| t.id == "shared-only")
            .unwrap();
        assert_eq!(shared_only.name, "Shared Only");
        assert!(resolve_theme_css_with_dirs("shared-only", &app, &shared).contains("#444444"));
    }

    #[test]
    fn test_hostile_theme_files_emit_bidi_free_basename_warnings() {
        let tmp = TempDir::new().unwrap();
        let shared = tmp.path().join("Cael").join("themes");
        let app = tmp.path().join("Cael").join("CaelApp").join("themes");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        // Ignored OS / doc files
        std::fs::write(shared.join("desktop.ini"), "ignored").unwrap();
        std::fs::write(shared.join("README.md"), "# Theme notes").unwrap();

        // Hostile / invalid files
        std::fs::write(shared.join("Bad.txt"), MINIMAL_CSS).unwrap();
        std::fs::write(shared.join("bad.slug.css"), MINIMAL_CSS).unwrap();
        std::fs::write(shared.join("empty.css"), "").unwrap();
        std::fs::write(shared.join("invalid-utf8.css"), [0xff, 0xfe, 0xfd]).unwrap();
        std::fs::write(
            app.join("bidi-name.css"),
            "/* @name: \u{202E}Evil\u{2066}\x07 Theme */\nhtml[data-theme=\"light\"] { --bg: #ffffff; }\n",
        )
        .unwrap();

        let catalog = load_themes_with_dirs(&app, &shared);
        let json = serde_json::to_string(&catalog).unwrap();
        assert!(!json.contains(&tmp.path().to_string_lossy().to_string()));
        assert!(!json.contains('\u{202E}'));
        assert!(!json.contains('\u{2066}'));
        assert!(catalog.warnings.iter().any(|w| w.file == "shared/Bad.txt"));
        assert!(catalog
            .warnings
            .iter()
            .any(|w| w.file == "shared/bad.slug.css"));
        assert!(catalog
            .warnings
            .iter()
            .any(|w| w.file == "shared/empty.css"));
        assert!(catalog
            .warnings
            .iter()
            .any(|w| w.file == "shared/invalid-utf8.css"));
        assert!(!catalog
            .warnings
            .iter()
            .any(|w| w.file.contains("README.md") || w.file.contains("desktop.ini")));

        let bidi = catalog.themes.iter().find(|t| t.id == "bidi-name").unwrap();
        assert_eq!(bidi.name, "Evil Theme");
    }

    #[test]
    fn test_theme_size_and_count_caps() {
        let tmp = TempDir::new().unwrap();
        let shared = tmp.path().join("Cael").join("themes");
        let app = tmp.path().join("Cael").join("CaelApp").join("themes");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        std::fs::write(shared.join("big.css"), "a".repeat(250)).unwrap();
        std::fs::write(shared.join("t1.css"), MINIMAL_CSS).unwrap();
        std::fs::write(shared.join("t2.css"), MINIMAL_CSS).unwrap();
        std::fs::write(app.join("t3.css"), MINIMAL_CSS).unwrap();

        let catalog = load_themes_with_limits(&app, &shared, 200, 1, 2);
        let user_count = catalog.themes.iter().filter(|t| t.is_user).count();
        assert_eq!(user_count, 2);
        assert!(catalog
            .warnings
            .iter()
            .any(|w| w.message.contains("size limit")));
        assert!(catalog
            .warnings
            .iter()
            .any(|w| w.message.contains("per-folder")));
    }

    #[test]
    fn test_unc_device_and_ads_paths_rejected() {
        let bad_paths = [
            Path::new(r"\\server\share\Cael\themes"),
            Path::new(r"//server/share/Cael/themes"),
            Path::new(r"\\.\pipe\themes"),
            Path::new(r"C:\safe\Cael\themes:stream"),
        ];
        for bad in bad_paths {
            let catalog = load_themes_with_dirs(bad, Path::new(""));
            assert!(!catalog.warnings.is_empty());
            assert!(load_custom_css_from(bad).is_empty());
        }
        let fallback = resolve_theme_css_with_dirs("default", bad_paths[0], Path::new(""));
        assert!(fallback.contains("data-theme=\"light\""));
    }

    #[cfg(unix)]
    #[test]
    fn test_unix_symlink_theme_and_dir_rejected() {
        let tmp = TempDir::new().unwrap();
        let target_file = tmp.path().join("secret.css");
        std::fs::write(&target_file, MINIMAL_CSS).unwrap();
        let real_dir = tmp.path().join("real");
        std::fs::create_dir_all(&real_dir).unwrap();

        let app = tmp.path().join("Cael").join("CaelApp").join("themes");
        std::fs::create_dir_all(&app).unwrap();
        std::os::unix::fs::symlink(&target_file, app.join("linked.css")).unwrap();

        let shared_link = tmp.path().join("Cael").join("themes");
        std::fs::create_dir_all(shared_link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real_dir, &shared_link).unwrap();

        let catalog = load_themes_with_dirs(&app, &shared_link);
        assert!(catalog.themes.iter().all(|t| t.id != "linked"));
        assert!(catalog.warnings.iter().any(|w| w.file == "app/linked.css"));
        assert!(catalog.warnings.iter().any(|w| w.file == "shared"));
        assert!(load_custom_css_from(&app.join("linked.css")).is_empty());
    }

    #[test]
    fn test_export_theme_format_and_atomic_write() {
        let (name, css) = format_exported_theme_css("nord", "/* @name: Nord */\nhtml {}");
        assert_eq!(name, "nord-custom.css");
        assert!(css.starts_with("/* @name: Nord (Custom) */\n"));

        let (name2, css2) = format_exported_theme_css("my-custom", "html {}");
        assert_eq!(name2, "my-custom.css");
        assert!(css2.starts_with("/* @name: My Custom (Custom) */\n\n"));

        let tmp = TempDir::new().unwrap();
        let out_path = tmp.path().join(&name);
        write_exported_theme_atomic(&out_path, &css).unwrap();
        assert_eq!(std::fs::read_to_string(&out_path).unwrap(), css);
    }
}
