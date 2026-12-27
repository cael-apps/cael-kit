use cael_core::single_instance::{
    decode_open_message, default_pipe_name, encode_open_message, try_forward_to_existing,
    MAX_MESSAGE_BYTES,
};
use cael_core::storage::{
    atomic_write_file, atomic_write_text, compute_fingerprint, normalize_save_as_path,
    open_verified_local_file, read_text_file_detailed, verify_save_target, LineEnding,
};
use cael_core::updater::{check_for_updates, parse_github_release_json};
use cael_core::util::{
    canonical_local_path, canonical_local_regular_file, contains_bidi_control, escape_css_string,
    escape_html_text, escape_js_string, format_safe_error, has_ntfs_ads_colon,
    is_unc_or_device_path_str, strip_bidi_controls, symlink_targets_unc, LocalFileError,
};
use cael_core::windows_assoc::{
    is_desktop_entry_registered_in, is_registered_with_backend, open_external_url, open_folder,
    register_desktop_entry_in, register_with_backend, reveal_in_explorer,
    unregister_desktop_entry_in, unregister_with_backend, RegistryBackend,
};
use cael_core::AppMeta;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const DIR_META: AppMeta = AppMeta {
    display_name: "CaelDir",
    slug: "caeldir",
    winget_id: "Cael.CaelDir",
    repo_owner: "cael-apps",
    repo_slug: "caeldir",
    description: "Fast offline disk usage analyzer",
    prog_id: "CaelDir.Folder",
    file_type_name: "Directory",
    file_extensions: &[],
    mime_types: &[],
    desktop_categories: "Utility;Filesystem;",
};

const PLACEHOLDER_META: AppMeta = AppMeta {
    display_name: "CaelTest",
    slug: "caeltest",
    winget_id: "Cael.CaelTest",
    repo_owner: "OWNER",
    repo_slug: "caeltest",
    description: "Test",
    prog_id: "CaelTest.Doc",
    file_type_name: "Test Doc",
    file_extensions: &[".json"],
    mime_types: &["application/json"],
    desktop_categories: "Utility;",
};

#[derive(Default)]
struct InMemoryRegistry {
    keys: BTreeMap<String, BTreeMap<String, String>>,
}

impl InMemoryRegistry {
    fn norm_key(k: &str) -> String {
        k.to_ascii_lowercase()
    }
    fn norm_val(v: Option<&str>) -> String {
        v.unwrap_or("").to_ascii_lowercase()
    }
}

impl RegistryBackend for InMemoryRegistry {
    fn set_sz(&mut self, subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
        self.keys
            .entry(Self::norm_key(subkey))
            .or_default()
            .insert(Self::norm_val(value_name), data.to_string());
        Ok(())
    }

    fn get_sz(&self, subkey: &str, value_name: Option<&str>) -> Option<String> {
        self.keys
            .get(&Self::norm_key(subkey))
            .and_then(|vals| vals.get(&Self::norm_val(value_name)))
            .cloned()
    }

    fn has_value(&self, subkey: &str, value_name: &str) -> bool {
        self.get_sz(subkey, Some(value_name)).is_some()
    }

