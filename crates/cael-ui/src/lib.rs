//! Embedded zero-build vanilla JS/CSS chrome and accessible HTML helpers for CaelApps.

/// Embedded static web asset served over the application's custom protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    pub bytes: &'static [u8],
    pub mime: &'static str,
}

/// Shared CSS design tokens, accessibility baselines, and `.cael-*` overlay primitives.
pub const BASE_TOKENS_CSS: &str = include_str!("../assets/base-tokens.css");

/// Shared UI chrome stylesheet (toolbar, tab bar, status bar, modals, command palette).
pub const CHROME_CSS: &str = include_str!("../assets/chrome.css");

/// Shared vanilla JS UI chrome (`window.CaelUI`).
pub const CHROME_JS: &str = include_str!("../assets/chrome.js");

/// Shared vanilla JS localization runtime (`window.CaelI18n`).
pub const I18N_JS: &str = include_str!("../assets/i18n.js");

/// Standalone `@font-face` declarations for Atkinson Hyperlegible Next & Mono.
pub const FONTS_CSS: &str = include_str!("../assets/fonts.css");

/// Variable WOFF2 bytes for Atkinson Hyperlegible Next (upright, weights 200-800).
pub const ATKINSON_NEXT_WOFF2: &[u8] =
    include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext-Variable.woff2");

/// Variable WOFF2 bytes for Atkinson Hyperlegible Next (italic, weights 200-800).
pub const ATKINSON_NEXT_ITALIC_WOFF2: &[u8] =
    include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext-Italic-Variable.woff2");

/// Variable WOFF2 bytes for Atkinson Hyperlegible Mono (upright, weights 200-800).
pub const ATKINSON_MONO_WOFF2: &[u8] =
    include_bytes!("../assets/fonts/AtkinsonHyperlegibleMono-Variable.woff2");

/// Variable WOFF2 bytes for Atkinson Hyperlegible Mono (italic, weights 200-800).
pub const ATKINSON_MONO_ITALIC_WOFF2: &[u8] =
    include_bytes!("../assets/fonts/AtkinsonHyperlegibleMono-Italic-Variable.woff2");

/// SIL Open Font License 1.1 text for the bundled Atkinson Hyperlegible fonts.
pub const FONTS_OFL_TXT: &str = include_str!("../assets/fonts/OFL.txt");

/// All bundled font files paired with their relative filenames under `fonts/`.
pub const BUNDLED_FONTS: &[(&str, &[u8])] = &[
    (
        "AtkinsonHyperlegibleNext-Variable.woff2",
        ATKINSON_NEXT_WOFF2,
    ),
    (
        "AtkinsonHyperlegibleNext-Italic-Variable.woff2",
        ATKINSON_NEXT_ITALIC_WOFF2,
    ),
    (
        "AtkinsonHyperlegibleMono-Variable.woff2",
        ATKINSON_MONO_WOFF2,
    ),
    (
        "AtkinsonHyperlegibleMono-Italic-Variable.woff2",
        ATKINSON_MONO_ITALIC_WOFF2,
    ),
];

/// Look up an embedded shared UI asset by custom-protocol request path.
pub fn get_asset(path: &str) -> Option<Asset> {
    let clean = path.split('?').next().unwrap_or(path);
    match clean {
        "/cael/base-tokens.css" => Some(Asset {
            bytes: BASE_TOKENS_CSS.as_bytes(),
            mime: "text/css; charset=utf-8",
        }),
        "/cael/fonts.css" => Some(Asset {
            bytes: FONTS_CSS.as_bytes(),
            mime: "text/css; charset=utf-8",
        }),
        "/cael/chrome.css" => Some(Asset {
            bytes: CHROME_CSS.as_bytes(),
            mime: "text/css; charset=utf-8",
        }),
        "/cael/chrome.js" => Some(Asset {
            bytes: CHROME_JS.as_bytes(),
            mime: "application/javascript; charset=utf-8",
        }),
        "/cael/i18n.js" => Some(Asset {
            bytes: I18N_JS.as_bytes(),
            mime: "application/javascript; charset=utf-8",
        }),
        "/cael/fonts/AtkinsonHyperlegibleNext-Variable.woff2" => Some(Asset {
            bytes: ATKINSON_NEXT_WOFF2,
            mime: "font/woff2",
        }),
        "/cael/fonts/AtkinsonHyperlegibleNext-Italic-Variable.woff2" => Some(Asset {
            bytes: ATKINSON_NEXT_ITALIC_WOFF2,
            mime: "font/woff2",
        }),
        "/cael/fonts/AtkinsonHyperlegibleMono-Variable.woff2" => Some(Asset {
            bytes: ATKINSON_MONO_WOFF2,
            mime: "font/woff2",
        }),
        "/cael/fonts/AtkinsonHyperlegibleMono-Italic-Variable.woff2" => Some(Asset {
            bytes: ATKINSON_MONO_ITALIC_WOFF2,
            mime: "font/woff2",
        }),
        "/cael/fonts/OFL.txt" => Some(Asset {
            bytes: FONTS_OFL_TXT.as_bytes(),
            mime: "text/plain; charset=utf-8",
        }),
        _ => None,
    }
}

