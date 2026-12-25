use cael_core::{themes, AppMeta};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

pub fn effective_dark(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => system_dark,
    }
}

pub fn effective_theme_str(mode: ThemeMode, system_dark: bool) -> &'static str {
    if effective_dark(mode, system_dark) {
        "dark"
    } else {
        "light"
    }
}

#[cfg(target_os = "windows")]
pub fn to_wry_theme(mode: ThemeMode) -> wry::Theme {
    match mode {
        ThemeMode::Light => wry::Theme::Light,
        ThemeMode::Dark => wry::Theme::Dark,
        ThemeMode::System => wry::Theme::Auto,
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::sync::Mutex;
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMWA_CAPTION_COLOR,
        DWMWA_COLOR_DEFAULT, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DWM_SYSTEMBACKDROP_TYPE,
    };
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, InvalidateRect, HGDIOBJ};
    use windows::Win32::UI::WindowsAndMessaging::{SetClassLongPtrW, GCLP_HBRBACKGROUND};

    static CUSTOM_BG_BRUSH: Mutex<isize> = Mutex::new(0);

    pub fn set_titlebar_dark_mode(hwnd: isize, dark: bool) {
        if hwnd == 0 {
            return;
        }
        let val: i32 = if dark { 1 } else { 0 };
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        unsafe {
            let res = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &val as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
            if res.is_err() {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(19),
                    &val as *const i32 as *const _,
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }

    pub fn set_mica_backdrop(hwnd: isize, enabled: bool) {
        if hwnd == 0 {
            return;
        }
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        let backdrop: DWM_SYSTEMBACKDROP_TYPE = if enabled {
            DWMSBT_MAINWINDOW
        } else {
            DWMSBT_NONE
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const DWM_SYSTEMBACKDROP_TYPE as *const _,
                std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            );
        }
    }

    pub fn set_titlebar_colors(hwnd: isize, caption_bgr: Option<u32>, text_bgr: Option<u32>) {
        if hwnd == 0 {
            return;
        }
        let hwnd = HWND(hwnd as *mut std::ffi::c_void);
        let cap = caption_bgr.unwrap_or(DWMWA_COLOR_DEFAULT);
        let txt = text_bgr.unwrap_or(DWMWA_COLOR_DEFAULT);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                &cap as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TEXT_COLOR,
                &txt as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    pub fn set_window_background_brush(hwnd: isize, r: u8, g: u8, b: u8) {
        if hwnd == 0 {
            return;
        }
        let hwnd_win = HWND(hwnd as *mut std::ffi::c_void);
        let colorref = COLORREF(((b as u32) << 16) | ((g as u32) << 8) | (r as u32));
        let Ok(mut prev_guard) = CUSTOM_BG_BRUSH.lock() else {
            return;
        };
        unsafe {
            let brush = CreateSolidBrush(colorref);
            if !brush.is_invalid() {
                SetClassLongPtrW(hwnd_win, GCLP_HBRBACKGROUND, brush.0 as isize);
                let _ = InvalidateRect(Some(hwnd_win), None, true);
                if *prev_guard != 0 {
                    let _ = DeleteObject(HGDIOBJ(*prev_guard as *mut std::ffi::c_void));
                }
                *prev_guard = brush.0 as isize;
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    pub fn set_titlebar_dark_mode(_hwnd: isize, _dark: bool) {}
    pub fn set_mica_backdrop(_hwnd: isize, _enabled: bool) {}
    pub fn set_titlebar_colors(_hwnd: isize, _caption_bgr: Option<u32>, _text_bgr: Option<u32>) {}
    pub fn set_window_background_brush(_hwnd: isize, _r: u8, _g: u8, _b: u8) {}
}

/// Applies DWM dark mode, Mica backdrop, solid background brush, and titlebar colors on Windows,
/// and returns the resolved `(r, g, b)` background color for `WebViewBuilder::with_background_color`.
pub fn apply_window_appearance(
    hwnd: isize,
    meta: &AppMeta,
    mode: ThemeMode,
    color_theme: &str,
    system_dark: bool,
    match_titlebar_color: bool,
    mica_backdrop: bool,
) -> (u8, u8, u8) {
    let dark = effective_dark(mode, system_dark);
    platform::set_titlebar_dark_mode(hwnd, dark);
    platform::set_mica_backdrop(hwnd, mica_backdrop);

    let css = themes::resolve_theme_css(meta, color_theme);
    let bg_rgb = themes::extract_theme_bg_rgb(&css, dark);
    platform::set_window_background_brush(hwnd, bg_rgb.0, bg_rgb.1, bg_rgb.2);

    if match_titlebar_color {
        let (caption_bgr, text_bgr) = themes::extract_theme_titlebar_colors(&css, dark);
        platform::set_titlebar_colors(hwnd, caption_bgr, text_bgr);
    } else {
        platform::set_titlebar_colors(hwnd, None, None);
    }

    bg_rgb
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_META: AppMeta = AppMeta {
        display_name: "CaelTest",
        slug: "caeltest",
        winget_id: "Cael.CaelTest",
        repo_owner: "cael-apps",
        repo_slug: "caeltest",
        description: "Test app",
        prog_id: "CaelTest.Doc",
        file_type_name: "Test Doc",
        file_extensions: &[".txt"],
        mime_types: &["text/plain"],
        desktop_categories: "Utility;",
    };

    #[test]
    fn test_effective_dark_and_theme_str() {
        assert!(!effective_dark(ThemeMode::Light, true));
        assert!(!effective_dark(ThemeMode::Light, false));
        assert!(effective_dark(ThemeMode::Dark, false));
        assert!(effective_dark(ThemeMode::Dark, true));
        assert!(effective_dark(ThemeMode::System, true));
        assert!(!effective_dark(ThemeMode::System, false));

        assert_eq!(effective_theme_str(ThemeMode::Light, true), "light");
        assert_eq!(effective_theme_str(ThemeMode::Dark, false), "dark");
        assert_eq!(effective_theme_str(ThemeMode::System, true), "dark");
        assert_eq!(effective_theme_str(ThemeMode::System, false), "light");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_to_wry_theme() {
        assert!(matches!(to_wry_theme(ThemeMode::Light), wry::Theme::Light));
        assert!(matches!(to_wry_theme(ThemeMode::Dark), wry::Theme::Dark));
        assert!(matches!(to_wry_theme(ThemeMode::System), wry::Theme::Auto));
    }

    #[test]
    fn test_apply_window_appearance_returns_valid_rgb_with_zero_hwnd() {
        let light_bg =
            apply_window_appearance(0, &TEST_META, ThemeMode::Light, "default", true, true, true);
        let dark_bg = apply_window_appearance(
            0,
            &TEST_META,
            ThemeMode::Dark,
            "default",
            false,
            false,
            false,
        );
        assert_ne!(light_bg, dark_bg);
        assert!(light_bg.0 > 180 && light_bg.1 > 180 && light_bg.2 > 180);
        assert!(dark_bg.0 < 60 && dark_bg.1 < 60 && dark_bg.2 < 60);

        // Unknown/hostile theme id falls back cleanly to default theme colors.
        let fallback_bg = apply_window_appearance(
            0,
            &TEST_META,
            ThemeMode::Dark,
            "../../etc/passwd",
            false,
            true,
            true,
        );
        assert_eq!(fallback_bg, dark_bg);
    }
}