    fn delete_tree(&mut self, subkey: &str) -> Result<(), String> {
        let prefix = Self::norm_key(subkey);
        let child_prefix = format!(r"{prefix}\");
        self.keys
            .retain(|k, _| k != &prefix && !k.starts_with(&child_prefix));
        Ok(())
    }

    fn delete_value(&mut self, subkey: &str, value_name: &str) {
        if let Some(vals) = self.keys.get_mut(&Self::norm_key(subkey)) {
            vals.remove(&Self::norm_val(Some(value_name)));
        }
    }
}

#[test]
fn hostile_unc_device_and_verbatim_paths() {
    for bad in [
        r"\\server\share\doc.json",
        r"//server/share/doc.json",
        r"\/server\share\doc.json",
        r"/\server\share\doc.json",
        r"\\?\UNC\server\share\doc.json",
        r"\\?\GLOBALROOT\Device\Mup\server\share\doc.json",
        r"\\?\Volume{00000000-0000-0000-0000-000000000000}\doc.json",
        r"\\.\PhysicalDrive0",
        r"\\.\Pipe\MyPipe",
        r"\??\C:\Windows\win.ini",
        r"file://server/share/doc.json",
        r"file:////server/share/doc.json",
        r"file://\\server\share\doc.json",
        r"file:///\/server/share/doc.json",
        r"\\?\C:/docs/doc.json",
    ] {
        assert!(is_unc_or_device_path_str(bad), "must block {bad}");
        assert!(canonical_local_path(Path::new(bad)).is_err(), "{bad}");
        assert!(
            matches!(
                canonical_local_regular_file(Path::new(bad)),
                Err(LocalFileError::UncBlocked(_))
            ),
            "{bad}"
        );
        assert!(verify_save_target(Path::new(bad), None).is_err(), "{bad}");
        assert!(
            normalize_save_as_path(Path::new(bad), Some(".json"), None).is_err(),
            "{bad}"
        );
    }

    assert!(!is_unc_or_device_path_str(r"\\?\C:\docs\file.json"));
    assert!(!is_unc_or_device_path_str("file:///C:/docs/file.json"));
}

#[test]
fn hostile_ntfs_ads_colons_and_verbatim_drive_distinction() {
    assert!(has_ntfs_ads_colon(Path::new("file.txt:ads")));
    assert!(has_ntfs_ads_colon(Path::new(
        "sub/file.txt:Zone.Identifier"
    )));
    assert!(has_ntfs_ads_colon(Path::new(r"C:\dir:ads\file.txt")));
    assert!(has_ntfs_ads_colon(Path::new(r"\\?\C:\dir:ads\file.txt")));
    assert!(has_ntfs_ads_colon(Path::new(r"\\?\Volume{1}:ads\file.txt")));

    #[cfg(target_os = "windows")]
    {
        assert!(!has_ntfs_ads_colon(Path::new(r"C:\dir\file.txt")));
        assert!(!has_ntfs_ads_colon(Path::new(r"\\?\C:\dir\file.txt")));
    }

    for ads in ["file.txt:ads", r"C:\dir:ads\file.txt"] {
        assert!(canonical_local_path(Path::new(ads)).is_err(), "{ads}");
        assert!(
            canonical_local_regular_file(Path::new(ads)).is_err(),
            "{ads}"
        );
        assert!(open_verified_local_file(Path::new(ads)).is_err(), "{ads}");
        assert!(verify_save_target(Path::new(ads), None).is_err(), "{ads}");
        assert!(
            normalize_save_as_path(Path::new(ads), Some(".txt"), None).is_err(),
            "{ads}"
        );
        assert!(reveal_in_explorer(Path::new(ads)).is_err(), "{ads}");
        assert!(open_folder(Path::new(ads)).is_err(), "{ads}");
    }
}

#[test]
fn hostile_windows_reserved_names_and_invalid_filenames() {
    let dir = TempDir::new().unwrap();
    for bad in [
        "CON",
        "CON.json",
        "CON .json",
        "CONIN$.json",
        "CONOUT$.json",
        "CLOCK$.json",
        "PRN.txt",
        "AUX",
        "NUL.csv",
        "COM1.json",
        "COM9.json",
        "LPT1.json",
        "LPT9.json",
        "trailing.",
        "trailing ",
        "bad\tname.json",
        "bad*name.json",
        "bad?name.json",
        "bad<name.json",
        "bad|name.json",
    ] {
        let p = dir.path().join(bad);
        assert!(
            verify_save_target(&p, None).is_err(),
            "verify_save_target must reject {bad}"
        );
        assert!(
            normalize_save_as_path(&p, Some(".json"), None).is_err(),
            "normalize_save_as_path must reject {bad}"
        );
    }
}

#[test]
fn hostile_symlinks_and_unc_targets_blocked() {
    let dir = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let victim = outside.path().join("victim.json");
    std::fs::write(&victim, "{\"ok\":true}").unwrap();

    let link = dir.path().join("escape.json");
    #[cfg(unix)]
    let created = std::os::unix::fs::symlink(&victim, &link).is_ok();
    #[cfg(windows)]
    let created = std::os::windows::fs::symlink_file(&victim, &link).is_ok();

    if created {
        assert_eq!(
            verify_save_target(&link, None).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            open_verified_local_file(&link).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(matches!(
            canonical_local_regular_file(&link),
            Err(LocalFileError::SymlinkBlocked(_))
        ));
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "{\"ok\":true}");
    }

    // Multi-hop / UNC symlink detection without touching network
    #[cfg(unix)]
    {
        let hop1 = dir.path().join("hop1");
        let _ = std::os::unix::fs::symlink(r"\\evil-smb\share\secret.json", &hop1);
        assert!(symlink_targets_unc(&hop1));
        assert!(canonical_local_path(&hop1).is_err());
    }

    // Windows directory junction test (unprivileged mklink /J)
    #[cfg(target_os = "windows")]
    {
        let junc = dir.path().join("junc");
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&junc)
            .arg(outside.path())
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            let canon_dir = canonical_local_path(dir.path()).unwrap();
            let through_junc = junc.join("victim.json");
            assert!(!symlink_targets_unc(&through_junc));
            assert_eq!(
                verify_save_target(&through_junc, Some(&canon_dir))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
            assert!(verify_save_target(&junc, None).is_err());
            let _ = std::fs::remove_dir(&junc);
        }
    }
}

