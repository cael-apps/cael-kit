use cael_core::i18n::{build_boot_payload, load_dropin_dir, BUILTIN_COMMON_LOCALES};
use cael_core::storage::{
    atomic_write_text, compute_fingerprint, read_text_file_detailed, LineEnding,
};
use cael_core::themes::{
    extract_theme_bg_rgb, extract_theme_titlebar_colors, list_themes_with_dir,
    neutralize_style_close, resolve_theme_css_with_dir,
};
use cael_core::util::{canonical_local_path, contains_bidi_control, strip_bidi_controls};
use cael_core::windows_assoc::{
    is_desktop_entry_registered_in, is_registered_with_backend, register_desktop_entry_in,
    register_with_backend, unregister_desktop_entry_in, unregister_with_backend, RegistryBackend,
};
use cael_core::AppMeta;
use cael_shell::appearance::{effective_dark, effective_theme_str, ThemeMode};
use cael_shell::config_store::{load_from, ClampableConfig, DebouncedConfigWriter};
use cael_shell::csp::{build_csp, generate_nonce, safe_json_for_script_tag, CspOptions};
use cael_shell::dialog::{AppDialogSpec, PendingDialogGuard};
use cael_shell::webview::custom_protocol_origin;
use cael_shell::window::WindowGeometry;
use cael_ui::{
    get_asset, render_html_root_attrs, render_html_root_attrs_with_locale,
    render_shared_overlays_html, render_shared_overlays_html_i18n, render_skip_link_html,
    render_sr_announcer_html,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const CAEL_JSON_META: AppMeta = AppMeta {
    display_name: "CaelJson",
    slug: "caeljson",
    winget_id: "Cael.CaelJson",
    repo_owner: "cael-apps",
    repo_slug: "caeljson",
    description: "Fast offline JSON & JSONL viewer and inspector",
    prog_id: "CaelJson.Document",
    file_type_name: "JSON Document",
    file_extensions: &[".json", ".jsonl"],
    mime_types: &["application/json", "application/x-ndjson"],
    desktop_categories: "Utility;Viewer;",
};

const CAEL_DIR_META: AppMeta = AppMeta {
    display_name: "CaelDir",
    slug: "caeldir",
    winget_id: "Cael.CaelDir",
    repo_owner: "cael-apps",
    repo_slug: "caeldir",
    description: "Fast offline disk usage & directory tree analyzer",
    prog_id: "CaelDir.Folder",
    file_type_name: "Directory",
    file_extensions: &[],
    mime_types: &[],
    desktop_categories: "Utility;Filesystem;",
};

const CAEL_CSV_META: AppMeta = AppMeta {
    display_name: "CaelCsv",
    slug: "caelcsv",
    winget_id: "Cael.CaelCsv",
    repo_owner: "cael-apps",
    repo_slug: "caelcsv",
    description: "Fast offline CSV & TSV table viewer and analyzer",
    prog_id: "CaelCsv.Document",
    file_type_name: "CSV Document",
    file_extensions: &[".csv", ".tsv"],
    mime_types: &["text/csv", "text/tab-separated-values"],
    desktop_categories: "Utility;Viewer;",
};

#[test]
fn acceptance_html_shell_composition_and_hostile_payload_defense() {
    let tmp = TempDir::new().unwrap();
    let user_themes = tmp.path().join("themes");
    std::fs::create_dir_all(&user_themes).unwrap();

    // User theme overriding built-in "nord" and containing a hostile </style> breakout attempt.
    let hostile_user_theme = r#"/* @name: Hostile Nord */
html[data-theme="dark"] {
  --bg: #1e222a;
  --bg-toolbar: #242933;
  --text: #eceff4;
}
/* attempt: </style><script>alert(1)</script> */
"#;
    std::fs::write(user_themes.join("nord.css"), hostile_user_theme).unwrap();

    let themes = list_themes_with_dir(&user_themes);
    assert_eq!(themes.len(), 12);
    assert_eq!(themes[0].id, "default");
    let nord = themes.iter().find(|t| t.id == "nord").unwrap();
    assert!(nord.is_user);
    assert_eq!(nord.name, "Hostile Nord");

    let resolved_css = resolve_theme_css_with_dir("nord", &user_themes);
    let safe_css = neutralize_style_close(&resolved_css);
    assert!(!safe_css.to_ascii_lowercase().contains("</style"));

    let dark = effective_dark(ThemeMode::System, true);
    let eff_theme = effective_theme_str(ThemeMode::System, true);
    assert_eq!(eff_theme, "dark");
    assert_eq!(
        extract_theme_bg_rgb(&resolved_css, dark),
        (0x1e, 0x22, 0x2a)
    );
    assert_eq!(
        extract_theme_titlebar_colors(&resolved_css, dark),
        (Some(0x00332924), Some(0x00f4efec))
    );

    // Embedded UI assets must be served with exact MIME types and non-empty payloads.
    let tokens_asset = get_asset("/cael/base-tokens.css").expect("base-tokens.css");
    let chrome_css_asset = get_asset("/cael/chrome.css").expect("chrome.css");
    let chrome_js_asset = get_asset("/cael/chrome.js?cache=1").expect("chrome.js");
    assert_eq!(tokens_asset.mime, "text/css; charset=utf-8");
    assert_eq!(chrome_css_asset.mime, "text/css; charset=utf-8");
    assert_eq!(
        chrome_js_asset.mime,
        "application/javascript; charset=utf-8"
    );
    assert!(!tokens_asset.bytes.is_empty());
    assert!(!chrome_css_asset.bytes.is_empty());
    assert!(std::str::from_utf8(chrome_js_asset.bytes)
        .unwrap()
        .contains("window.CaelUI"));

    // Compose full HTML document with hostile BiDi, script-breakout, attribute-injection,
    // and CSP directive-injection inputs.
    let nonce = generate_nonce();
    let app_origin = custom_protocol_origin(CAEL_JSON_META.slug);
    let csp = build_csp(&CspOptions {
        nonce: &nonce,
        app_origin: &app_origin,
        extra_img_origins: &[
            "https://evil.example; script-src 'unsafe-inline'",
            "http://bad.local\r\nobject-src *",
            "http://img.localhost",
        ],
        allow_remote_https_images: false,
        allow_data_images: true,
        allow_unsafe_inline_styles: true,
    });
    assert!(csp.contains(&format!("script-src 'nonce-{nonce}';")));
    assert!(!csp.contains("evil.example"));
    assert!(!csp.contains("bad.local"));
    assert!(!csp.contains("object-src *"));
    assert!(csp.contains("http://img.localhost"));

    // Verify `app_origin` injection is also blocked if untrusted.
    let injected_origin_csp = build_csp(&CspOptions {
        nonce: &nonce,
        app_origin: "http://app.localhost; script-src 'unsafe-eval'",
        ..Default::default()
    });
    assert!(!injected_origin_csp.contains("'unsafe-eval'"));
    assert!(!injected_origin_csp.contains("app.localhost"));

    let hostile_payload = serde_json::json!({
        "app": CAEL_JSON_META.display_name,
        "repo": CAEL_JSON_META.repo_url(),
        "title": strip_bidi_controls("bad\u{202E}json</script><script>alert(1)</script>"),
        "lineSep": "a\u{2028}b\u{2029}c&<tag>",
    });
    let safe_boot_json = safe_json_for_script_tag(&hostile_payload);
    assert!(!safe_boot_json.contains("</script>"));
    assert!(!safe_boot_json.contains('<'));
    assert!(!safe_boot_json.contains('>'));
    assert!(!safe_boot_json.contains('&'));
    assert!(!safe_boot_json.contains('\u{2028}'));
    assert!(!safe_boot_json.contains('\u{2029}'));
    assert!(!contains_bidi_control(&safe_boot_json));

    let root_attrs =
        render_html_root_attrs(eff_theme, "system\" onmouseover=\"alert(1)", true, false);
    let skip_link = render_skip_link_html("#main-pane\" onclick=\"alert(1)", "Skip <script>");
    let sr_announcer = render_sr_announcer_html();
    let overlays = render_shared_overlays_html();

    let html = format!(
        "<!DOCTYPE html><html {root_attrs}><head>\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
         <style>{safe_css}</style></head>\
         <body><div id=\"app-root\">{skip_link}{sr_announcer}<main id=\"main-pane\"></main>{overlays}</div>\
         <script nonce=\"{nonce}\">window.__BOOT__={safe_boot_json};</script></body></html>"
    );
    assert!(!html.contains("onmouseover=\"alert"));
    assert!(!html.contains("onclick=\"alert"));
    assert_eq!(html.to_ascii_lowercase().matches("</style").count(), 1);
    assert!(html.contains("</style></head>"));
    assert!(!html
        .split("</style></head>")
        .nth(1)
        .unwrap()
        .contains("<script>alert(1)</script>"));
    assert!(html.contains("id=\"skip-link\""));
    assert!(html.contains("id=\"sr-announcer\""));
    assert!(html.contains("id=\"app-dialog-modal\""));
    assert!(html.contains("id=\"palette-modal\""));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct AcceptanceAppConfig {
    theme_mode: ThemeMode,
    color_theme: String,
    window: WindowGeometry,
    recent_files: Vec<String>,
}

impl Default for AcceptanceAppConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            color_theme: "default".to_string(),
            window: WindowGeometry::default(),
            recent_files: Vec::new(),
        }
    }
}

