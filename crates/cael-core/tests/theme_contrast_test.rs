//! WCAG 2.1 AA theme integrity test for `cael-core` validating both
//! `crates/cael-core/themes/*.css` on disk and the embedded `BUILTIN_THEMES`.

use cael_core::themes::{
    find_css_var_in_block, find_theme_block, parse_hex_colorref, parse_hex_rgb,
    parse_theme_display_name, BUILTIN_THEMES,
};
use std::fs;
use std::path::Path;

pub const REQUIRED_VARS: &[&str] = &[
    "--bg",
    "--bg-elevated",
    "--bg-toolbar",
    "--bg-hover",
    "--bg-active",
    "--text",
    "--text-muted",
    "--border",
    "--border-muted",
    "--accent",
    "--accent-fg",
    "--code-bg",
    "--inline-code-bg",
    "--quote-border",
    "--table-alt",
    "--shadow",
    "--find-bg",
    "--find-active-bg",
    "--find-active-fg",
    "--alert-note",
    "--alert-tip",
    "--alert-important",
    "--alert-warning",
    "--alert-caution",
    "--scrollbar-track",
    "--scrollbar-thumb",
    "--scrollbar-thumb-hover",
];

fn strip_css_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 < bytes.len() {
                i += 2;
            } else {
                i = bytes.len();
            }
            out.push(' ');
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn srgb_luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let channel = |v: u8| {
        let c = v as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

fn wcag_contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let l1 = srgb_luminance(a);
    let l2 = srgb_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn extract_titlebar_colors(css: &str, dark: bool) -> (Option<u32>, Option<u32>) {
    let Some(block) = find_theme_block(css, dark) else {
        return (None, None);
    };
    let bg = find_css_var_in_block(block, "--bg-toolbar")
        .or_else(|| find_css_var_in_block(block, "--bg"))
        .and_then(|v| parse_hex_colorref(&v));
    let fg = find_css_var_in_block(block, "--text").and_then(|v| parse_hex_colorref(&v));
    (bg, fg)
}

pub fn validate_theme_css(id: &str, name: &str, css: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err("theme id is empty".to_string());
    }
    if name.trim().is_empty() {
        return Err(format!("empty name for theme {id}"));
    }

    let stripped = strip_css_comments(css);
    let mut depth = 0i32;
    let mut blocks = 0usize;
    for ch in stripped.chars() {
        if ch == '{' {
            depth += 1;
            blocks += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth < 0 {
                return Err(format!("unbalanced closing brace in theme {id}"));
            }
        }
    }
    if depth != 0 {
        return Err(format!("unbalanced braces in theme {id}"));
    }
    if blocks < 2 {
        return Err(format!("expected light and dark blocks in theme {id}"));
    }

    let light_block =
        find_theme_block(css, false).ok_or_else(|| format!("theme {id} missing light block"))?;
    let dark_block =
        find_theme_block(css, true).ok_or_else(|| format!("theme {id} missing dark block"))?;

    for var in REQUIRED_VARS {
        if find_css_var_in_block(light_block, var).is_none() {
            return Err(format!("theme {id} light block missing {var}"));
        }
        if find_css_var_in_block(dark_block, var).is_none() {
            return Err(format!("theme {id} dark block missing {var}"));
        }
    }

    let (l_bg, l_fg) = extract_titlebar_colors(css, false);
    if l_bg.is_none() || l_fg.is_none() {
        return Err(format!("theme {id} light titlebar colors invalid"));
    }
    let (d_bg, d_fg) = extract_titlebar_colors(css, true);
    if d_bg.is_none() || d_fg.is_none() {
        return Err(format!("theme {id} dark titlebar colors invalid"));
    }

    for (mode, block) in [("light", light_block), ("dark", dark_block)] {
        let hex = |var: &str| -> Result<(u8, u8, u8), String> {
            let raw = find_css_var_in_block(block, var)
                .ok_or_else(|| format!("theme {id} {mode} missing {var}"))?;
            parse_hex_rgb(&raw).ok_or_else(|| format!("theme {id} {mode} invalid hex {var}={raw}"))
        };

        let bg = hex("--bg")?;
        let bg_elev = hex("--bg-elevated")?;
        let bg_tb = hex("--bg-toolbar")?;
        let text = hex("--text")?;
        let muted = hex("--text-muted")?;
        let accent = hex("--accent")?;
        let accent_fg = hex("--accent-fg")?;
        let alert_tip = hex("--alert-tip")?;
        let alert_warn = hex("--alert-warning")?;
        let alert_caution = hex("--alert-caution")?;

        for (label, fg_c, bg_c) in [
            ("text/bg", text, bg),
            ("text/bg-toolbar", text, bg_tb),
            ("text-muted/bg", muted, bg),
            ("text-muted/bg-elevated", muted, bg_elev),
            ("text-muted/bg-toolbar", muted, bg_tb),
            ("accent/bg", accent, bg),
            ("accent-fg/accent", accent_fg, accent),
            ("alert-warning/bg-toolbar", alert_warn, bg_tb),
            ("alert-tip/bg-elevated", alert_tip, bg_elev),
            ("alert-caution/bg-elevated", alert_caution, bg_elev),
        ] {
            let ratio = wcag_contrast_ratio(fg_c, bg_c);
            if ratio < 4.5 {
                return Err(format!(
                    "theme {id} {mode} {label} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                ));
            }
        }

        if id == "high-contrast" {
            let find_bg = hex("--find-bg")?;
            let find_ratio = wcag_contrast_ratio(text, find_bg);
            if find_ratio < 4.5 {
                return Err(format!(
                    "high-contrast {mode} text/find-bg contrast {find_ratio:.2}:1 is below WCAG AA 4.5:1"
                ));
            }
        }
    }

    Ok(())
}

fn validate_themes_dir(dir: &Path) -> Result<usize, Vec<String>> {
    let entries = fs::read_dir(dir)
        .map_err(|e| vec![format!("failed to read themes dir {}: {e}", dir.display())])?;

    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_css = path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("css"));
        if is_css {
            paths.push(path);
        }
    }
    paths.sort();

    if paths.is_empty() {
        return Err(vec![format!(
            "no .css theme files found in {}",
            dir.display()
        )]);
    }

    let mut errors = Vec::new();
    let mut saw_default = false;
    let mut count = 0usize;

    for path in paths {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let id: String = stem
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if id == "default" {
            saw_default = true;
        }
        let css = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                errors.push(format!("failed to read {}: {e}", path.display()));
                continue;
            }
        };
        let name = parse_theme_display_name(&id, &css);
        if let Err(err) = validate_theme_css(&id, &name, &css) {
            errors.push(err);
        } else {
            count += 1;
        }
    }

    if !saw_default {
        errors.push("required default.css theme is missing".to_string());
    }

    if errors.is_empty() {
        Ok(count)
    } else {
        Err(errors)
    }
}

#[test]
fn test_themes_dir_and_builtin_themes_pass_wcag_aa() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("themes");
    let count = validate_themes_dir(&dir)
        .unwrap_or_else(|errs| panic!("themes dir validation failed:\n{}", errs.join("\n")));
    assert_eq!(count, 12, "expected all 12 canonical themes on disk");

    assert_eq!(BUILTIN_THEMES.len(), 12);
    assert_eq!(BUILTIN_THEMES[0].0, "default");
    assert_eq!(BUILTIN_THEMES[0].1, "Default");

    for &(id, name, css) in BUILTIN_THEMES {
        validate_theme_css(id, name, css)
            .unwrap_or_else(|err| panic!("BUILTIN_THEMES validation failed for {id}: {err}"));
    }
}