fn escape_html_attr_or_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Render the accessible skip-to-content link placed as the first focusable element in `#app-root`.
pub fn render_skip_link_html(target_id: &str, label: &str) -> String {
    let clean_target = target_id.strip_prefix('#').unwrap_or(target_id);
    let escaped_target = escape_html_attr_or_text(clean_target);
    let escaped_label = escape_html_attr_or_text(label);
    format!(
        "<a id=\"skip-link\" class=\"skip-link\" href=\"#{escaped_target}\">{escaped_label}</a>"
    )
}

/// Render the visually hidden polite screen-reader live region (`#sr-announcer`).
pub fn render_sr_announcer_html() -> &'static str {
    "<div id=\"sr-announcer\" class=\"sr-only\" role=\"status\" aria-live=\"polite\" aria-atomic=\"true\"></div>"
}

/// Render the shared overlay and modal mount containers used by `window.CaelUI`.
pub fn render_shared_overlays_html() -> &'static str {
    concat!(
        "<div id=\"popover-root\"></div>\n",
        "<div id=\"context-menu\" class=\"cael-popover hidden\" role=\"menu\" aria-label=\"Context menu\"></div>\n",
        "<div id=\"about-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-labelledby=\"about-modal-title\"></div>\n",
        "<div id=\"prefs-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-labelledby=\"prefs-modal-title\"></div>\n",
        "<div id=\"palette-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-label=\"Command Palette\"></div>\n",
        "<div id=\"app-dialog-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-labelledby=\"app-dialog-title\"></div>"
    )
}

/// Render the shared overlay and modal mount containers with localized ARIA labels.
pub fn render_shared_overlays_html_i18n(context_menu_label: &str, palette_label: &str) -> String {
    let ctx_raw = if context_menu_label.trim().is_empty() {
        "Context menu"
    } else {
        context_menu_label
    };
    let pal_raw = if palette_label.trim().is_empty() {
        "Command Palette"
    } else {
        palette_label
    };
    let ctx_escaped = escape_html_attr_or_text(ctx_raw);
    let pal_escaped = escape_html_attr_or_text(pal_raw);
    format!(
        "<div id=\"popover-root\"></div>\n\
         <div id=\"context-menu\" class=\"cael-popover hidden\" role=\"menu\" aria-label=\"{ctx_escaped}\"></div>\n\
         <div id=\"about-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-labelledby=\"about-modal-title\"></div>\n\
         <div id=\"prefs-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-labelledby=\"prefs-modal-title\"></div>\n\
         <div id=\"palette-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-label=\"{pal_escaped}\"></div>\n\
         <div id=\"app-dialog-modal\" class=\"cael-modal-backdrop hidden\" aria-modal=\"true\" role=\"dialog\" aria-labelledby=\"app-dialog-title\"></div>"
    )
}

fn sanitize_html_lang_attr(lang: &str) -> &str {
    let trimmed = lang.trim();
    if trimmed.is_empty() || trimmed.len() > 35 {
        return "en-US";
    }
    let valid_subtags = trimmed
        .split('-')
        .all(|sub| !sub.is_empty() && sub.bytes().all(|b| b.is_ascii_alphanumeric()));
    if valid_subtags {
        trimmed
    } else {
        "en-US"
    }
}

/// Render the `<html>` root attribute string for theme, contrast, and backdrop blur settings.
pub fn render_html_root_attrs(
    effective_theme: &str,
    theme_mode: &str,
    boost_contrast: bool,
    backdrop_blur: bool,
) -> String {
    let eff = escape_html_attr_or_text(effective_theme);
    let mode = escape_html_attr_or_text(theme_mode);
    let contrast = if boost_contrast { "high" } else { "standard" };
    let blur = if backdrop_blur { "on" } else { "off" };
    format!(
        "lang=\"en\" data-theme=\"{eff}\" data-theme-mode=\"{mode}\" data-contrast=\"{contrast}\" data-backdrop-blur=\"{blur}\""
    )
}