impl ClampableConfig for AcceptanceAppConfig {
    fn clamp(&mut self) {
        self.window.clamp();
        if self.color_theme.trim().is_empty() {
            self.color_theme = "default".to_string();
        }
        if self.recent_files.len() > 3 {
            self.recent_files.truncate(3);
        }
    }
}

#[test]
fn acceptance_config_persistence_clamp_flush_drop_and_storage_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let canon_tmp = canonical_local_path(tmp.path()).unwrap();
    let cfg_dir = CAEL_JSON_META.config_dir_with_base(&canon_tmp);
    let cfg_path = cfg_dir.join("config.toml");
    let doc_path = canon_tmp.join("sample.json");

    // Persist a CRLF + UTF-8 BOM JSON document atomically via cael_core::storage.
    let raw_doc = "{\n  \"hello\": \"world\"\n}\n";
    let (written_doc, written_fp) = atomic_write_text(
        &doc_path,
        Some(&canon_tmp),
        raw_doc,
        LineEnding::CrLf,
        true,
        1024 * 1024,
    )
    .unwrap();
    // Mismatched expected_parent must be rejected.
    let wrong_parent = canon_tmp.join("other");
    assert!(atomic_write_text(
        &doc_path,
        Some(&wrong_parent),
        raw_doc,
        LineEnding::CrLf,
        true,
        1024 * 1024,
    )
    .is_err());
    let loaded_doc = read_text_file_detailed(&written_doc, 1024 * 1024).unwrap();
    assert!(loaded_doc.has_bom);
    assert_eq!(loaded_doc.line_ending, LineEnding::CrLf);
    assert!(!loaded_doc.had_invalid_utf8);
    assert_eq!(loaded_doc.fingerprint, written_fp);
    assert_eq!(
        loaded_doc.fingerprint,
        compute_fingerprint(&std::fs::read(&written_doc).unwrap())
    );

    // Exercise DebouncedConfigWriter -> ClampableConfig -> WindowGeometry::clamp -> flush() -> update_now() -> Drop join.
    {
        let writer = DebouncedConfigWriter::<AcceptanceAppConfig>::new(cfg_path.clone());
        writer.schedule(|cfg| {
            cfg.theme_mode = ThemeMode::Dark;
            cfg.color_theme = "tokyo-night".to_string();
            cfg.window = WindowGeometry {
                width: Some(100),     // below 480 -> clamped to 480
                height: Some(99_999), // above 4320 -> clamped to 4320
                x: Some(-99_999),     // below -16000 -> clamped to -16000
                y: Some(99_999),      // above 16000 -> clamped to 16000
                maximized: true,
            };
        });
        writer.flush();

        let after_flush: AcceptanceAppConfig = load_from(&cfg_path);
        assert_eq!(after_flush.theme_mode, ThemeMode::Dark);
        assert_eq!(after_flush.color_theme, "tokyo-night");
        assert_eq!(after_flush.window.width, Some(480));
        assert_eq!(after_flush.window.height, Some(4320));
        assert_eq!(after_flush.window.x, Some(-16000));
        assert_eq!(after_flush.window.y, Some(16000));
        assert!(after_flush.window.maximized);

        let doc_str = written_doc.to_string_lossy().into_owned();
        writer.schedule(move |cfg| {
            cfg.recent_files = vec![
                doc_str,
                "b.json".to_string(),
                "c.json".to_string(),
                "d.json".to_string(), // truncated by clamp()
            ];
        });
        // `update_now` flushes queued patch first, then applies synchronous patch.
        let updated = writer
            .update_now(|cfg| {
                cfg.window.width = Some(1280);
                cfg.window.height = Some(800);
            })
            .unwrap();
        assert_eq!(updated.recent_files.len(), 3);
        assert_eq!(updated.window.width, Some(1280));
        assert_eq!(updated.window.height, Some(800));

        // Final scheduled update flushed & joined synchronously on Drop.
        writer.schedule(|cfg| {
            cfg.color_theme = "   ".to_string(); // clamped back to "default"
        });
    }

    let final_cfg: AcceptanceAppConfig = load_from(&cfg_path);
    assert_eq!(final_cfg.color_theme, "default");
    assert_eq!(final_cfg.window.width, Some(1280));
    assert_eq!(final_cfg.recent_files.len(), 3);
}