#[test]
fn bom_crlf_preservation_and_invalid_utf8_and_bare_relative_save_target() {
    let dir = TempDir::new().unwrap();
    let p = dir.path().join("data.json");
    let orig = b"\xEF\xBB\xBF{\r\n  \"k\": \"v\"\r\n}\r\n";
    std::fs::write(&p, orig).unwrap();

    let loaded = read_text_file_detailed(&p, 1024 * 1024).unwrap();
    assert!(loaded.has_bom);
    assert!(!loaded.had_invalid_utf8);
    assert_eq!(loaded.line_ending, LineEnding::CrLf);
    assert_eq!(loaded.fingerprint, compute_fingerprint(orig));

    let (_written, new_fp) = atomic_write_text(
        &p,
        None,
        "{\n  \"k\": \"v\"\n}\n",
        loaded.line_ending,
        loaded.has_bom,
        1024 * 1024,
    )
    .unwrap();
    let disk = std::fs::read(&p).unwrap();
    assert_eq!(disk, orig);
    assert_eq!(new_fp, compute_fingerprint(&disk));
    assert!(!disk.starts_with(b"\xEF\xBB\xBF\xEF\xBB\xBF"));

    let bad_utf8 = dir.path().join("bad.txt");
    std::fs::write(&bad_utf8, b"abc\xFF\xFEdef\n").unwrap();
    let loaded_bad = read_text_file_detailed(&bad_utf8, 1024).unwrap();
    assert!(loaded_bad.had_invalid_utf8);

    // Bare relative filename resolves parent `.` cleanly without erroring on empty parent()
    let resolved = verify_save_target(Path::new("out.json"), None).unwrap();
    assert_eq!(resolved.file_name().unwrap(), "out.json");
    assert!(resolved.is_absolute());

    // Size cap leaves no temp files
    let too_big = dir.path().join("big.json");
    let err = atomic_write_file(&too_big, None, b"0123456789", 4).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert!(!too_big.exists());
}

