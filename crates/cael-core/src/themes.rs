use crate::AppMeta;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/builtin_themes.rs"));

pub const MAX_USER_CSS_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeInfo {
    pub id: String,
    pub name: String,
    pub is_user: bool,
}

pub fn user_themes_dir(meta: &AppMeta) -> PathBuf {
    meta.themes_dir()
}

pub fn custom_css_path(meta: &AppMeta) -> PathBuf {
    meta.custom_css_path()
}

pub fn sanitize_theme_id(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if clean.is_empty() {
        "default".to_string()
    } else {
        clean
    }
}

pub fn parse_theme_display_name(id: &str, css: &str) -> String {
    for line in css.lines().take(5) {
        let trimmed = line.trim();
        if let Some(inner) = trimmed
            .strip_prefix("/*")
            .and_then(|rest| rest.strip_suffix("*/"))
        {
            if let Some(name) = inner.trim().strip_prefix("@name:") {
                let name = name.trim();
                if !name.is_empty() {
                    return name.to_string();
                }
            }
        }
    }
    id.split(['-', '_'])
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
        .join(" ")
}

pub fn list_themes_with_dir(user_dir: &Path) -> Vec<ThemeInfo> {
    let mut themes: Vec<ThemeInfo> = BUILTIN_THEMES
        .iter()
        .map(|(id, name, _)| ThemeInfo {
            id: (*id).to_string(),
            name: (*name).to_string(),
            is_user: false,
        })
        .collect();

    let mut extra_user: Vec<ThemeInfo> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(user_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_css = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("css"));
            if !is_css || !path.is_file() {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let id = sanitize_theme_id(stem);
            if id.is_empty() {
                continue;
            }
            let css_header = read_header_text(&path, 1024);
            let name = parse_theme_display_name(&id, &css_header);
            if let Some(existing) = themes.iter_mut().find(|t| t.id == id) {
                existing.name = name;
                existing.is_user = true;
            } else if !extra_user.iter().any(|t| t.id == id) {
                extra_user.push(ThemeInfo {
                    id,
                    name,
                    is_user: true,
                });
            }
        }
    }

    extra_user.sort_by(|a, b| a.id.cmp(&b.id));
    themes.extend(extra_user);
    themes
}

type ThemeCacheMap = HashMap<PathBuf, (Instant, Vec<ThemeInfo>)>;
static THEMES_CACHE: OnceLock<Mutex<ThemeCacheMap>> = OnceLock::new();
const THEMES_CACHE_TTL: Duration = Duration::from_secs(5);

pub fn invalidate_themes_cache() {
    if let Some(lock) = THEMES_CACHE.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.clear();
        }
    }
}

pub fn list_themes(meta: &AppMeta) -> Vec<ThemeInfo> {
    let dir = user_themes_dir(meta);
    let lock = THEMES_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = lock.lock() {
        if let Some((ts, cached)) = guard.get(&dir) {
            if ts.elapsed() < THEMES_CACHE_TTL {
                return cached.clone();
            }
        }
    }
    let fresh = list_themes_with_dir(&dir);
    if let Ok(mut guard) = lock.lock() {
        if guard.len() >= 32 {
            guard.retain(|_, (ts, _)| ts.elapsed() < THEMES_CACHE_TTL);
        }
        guard.insert(dir, (Instant::now(), fresh.clone()));
    }
    fresh
}

fn read_header_text(path: &Path, max_bytes: u64) -> String {
    let Ok(file) = std::fs::File::open(path) else {
        return String::new();
    };
    let mut bytes = Vec::new();
    if file.take(max_bytes).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn read_capped_text(path: &Path) -> String {
    read_header_text(path, MAX_USER_CSS_BYTES as u64)
}

pub fn resolve_theme_css_with_dir(id: &str, user_dir: &Path) -> String {
    let clean = sanitize_theme_id(id);
    let user_file = user_dir.join(format!("{clean}.css"));
    if user_file.is_file() {
        let css = read_capped_text(&user_file);
        if !css.is_empty() {
            return css;
        }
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

pub fn resolve_theme_css(meta: &AppMeta, id: &str) -> String {
    resolve_theme_css_with_dir(id, &user_themes_dir(meta))
}

pub fn load_custom_css_from(path: &Path) -> String {
    if !path.is_file() {
        return String::new();
    }
    read_capped_text(path)
}

pub fn load_custom_css(meta: &AppMeta) -> String {
    load_custom_css_from(&custom_css_path(meta))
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
}