#[test]
fn acceptance_dialog_guard_bidi_neutralization_and_stale_state_rejection() {
    #[derive(Debug, PartialEq, Eq)]
    enum DialogKind {
        ExternalLink(String),
        UnsavedTab(u64),
        CloseWindow,
    }

    let mut guard = PendingDialogGuard::<DialogKind>::new();

    // Verify BiDi stripping across all AppDialogSpec variants and safe JSON embedding.
    let link_id = guard.alloc_id();
    assert_ne!(link_id, 0);
    let link_spec = AppDialogSpec::confirm_external_link(
        link_id,
        "https://example.com/\u{202E}gpj.exe</script><script>",
    );
    assert!(!contains_bidi_control(&link_spec.title));
    assert!(!contains_bidi_control(&link_spec.message));
    assert!(!contains_bidi_control(link_spec.detail.as_deref().unwrap()));
    assert_eq!(link_spec.buttons.len(), 3);
    assert_eq!(link_spec.buttons[0].id, "open");
    assert_eq!(link_spec.buttons[1].id, "copy");
    assert_eq!(link_spec.buttons[2].id, "cancel");
    assert_eq!(link_spec.default_focus_id, "open");
    let link_json = safe_json_for_script_tag(&link_spec);
    assert!(!link_json.contains("</script>"));
    assert!(!contains_bidi_control(&link_json));

    let notice_spec = AppDialogSpec::notice(
        "error",
        "Load\u{2066}Error\u{2069}",
        "Bad\u{200F}file",
        Some("C:\\tmp\\\u{202E}txt.exe".to_string()),
    );
    assert_eq!(notice_spec.title, "LoadError");
    assert_eq!(notice_spec.message, "Badfile");
    assert_eq!(notice_spec.detail.as_deref(), Some("C:\\tmp\\txt.exe"));

    let unsaved_spec = AppDialogSpec::unsaved_changes(link_id, "notes\u{202E}.csv", false);
    assert!(!contains_bidi_control(&unsaved_spec.message));
    assert_eq!(unsaved_spec.default_focus_id, "save");

    let danger_spec = AppDialogSpec::confirm(
        link_id,
        "warning",
        "Delete\u{202E}",
        "Confirm?",
        None,
        "delete",
        "Delete\u{202D}",
        "danger",
    );
    assert_eq!(danger_spec.title, "Delete");
    assert_eq!(danger_spec.default_focus_id, "cancel");

    // 1. Mismatched or zero IDs MUST NOT dismiss the active pending dialog.
    guard.set(
        link_id,
        42,
        7,
        DialogKind::ExternalLink("https://example.com".into()),
    );
    assert_eq!(guard.take_matching(0, 42, 7, |_| true), None);
    assert!(guard.is_active());
    assert_eq!(guard.take_matching(link_id + 99, 42, 7, |_| true), None);
    assert!(guard.is_active());

    // 2. Stale nav_version clears the pending dialog and returns None even if cross-tab allowed.
    assert_eq!(guard.take_matching(link_id, 43, 7, |_| true), None);
    assert!(!guard.is_active());

    // 3. Stale tab_id clears and returns None for tab-scoped dialogs.
    let tab_dialog_id = guard.alloc_id();
    guard.set(tab_dialog_id, 43, 7, DialogKind::UnsavedTab(7));
    assert_eq!(
        guard.take_matching(tab_dialog_id, 43, 8, |k| matches!(
            k,
            DialogKind::CloseWindow
        )),
        None
    );
    assert!(!guard.is_active());

    // 4. Cross-tab dialog (CloseWindow) succeeds across tab switches if nav_version matches.
    let close_id = guard.alloc_id();
    guard.set(close_id, 43, 7, DialogKind::CloseWindow);
    assert_eq!(
        guard.take_matching(close_id, 43, 9, |k| matches!(k, DialogKind::CloseWindow)),
        Some(DialogKind::CloseWindow)
    );
    assert!(!guard.is_active());
}