#[test]
fn hostile_bidi_and_escaping() {
    let bidi = "report_\u{202E}cod.exe";
    assert!(contains_bidi_control(bidi));
    assert_eq!(strip_bidi_controls(bidi), "report_cod.exe");

    let (head, det) = format_safe_error(
        "Open \u{2066}failed\u{2069}",
        Some("path/\u{202E}evil\u{061C}.json"),
    );
    assert!(!contains_bidi_control(&head));
    assert!(!contains_bidi_control(det.as_deref().unwrap()));
    assert_eq!(head, "Open failed");
    assert_eq!(det.as_deref(), Some("path/evil.json"));

    let html = escape_html_text(r#"<script>alert("x" & 'y')</script>"#);
    assert!(!html.contains('<'));
    assert!(!html.contains('>'));
    assert!(html.contains("&lt;script&gt;"));

    let js = escape_js_string("</script><script>alert('a' & \"b\")\n\u{2028}\u{2029}\x07");
    assert!(!js.contains('<'));
    assert!(!js.contains('>'));
    assert!(!js.contains('&'));
    assert!(!js.contains('\n'));
    assert!(js.contains(r"\u003c/script\u003e"));
    assert!(js.contains(r"\u2028\u2029"));
    assert!(js.contains(r"\u0007"));

    let css = escape_css_string("x\"; }\n</style><script>\0");
    assert!(!css.contains('\0'));
    assert!(!css.contains('<'));
    assert!(!css.contains('\n'));
    assert!(css.contains(r"\fffd "));
    assert!(css.contains(r"\3c "));
}

#[test]
fn hostile_single_instance_limits_and_validation() {
    let oversize = vec![b'a'; MAX_MESSAGE_BYTES + 1];
    assert!(decode_open_message(&oversize).is_none());

    let null_payload = br#"{"path":"C:\\docs\\evil\u0000.json"}"#;
    assert!(decode_open_message(null_payload).is_none());

    let huge_path = PathBuf::from("a".repeat(MAX_MESSAGE_BYTES + 100));
    let pipe = default_pipe_name(&DIR_META);
    assert!(!try_forward_to_existing(&pipe, Some(&huge_path)));

    let ok_msg = encode_open_message(Some(Path::new("file.json")));
    assert_eq!(
        decode_open_message(&ok_msg).unwrap().as_deref(),
        Some(Path::new("file.json"))
    );
}

#[test]
fn hostile_updater_lookalike_url_bypass_and_not_configured() {
    let prefix_no_slash = "https://github.com/cael-apps/caeljson";
    let lookalike = r#"{"tag_name":"v9.9.9","html_url":"https://github.com/cael-apps/caeljson-evil/releases/tag/v9.9.9"}"#;
    let res = parse_github_release_json(lookalike, "0.1.0", prefix_no_slash);
    assert_eq!(res.status, "update_available");
    assert_eq!(res.release_url, None, "must reject lookalike repo prefix");

    let valid = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/cael-apps/caeljson/releases/tag/v0.2.0"}"#;
    let ok = parse_github_release_json(valid, "0.1.0", prefix_no_slash);
    assert_eq!(
        ok.release_url.as_deref(),
        Some("https://github.com/cael-apps/caeljson/releases/tag/v0.2.0")
    );

    let unconfigured = check_for_updates(&PLACEHOLDER_META, "0.1.0");
    assert_eq!(unconfigured.status, "not_configured");
}

#[test]
fn empty_extensions_and_mime_types_registration_seams() {
    let mut reg = InMemoryRegistry::default();
    let base = r"Software\Classes";
    let exe = PathBuf::from(r"C:\Apps\CaelDir\caeldir.exe");

    register_with_backend(&mut reg, base, &DIR_META, &exe).unwrap();
    assert!(is_registered_with_backend(&reg, base, &DIR_META, &exe));
    unregister_with_backend(&mut reg, base, &DIR_META).unwrap();
    assert!(!is_registered_with_backend(&reg, base, &DIR_META, &exe));

    let dir = TempDir::new().unwrap();
    let desktop =
        register_desktop_entry_in(dir.path(), &DIR_META, Path::new("/usr/bin/caeldir")).unwrap();
    assert!(is_desktop_entry_registered_in(dir.path(), &DIR_META));
    let body = std::fs::read_to_string(&desktop).unwrap();
    assert!(!body.contains("MimeType="));
    unregister_desktop_entry_in(dir.path(), &DIR_META).unwrap();
    assert!(!is_desktop_entry_registered_in(dir.path(), &DIR_META));

    assert!(open_external_url("javascript:alert(1)").is_err());
    assert!(open_external_url("https://example.com/\u{202E}txt").is_err());
}

#[test]
fn hostile_user_font_store_blocks_unc_ads_symlinks_and_bidi_warnings() {
    use cael_core::fonts::{detect_font_format, sanitize_font_family, FontFormat, UserFontStore};

    // Hostile family names
    for payload in [
        "Arial; color: red",
        "Foo{bar}",
        "Foo\"bar",
        "Foo'bar",
        "Foo<script>",
        "Foo\\bar",
        "Foo/*comment*/",
        &"x".repeat(101),
    ] {
        assert!(
            sanitize_font_family(payload).is_none(),
            "must reject {payload:?}"
        );
    }
    assert_eq!(
        sanitize_font_family("Safe\u{202E}Name\u{2066}"),
        Some("SafeName".to_string())
    );

    // Format mismatch / empty / truncated
    assert_eq!(detect_font_format("woff2", b""), None);
    assert_eq!(detect_font_format("woff2", b"wOF2short"), None);
    assert_eq!(
        detect_font_format("woff2", b"<script>alert(1)</script>"),
        None
    );
    let mut valid_woff2 = vec![0u8; 64];
    valid_woff2[0..4].copy_from_slice(b"wOF2");
    assert_eq!(
        detect_font_format("woff2", &valid_woff2),
        Some(FontFormat::Woff2)
    );

    // UNC and ADS directories must be rejected without panicking or leaking paths
    let store = UserFontStore::new();
    let p_unc = store.reload(
        Path::new(r"\\server\share\Cael\CaelApp\fonts"),
        Path::new(r"C:\safe\Cael\fonts:ads"),
    );
    assert!(p_unc.faces.is_empty());
    assert!(!p_unc.warnings.is_empty());
    let json = serde_json::to_string(&p_unc).unwrap();
    assert!(!json.contains("server"));
    assert!(!json.contains("file://"));

    // Symlink font file and invalid extension inside normal directory
    let tmp = TempDir::new().unwrap();
    let shared = tmp.path().join("Cael").join("fonts");
    let app = tmp.path().join("Cael").join("CaelApp").join("fonts");
    let outside = TempDir::new().unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    let outside_font = outside.path().join("Outside.woff2");
    std::fs::write(&outside_font, &valid_woff2).unwrap();
    std::fs::write(app.join("Bad;Family}.woff2"), &valid_woff2).unwrap();
    let link_path = app.join("Linked.woff2");
    #[cfg(unix)]
    let link_ok = std::os::unix::fs::symlink(&outside_font, &link_path).is_ok();
    #[cfg(windows)]
    let link_ok = std::os::windows::fs::symlink_file(&outside_font, &link_path).is_ok();

    let payload = store.reload(&app, &shared);
    assert!(payload.faces.is_empty());
    let payload_json = serde_json::to_string(&payload).unwrap();
    assert!(!payload_json.contains(&tmp.path().to_string_lossy().to_string()));
    if link_ok {
        assert!(payload
            .warnings
            .iter()
            .any(|w| w.file == "app/Linked.woff2"));
    }
    assert!(payload
        .warnings
        .iter()
        .any(|w| w.file == "app/Bad;Family}.woff2"));
}