/// Render the `<html>` root attribute string with sanitized `lang` and clamped `dir` (`"ltr"` | `"rtl"`).
pub fn render_html_root_attrs_with_locale(
    lang: &str,
    dir: &str,
    effective_theme: &str,
    theme_mode: &str,
    boost_contrast: bool,
    backdrop_blur: bool,
) -> String {
    let safe_lang = sanitize_html_lang_attr(lang);
    let safe_dir = if dir.trim().eq_ignore_ascii_case("rtl") {
        "rtl"
    } else {
        "ltr"
    };
    let eff = escape_html_attr_or_text(effective_theme);
    let mode = escape_html_attr_or_text(theme_mode);
    let contrast = if boost_contrast { "high" } else { "standard" };
    let blur = if backdrop_blur { "on" } else { "off" };
    format!(
        "lang=\"{safe_lang}\" dir=\"{safe_dir}\" data-theme=\"{eff}\" data-theme-mode=\"{mode}\" data-contrast=\"{contrast}\" data-backdrop-blur=\"{blur}\""
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_asset_lookup() {
        let tokens = get_asset("/cael/base-tokens.css").expect("base-tokens.css missing");
        assert_eq!(tokens.mime, "text/css; charset=utf-8");
        assert_eq!(tokens.bytes, BASE_TOKENS_CSS.as_bytes());
        assert!(!tokens.bytes.is_empty());

        let css = get_asset("/cael/chrome.css?v=123").expect("chrome.css missing");
        assert_eq!(css.mime, "text/css; charset=utf-8");
        assert_eq!(css.bytes, CHROME_CSS.as_bytes());
        assert!(!css.bytes.is_empty());

        let js = get_asset("/cael/chrome.js").expect("chrome.js missing");
        assert_eq!(js.mime, "application/javascript; charset=utf-8");
        assert_eq!(js.bytes, CHROME_JS.as_bytes());
        let js_str = std::str::from_utf8(js.bytes).unwrap();
        assert!(js_str.contains("window.CaelUI"));
        for sym in [
            "ICONS",
            "openMenuPopover",
            "closeMenuPopover",
            "getActivePopover",
            "renderStandardToolbar",
            "renderStandardStatusBar",
            "createVirtualGrid",
            "spinIconButton",
            "buildLanguagePrefsCategory",
            "themeDisplayName",
            "orderThemes",
            "FONT_STACKS",
            "sanitizeFontFamily",
            "resolveFontStack",
            "applyFontPreferences",
            "syncUserFontFaces",
            "buildFontPrefsSection",
        ] {
            assert!(js_str.contains(sym), "missing chrome.js export {sym}");
        }
        assert!(
            js_str.contains("globe:"),
            "missing ICONS.globe in chrome.js"
        );
        let fonts_css = get_asset("/cael/fonts.css").expect("fonts.css missing");
        assert_eq!(fonts_css.mime, "text/css; charset=utf-8");
        let fonts_css_str = std::str::from_utf8(fonts_css.bytes).unwrap();
        assert!(fonts_css_str.contains("Atkinson Hyperlegible Next"));
        assert!(fonts_css_str.contains("Atkinson Hyperlegible Mono"));
        assert!(fonts_css_str.contains("font-display: swap"));

        for (file_name, bytes) in BUNDLED_FONTS {
            assert!(bytes.len() > 10_000, "unexpectedly small font {file_name}");
            assert_eq!(&bytes[..4], b"wOF2", "bad WOFF2 header for {file_name}");
            let asset = get_asset(&format!("/cael/fonts/{file_name}")).expect("font route missing");
            assert_eq!(asset.mime, "font/woff2");
            assert_eq!(asset.bytes, *bytes);
        }

        let ofl = get_asset("/cael/fonts/OFL.txt").expect("OFL.txt missing");
        assert_eq!(ofl.mime, "text/plain; charset=utf-8");
        let ofl_str = std::str::from_utf8(ofl.bytes).unwrap();
        assert!(ofl_str.contains("SIL OPEN FONT LICENSE Version 1.1"));
        assert!(ofl_str.contains("Atkinson Hyperlegible Next Project Authors"));
        assert!(ofl_str.contains("Atkinson Hyperlegible Mono Project Authors"));

        let tokens_str = std::str::from_utf8(tokens.bytes).unwrap();
        assert!(tokens_str.contains("--ui-font:"));
        assert!(tokens_str.contains("--body-font: var(--ui-font);"));
        assert!(tokens_str.contains("--content-font: var(--ui-font);"));
        assert!(tokens_str.contains("--code-font:"));
        let css_str = std::str::from_utf8(css.bytes).unwrap();
        assert!(
            css_str.contains(".prefs-nav-icon"),
            "missing .prefs-nav-icon in chrome.css"
        );

        let i18n = get_asset("/cael/i18n.js?v=1").expect("i18n.js missing");
        assert_eq!(i18n.mime, "application/javascript; charset=utf-8");
        assert_eq!(i18n.bytes, I18N_JS.as_bytes());
        let i18n_str = std::str::from_utf8(i18n.bytes).unwrap();
        assert!(i18n_str.contains("window.CaelI18n"));
        for sym in [
            "init",
            "t",
            "formatNumber",
            "formatPercent",
            "formatDate",
            "formatBytes",
            "formatCurrency",
            "applyDom",
            "getLocale",
            "getDir",
            "onChange",
        ] {
            assert!(i18n_str.contains(sym), "missing i18n.js export {sym}");
        }

        assert!(get_asset("/cael/unknown.js").is_none());
        assert!(get_asset("/viewer.js").is_none());
    }

    #[test]
    fn test_render_html_root_attrs_with_locale_clamps_dir_and_lang() {
        let rtl = render_html_root_attrs_with_locale("ar", "rtl", "dark", "system", true, false);
        assert_eq!(
            rtl,
            "lang=\"ar\" dir=\"rtl\" data-theme=\"dark\" data-theme-mode=\"system\" data-contrast=\"high\" data-backdrop-blur=\"off\""
        );

        let rtl_upper =
            render_html_root_attrs_with_locale("he-IL", "RTL", "light", "light", false, true);
        assert!(rtl_upper.starts_with("lang=\"he-IL\" dir=\"rtl\" "));

        let hostile = render_html_root_attrs_with_locale(
            "en\"><script>",
            "rtl\" onclick=\"alert(1)",
            "dark",
            "system",
            false,
            false,
        );
        assert!(hostile.starts_with("lang=\"en-US\" dir=\"ltr\" "));
        assert!(!hostile.contains("<script>"));
        assert!(!hostile.contains("onclick=\"alert"));

        let bad_lang_cases = [
            "",
            "   ",
            "-en",
            "en-",
            "en--US",
            "ar\u{202E}",
            &"a".repeat(36),
        ];
        for bad in bad_lang_cases {
            let attrs =
                render_html_root_attrs_with_locale(bad, "ltr", "dark", "dark", false, false);
            assert!(
                attrs.starts_with("lang=\"en-US\" dir=\"ltr\" "),
                "expected fallback for bad lang {bad:?}, got {attrs}"
            );
        }
    }

    #[test]
    fn test_render_shared_overlays_html_i18n_escapes_labels() {
        let html = render_shared_overlays_html_i18n("Context \"<menu>&", "Command 'Palette</div >");
        assert!(html.contains("aria-label=\"Context &quot;&lt;menu&gt;&amp;\""));
        assert!(html.contains("aria-label=\"Command &#39;Palette&lt;/div &gt;\""));
        assert!(!html.contains("<menu>"));
        assert!(!html.contains("</div >"));
        for id in [
            "popover-root",
            "context-menu",
            "about-modal",
            "prefs-modal",
            "palette-modal",
            "app-dialog-modal",
        ] {
            assert!(html.contains(&format!("id=\"{id}\"")));
        }

        let fallback = render_shared_overlays_html_i18n("   ", "");
        assert!(fallback.contains("aria-label=\"Context menu\""));
        assert!(fallback.contains("aria-label=\"Command Palette\""));
    }

    #[test]
    fn test_render_skip_link_html_escapes_hostile_input() {
        let clean = render_skip_link_html("#main-pane", "Skip to main content");
        assert_eq!(
            clean,
            "<a id=\"skip-link\" class=\"skip-link\" href=\"#main-pane\">Skip to main content</a>"
        );

        let hostile = render_skip_link_html(
            "main\" onclick=\"alert(1)",
            "<script>alert('xss')</script> & more",
        );
        assert!(!hostile.contains("<script>"));
        assert!(!hostile.contains("onclick=\"alert"));
        assert!(hostile.contains("&quot;"));
        assert!(hostile.contains("&lt;script&gt;"));
        assert!(hostile.contains("&#39;"));
        assert!(hostile.contains("&amp;"));
    }

    #[test]
    fn test_render_html_root_attrs_escapes_hostile_input() {
        let normal = render_html_root_attrs("dark", "system", true, false);
        assert_eq!(
            normal,
            "lang=\"en\" data-theme=\"dark\" data-theme-mode=\"system\" data-contrast=\"high\" data-backdrop-blur=\"off\""
        );

        let hostile =
            render_html_root_attrs("dark\" onload=\"alert(1)", "sys'<script>&", false, true);
        assert!(!hostile.contains("<script>"));
        assert!(!hostile.contains("onload=\"alert"));
        assert!(hostile.contains("data-contrast=\"standard\""));
        assert!(hostile.contains("data-backdrop-blur=\"on\""));
        assert!(hostile.contains("&quot;"));
        assert!(hostile.contains("&#39;"));
        assert!(hostile.contains("&lt;script&gt;"));
        assert!(hostile.contains("&amp;"));
    }

    #[test]
    fn test_render_sr_announcer_and_overlays() {
        let sr = render_sr_announcer_html();
        assert!(sr.contains("id=\"sr-announcer\""));
        assert!(sr.contains("role=\"status\""));
        assert!(sr.contains("aria-live=\"polite\""));
        assert!(sr.contains("aria-atomic=\"true\""));

        let overlays = render_shared_overlays_html();
        for id in [
            "popover-root",
            "context-menu",
            "about-modal",
            "prefs-modal",
            "palette-modal",
            "app-dialog-modal",
        ] {
            assert!(
                overlays.contains(&format!("id=\"{id}\"")),
                "missing overlay id {id}"
            );
        }
        assert!(overlays.contains("aria-modal=\"true\""));
    }

    #[test]
    fn test_chrome_css_stabilizes_theme_and_zoom_buttons() {
        assert!(CHROME_CSS.contains("#btn-theme"));
        assert!(CHROME_CSS.contains("min-width: 84px"));
        assert!(CHROME_CSS.contains("justify-content: center"));
        assert!(CHROME_CSS.contains("#btn-zoom-reset"));
        assert!(CHROME_CSS.contains("min-width: 44px"));
        assert!(CHROME_CSS.contains("tabular-nums"));
    }

    #[test]
    fn test_chrome_js_supports_structured_toolbar_slots() {
        assert!(CHROME_JS.contains("standardActions"));
        assert!(CHROME_JS.contains("secondaryActions"));
        assert!(CHROME_JS.contains("caelSlot"));
    }

    #[test]
    fn test_chrome_css_zero_hardcoded_hex_colors() {
        // Strip CSS /* ... */ comments, then verify no hex color (#RGB..#RRGGBBAA)
        // appears inside any declaration block `{ ... }`.
        let mut no_comments = String::with_capacity(CHROME_CSS.len());
        let mut rest = CHROME_CSS;
        while let Some(start) = rest.find("/*") {
            no_comments.push_str(&rest[..start]);
            if let Some(end) = rest[start + 2..].find("*/") {
                rest = &rest[start + 2 + end + 2..];
            } else {
                rest = "";
                break;
            }
        }
        no_comments.push_str(rest);

        let bytes = no_comments.as_bytes();
        let mut brace_depth = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => {
                    brace_depth += 1;
                    i += 1;
                }
                b'}' => {
                    brace_depth = brace_depth.saturating_sub(1);
                    i += 1;
                }
                b'#' if brace_depth > 0 => {
                    let mut hex_len = 0usize;
                    while i + 1 + hex_len < bytes.len()
                        && bytes[i + 1 + hex_len].is_ascii_hexdigit()
                    {
                        hex_len += 1;
                    }
                    let next_is_ident = i + 1 + hex_len < bytes.len()
                        && (bytes[i + 1 + hex_len].is_ascii_alphanumeric()
                            || bytes[i + 1 + hex_len] == b'-'
                            || bytes[i + 1 + hex_len] == b'_');
                    // Inside a rule block, a `#` followed by 3..=8 hex digits (not an ID selector
                    // inside a nested @media selector) would be a hardcoded hex color.
                    if (3..=8).contains(&hex_len) && !next_is_ident {
                        // Allow `#id` selectors inside `@media ... { #foo { ... } }`:
                        // only flag if we appear inside a property value (a `:` occurred since the last `{` or `;`).
                        let slice_before = &no_comments[..i];
                        let last_delim = slice_before.rfind(['{', ';', '}']).unwrap_or(0);
                        if slice_before[last_delim..].contains(':') {
                            panic!(
                                "Hardcoded hex color found in chrome.css: {}",
                                &no_comments[i..i + 1 + hex_len]
                            );
                        }
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
    }
}