#[derive(Default)]
struct MockRegistry {
    entries: BTreeMap<String, BTreeMap<String, String>>,
}

impl MockRegistry {
    fn key(k: &str) -> String {
        k.to_ascii_lowercase()
    }
    fn val(v: Option<&str>) -> String {
        v.unwrap_or("").to_ascii_lowercase()
    }
}

impl RegistryBackend for MockRegistry {
    fn set_sz(&mut self, subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
        self.entries
            .entry(Self::key(subkey))
            .or_default()
            .insert(Self::val(value_name), data.to_string());
        Ok(())
    }

    fn get_sz(&self, subkey: &str, value_name: Option<&str>) -> Option<String> {
        self.entries
            .get(&Self::key(subkey))
            .and_then(|m| m.get(&Self::val(value_name)))
            .cloned()
    }

    fn has_value(&self, subkey: &str, value_name: &str) -> bool {
        self.get_sz(subkey, Some(value_name)).is_some()
    }

    fn delete_tree(&mut self, subkey: &str) -> Result<(), String> {
        let prefix = Self::key(subkey);
        let child = format!(r"{prefix}\");
        self.entries
            .retain(|k, _| k != &prefix && !k.starts_with(&child));
        Ok(())
    }

    fn delete_value(&mut self, subkey: &str, value_name: &str) {
        if let Some(m) = self.entries.get_mut(&Self::key(subkey)) {
            m.remove(&Self::val(Some(value_name)));
        }
    }
}

#[test]
fn acceptance_wave1_app_meta_paths_and_windows_assoc_seams() {
    let base = Path::new("test_root");
    let apps = [CAEL_JSON_META, CAEL_DIR_META, CAEL_CSV_META];

    for meta in apps {
        let cfg = meta.config_dir_with_base(base);
        let data = meta.data_dir_with_base(base);

        #[cfg(target_os = "windows")]
        {
            assert_eq!(cfg, base.join("Cael").join(meta.display_name));
            assert_eq!(data, base.join("Cael").join(meta.display_name));
            assert!(meta.webview_dir(false).ends_with("WebView2"));
            assert!(meta.webview_dir(true).ends_with("WebView2-gpu"));
            assert!(meta
                .ephemeral_webview_dir(false, 1234)
                .unwrap()
                .ends_with("WebView2-ephemeral-1234"));
            assert!(meta
                .ephemeral_webview_dir(true, 1234)
                .unwrap()
                .ends_with("WebView2-gpu-ephemeral-1234"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(cfg, base.join("cael").join(meta.slug));
            assert_eq!(data, base.join("cael").join(meta.slug));
            assert!(meta.webview_dir(false).ends_with("WebKit"));
            assert!(meta.webview_dir(true).ends_with("WebKit"));
            assert_eq!(meta.ephemeral_webview_dir(false, 1234), None);
        }

        assert!(meta.config_toml_path().ends_with("config.toml"));
        assert!(meta.themes_dir().ends_with("themes"));
        assert!(meta.custom_css_path().ends_with("custom.css"));
        assert_eq!(
            meta.repo_url(),
            format!("https://github.com/cael-apps/{}", meta.slug)
        );
        assert_eq!(meta.desktop_filename(), format!("{}.desktop", meta.slug));
        assert_eq!(meta.exe_fallback_name(), format!("{}.exe", meta.slug));
        assert_eq!(
            meta.user_agent("0.1.0"),
            format!("{}/0.1.0", meta.display_name)
        );

        // Exercise Windows registry association seam for all three apps, including empty
        // `file_extensions` for CaelDir.
        let mut reg = MockRegistry::default();
        let fake_exe = PathBuf::from(format!(
            r"C:\Program Files\Cael\{}",
            meta.exe_fallback_name()
        ));
        let base_key = r"Software\Classes";

        assert!(!is_registered_with_backend(
            &reg, base_key, &meta, &fake_exe
        ));
        register_with_backend(&mut reg, base_key, &meta, &fake_exe).unwrap();
        assert!(is_registered_with_backend(&reg, base_key, &meta, &fake_exe));

        if meta.file_extensions.is_empty() {
            assert!(!reg
                .entries
                .keys()
                .any(|k| k.contains("supportedtypes") || k.contains("openwithprogids")));
        } else {
            for ext in meta.file_extensions {
                assert!(reg.has_value(&format!(r"{base_key}\{ext}\OpenWithProgids"), meta.prog_id));
            }
        }

        unregister_with_backend(&mut reg, base_key, &meta).unwrap();
        assert!(!is_registered_with_backend(
            &reg, base_key, &meta, &fake_exe
        ));

        // Exercise Linux .desktop entry seam for all three apps, including empty `mime_types` for CaelDir.
        let tmp = TempDir::new().unwrap();
        let unix_exe = PathBuf::from(format!("/usr/local/bin/{}", meta.slug));
        let desktop_file = register_desktop_entry_in(tmp.path(), &meta, &unix_exe).unwrap();
        assert!(is_desktop_entry_registered_in(tmp.path(), &meta));
        let desktop_text = std::fs::read_to_string(&desktop_file).unwrap();
        assert!(desktop_text.contains(&format!("Name={}", meta.display_name)));
        if meta.mime_types.is_empty() {
            assert!(!desktop_text.contains("MimeType="));
        } else {
            assert!(desktop_text.contains("MimeType="));
        }
        unregister_desktop_entry_in(tmp.path(), &meta).unwrap();
        assert!(!is_desktop_entry_registered_in(tmp.path(), &meta));
    }
}

#[test]
fn acceptance_i18n_boot_payload_escapes_xss_and_bidi() {
    let tmp = TempDir::new().unwrap();
    let app_locales = tmp.path().join("locales");
    std::fs::create_dir_all(&app_locales).unwrap();

    let hostile_catalog = serde_json::json!({
        "_meta": {
            "code": "ar",
            "name": "Arabic <img src=x onerror=alert(1)> \u{202E}",
            "nativeName": "العربية </script>\u{202E}",
            "dir": "rtl"
        },
        "strings": {
            "common.status.ready": "<img src=x onerror=alert(1)></script>\u{202E}Ready"
        }
    });
    std::fs::write(
        app_locales.join("ar.json"),
        serde_json::to_string(&hostile_catalog).unwrap(),
    )
    .unwrap();

    let (app_dropins, warnings) = load_dropin_dir(&app_locales, "app-dropin");
    let shared_dropins = BTreeMap::new();
    let payload = build_boot_payload(
        &CAEL_JSON_META,
        "ar",
        "en-US",
        &[],
        BUILTIN_COMMON_LOCALES,
        &app_dropins,
        &shared_dropins,
        warnings,
    );

    let safe = safe_json_for_script_tag(&payload);
    assert!(!safe.to_ascii_lowercase().contains("</script>"));
    assert!(!safe.contains('<'));
    assert!(!safe.contains('>'));
    assert!(!safe.contains('\u{202E}'));
    assert!(!contains_bidi_control(&safe));

    let parsed: serde_json::Value = serde_json::from_str(&safe).unwrap();
    let ready = parsed["strings"]["common.status.ready"].as_str().unwrap();
    assert!(!ready.contains('\u{202E}'));
    assert!(ready.contains("Ready"));

    let root_attrs = render_html_root_attrs_with_locale(
        &payload.active_locale,
        payload.dir.as_str(),
        "dark",
        "system",
        false,
        false,
    );
    assert!(root_attrs.starts_with("lang=\"ar\" dir=\"rtl\" "));

    let overlays = render_shared_overlays_html_i18n(
        "<img src=x onerror=alert(1)>",
        "</script><script>alert(1)</script>",
    );
    assert!(!overlays.contains("<img"));
    assert!(!overlays.contains("</script>"));
}

#[test]
fn acceptance_cael_protocol_serves_bundled_and_opaque_user_fonts() {
    use cael_core::fonts::UserFontStore;
    use cael_shell::protocol::{build_asset_response, resolve_cael_asset};
    use std::borrow::Cow;

    let tmp = TempDir::new().unwrap();
    let shared = tmp.path().join("Cael").join("fonts");
    let app = tmp.path().join("Cael").join("CaelApp").join("fonts");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::create_dir_all(&app).unwrap();

    let mut woff2 = vec![0u8; 64];
    woff2[0..4].copy_from_slice(b"wOF2");
    std::fs::write(app.join("Reader.woff2"), &woff2).unwrap();

    let store = UserFontStore::new();
    let first = store.reload(&app, &shared);
    let face = &first.faces[0];

    let fonts_css = resolve_cael_asset("/cael/fonts.css?v=1", Some(&store)).expect("fonts.css");
    assert_eq!(fonts_css.mime, "text/css; charset=utf-8");

    let bundled = resolve_cael_asset(
        "/cael/fonts/AtkinsonHyperlegibleNext-Variable.woff2",
        Some(&store),
    )
    .expect("bundled font");
    assert_eq!(bundled.mime, "font/woff2");
    assert_eq!(&bundled.bytes[..4], b"wOF2");

    let user = resolve_cael_asset(&face.url, Some(&store)).expect("user font");
    assert_eq!(user.mime, "font/woff2");
    assert_eq!(user.bytes.as_ref(), woff2.as_slice());

    let resp = build_asset_response(200, user.mime, user.bytes);
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
    assert_eq!(resp.headers()["cache-control"], "no-store");
    assert_eq!(resp.headers()["content-type"], "font/woff2");

    // Traversal and unknown IDs must be rejected.
    assert!(resolve_cael_asset("/cael/user-fonts/../secret", Some(&store)).is_none());
    assert!(resolve_cael_asset("/cael/user-fonts/../../etc/passwd", Some(&store)).is_none());
    assert!(resolve_cael_asset("/cael/user-fonts/INVALID", Some(&store)).is_none());

    // Reloading invalidates stale generation IDs.
    let stale_url = face.url.clone();
    let _second = store.reload(&app, &shared);
    assert!(resolve_cael_asset(&stale_url, Some(&store)).is_none());

    let not_found = build_asset_response(404, "text/plain; charset=utf-8", Cow::Borrowed(b""));
    assert_eq!(not_found.status(), 404);
}
