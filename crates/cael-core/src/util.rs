use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};

static WEBKIT_COMPOSITING_ENV_SET: AtomicBool = AtomicBool::new(false);

/// Records that the process itself set `WEBKIT_DISABLE_COMPOSITING_MODE` at startup so child
/// processes do not inherit our process-local WebKit GPU preference.
pub fn mark_webkit_compositing_env_set() {
    WEBKIT_COMPOSITING_ENV_SET.store(true, Ordering::Release);
}

/// Strips `WEBKIT_DISABLE_COMPOSITING_MODE` from a child `Command` if the host app set it.
pub fn scrub_child_env(cmd: &mut std::process::Command) {
    if WEBKIT_COMPOSITING_ENV_SET.load(Ordering::Acquire) {
        cmd.env_remove("WEBKIT_DISABLE_COMPOSITING_MODE");
    }
}

/// Encodes a string slice as a null-terminated UTF-16 vector for Windows APIs.
pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Platform-aware path equality: case-insensitive (with local verbatim drive prefix stripped)
/// on Windows, exact on Unix.
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        strip_verbatim_str(a).eq_ignore_ascii_case(&strip_verbatim_str(b))
    }
    #[cfg(not(target_os = "windows"))]
    {
        a == b
    }
}

fn is_verbatim_drive_suffix(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

/// Strips a local Windows verbatim drive prefix (`\\?\C:\...`) while preserving
/// `\\?\UNC\...`, `\\?\GLOBALROOT\...`, `\\?\Volume{...}\...`, and any other non-drive verbatim paths.
pub fn strip_verbatim_str(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if is_verbatim_drive_suffix(rest) {
            return rest.to_string();
        }
    }
    s.into_owned()
}

/// Returns a `PathBuf` with any local Windows verbatim drive prefix (`\\?\C:\...`) removed.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if is_verbatim_drive_suffix(rest) {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Lexically collapses `.` and `Normal + ..` segments without touching the filesystem.
pub fn lexical_normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Returns `true` if `raw` represents a UNC share, Win32 device namespace, NT object path,
/// or non-local `file:` URI, while allowing local `\\?\C:\...` verbatim drive paths.
pub fn is_unc_or_device_path_str(raw: &str) -> bool {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();

    // Exact Windows local verbatim drive path `\\?\C:\...` is allowed;
    // any other verbatim/device/UNC prefix (including mixed-slash `\/`, `/\`) is blocked.
    if trimmed.starts_with(r"\\?\") {
        let rest = &bytes[4..];
        let is_verbatim_drive =
            rest.len() >= 3 && rest[0].is_ascii_alphabetic() && rest[1] == b':' && rest[2] == b'\\';
        return !is_verbatim_drive;
    }

    // Any two leading slashes (\\, //, \/, /\) cover UNC shares and Win32 device prefixes.
    if bytes.len() >= 2
        && (bytes[0] == b'\\' || bytes[0] == b'/')
        && (bytes[1] == b'\\' || bytes[1] == b'/')
    {
        return true;
    }

    // NT object namespace prefix `\??\` (and slash-mixed variants).
    if bytes.len() >= 4
        && (bytes[0] == b'\\' || bytes[0] == b'/')
        && bytes[1] == b'?'
        && bytes[2] == b'?'
        && (bytes[3] == b'\\' || bytes[3] == b'/')
    {
        return true;
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(after_scheme) = lower.strip_prefix("file:") {
        let rest = after_scheme.as_bytes();
        // `file://host/...`, `file:////...`, `file://\\...`, `file:///\/...`, `file:///\\...`
        if rest.len() >= 2
            && (rest[0] == b'/' || rest[0] == b'\\')
            && (rest[1] == b'/' || rest[1] == b'\\')
        {
            let after_slashes = &rest[2..];
            if after_slashes.is_empty() || after_slashes[0] != b'/' {
                return true;
            }
            if after_slashes.len() >= 2 && (after_slashes[1] == b'/' || after_slashes[1] == b'\\') {
                return true;
            }
        }
    }
    false
}

/// Detects NTFS Alternate Data Stream colons (`file.txt:hidden`, `C:\dir:ads\file.txt`)
/// using `std::path::Component`: allows `:` ONLY in `Prefix::Disk(_)` or `Prefix::VerbatimDisk(_)`,
/// rejecting `:` in all `Component::Normal` segments and non-drive prefixes.
pub fn has_ntfs_ads_colon(path: &Path) -> bool {
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {}
                Prefix::Verbatim(_)
                | Prefix::UNC(_, _)
                | Prefix::VerbatimUNC(_, _)
                | Prefix::DeviceNS(_) => {
                    if comp.as_os_str().to_string_lossy().contains(':') {
                        return true;
                    }
                }
            },
            Component::Normal(seg) => {
                if seg.to_string_lossy().contains(':') {
                    return true;
                }
            }
            Component::RootDir | Component::CurDir | Component::ParentDir => {}
        }
    }
    false
}

#[cfg(any(target_os = "windows", test))]
fn is_allowed_windows_reparse_tag(tag: u32) -> bool {
    const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;
    const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
    const IO_REPARSE_TAG_CLOUD_MASK: u32 = 0x0000_F000;
    tag == IO_REPARSE_TAG_WOF || (tag & !IO_REPARSE_TAG_CLOUD_MASK) == IO_REPARSE_TAG_CLOUD
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_find_query(s: &str) -> Option<String> {
    let (prefix, rest) = if let Some(after) = s.strip_prefix(r"\\?\") {
        // Only allow verbatim local drive paths (`\\?\C:\...`), never `\\?\UNC\...` or device namespaces.
        let b = after.as_bytes();
        if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
            return None;
        }
        (r"\\?\", after)
    } else {
        ("", s)
    };
    let trimmed = rest.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() || trimmed.contains('*') || trimmed.contains('?') {
        return None;
    }
    // Preserve bare drive root `C:\` instead of trimming to `C:`.
    let b = trimmed.as_bytes();
    if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return Some(format!("{prefix}{trimmed}\\"));
    }
    Some(format!("{prefix}{trimmed}"))
}

#[cfg(target_os = "windows")]
fn windows_reparse_tag(path: &Path) -> Option<u32> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    let s = path.to_string_lossy();
    let query = normalize_windows_find_query(&s)?;
    let wide = to_wide_null(&query);
    let mut data = WIN32_FIND_DATAW::default();
    let handle = unsafe { FindFirstFileW(PCWSTR(wide.as_ptr()), &mut data) }.ok()?;
    let _ = unsafe { FindClose(handle) };
    Some(data.dwReserved0)
}

/// Returns `true` if `path`/`meta` is a symbolic link or a disallowed Windows reparse point.
///
/// On Windows, allows ONLY known-safe Microsoft cloud placeholder tags (`IO_REPARSE_TAG_CLOUD*`,
/// used by OneDrive Files On-Demand / iCloud / Dropbox) and NTFS transparent compression
/// (`IO_REPARSE_TAG_WOF`). Symlinks, mount points/junctions, DFS, NFS, AppExecLink, and all
/// unknown or unreadable reparse tags are rejected (fail closed).
#[cfg(target_os = "windows")]
pub fn is_symlink_or_reparse_path(path: &Path, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    if meta.file_type().is_symlink() {
        return true;
    }
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return match windows_reparse_tag(path) {
            Some(tag) => !is_allowed_windows_reparse_tag(tag),
            None => true,
        };
    }
    false
}

/// Returns `true` if `meta` is a symbolic link.
#[cfg(not(target_os = "windows"))]
pub fn is_symlink_or_reparse_path(_path: &Path, meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Checks if `path` or ANY of its ancestor components is a symlink/junction whose target
/// (including multi-hop local symlink chains and intermediate ancestor symlinks up to 8 hops)
/// resolves to a UNC or raw device path, without traversing over the network.
pub fn symlink_targets_unc(path: &Path) -> bool {
    let mut remaining_hops = 8usize;
    if path_components_target_unc(path, &mut remaining_hops) {
        return true;
    }
    // Also check lexically normalized form for non-verbatim paths containing `.` or `..`
    // so `nonexistent\..\unc_junction\a.txt` cannot bypass the ancestor check before Win32
    // collapses `..` internally.
    let raw = path.to_string_lossy();
    if !raw.starts_with(r"\\?\")
        && path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        let normalized = lexical_normalize_path(path);
        if normalized != path {
            let mut norm_hops = 8usize;
            if path_components_target_unc(&normalized, &mut norm_hops) {
                return true;
            }
        }
    }
    false
}

fn path_components_target_unc(path: &Path, remaining_hops: &mut usize) -> bool {
    if is_unc_or_device_path_str(&path.to_string_lossy()) {
        return true;
    }
    let mut prefix = PathBuf::new();
    for comp in path.components() {
        prefix.push(comp.as_os_str());
        if matches!(comp, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&prefix) else {
            return false;
        };
        if !is_symlink_or_reparse_path(&prefix, &meta) {
            continue;
        }
        // Fail closed if `read_link` errors on a blocked non-cloud/non-WOF reparse point
        // (e.g., DFS, NFS, or an unreadable junction/symlink).
        let Ok(target) = std::fs::read_link(&prefix) else {
            return true;
        };
        if is_unc_or_device_path_str(&target.to_string_lossy()) {
            return true;
        }
        if *remaining_hops == 0 {
            // Exceeded hop limit (likely symlink loop) — treat defensively as blocked.
            return true;
        }
        *remaining_hops -= 1;
        let resolved = if target.is_absolute() {
            target
        } else if let Some(parent) = prefix.parent() {
            parent.join(target)
        } else {
            target
        };
        if is_unc_or_device_path_str(&resolved.to_string_lossy()) {
            return true;
        }
        if path_components_target_unc(&resolved, remaining_hops) {
            return true;
        }
        let resolved_raw = resolved.to_string_lossy();
        if !resolved_raw.starts_with(r"\\?\")
            && resolved
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            let norm_resolved = lexical_normalize_path(&resolved);
            if norm_resolved != resolved
                && path_components_target_unc(&norm_resolved, remaining_hops)
            {
                return true;
            }
        }
        prefix = resolved;
    }
    false
}

/// Opens a local file for reading without following a trailing symbolic link on Unix
/// (`O_NOFOLLOW` with architecture-exact kernel constants), closing symlink-swap TOCTOU
/// windows between `symlink_metadata()` and `open()`.
pub fn open_nofollow(path: &Path) -> io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(all(
            target_os = "linux",
            any(
                target_arch = "aarch64",
                target_arch = "arm",
                target_arch = "powerpc",
                target_arch = "powerpc64"
            )
        ))]
        const O_NOFOLLOW: i32 = 0o100000;
        #[cfg(all(
            target_os = "linux",
            any(
                target_arch = "mips",
                target_arch = "mips64",
                target_arch = "sparc",
                target_arch = "sparc64"
            )
        ))]
        const O_NOFOLLOW: i32 = 0x20000;
        #[cfg(all(
            target_os = "linux",
            not(any(
                target_arch = "aarch64",
                target_arch = "arm",
                target_arch = "powerpc",
                target_arch = "powerpc64",
                target_arch = "mips",
                target_arch = "mips64",
                target_arch = "sparc",
                target_arch = "sparc64"
            ))
        ))]
        const O_NOFOLLOW: i32 = 0o400000;
        #[cfg(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        const O_NOFOLLOW: i32 = 0x0100;
        opts.custom_flags(O_NOFOLLOW);
    }
    opts.open(path)
}

/// Checks whether any path component strictly below `base` down to `target` is a symlink or
/// Windows reparse point. Returns `false` if `target` is not lexically beneath `base`.
pub fn has_relative_symlink_component(base: &Path, target: &Path) -> bool {
    let Ok(rel) = target.strip_prefix(base) else {
        return false;
    };
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        cur.push(comp.as_os_str());
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if is_symlink_or_reparse_path(&cur, &meta) {
                return true;
            }
        }
    }
    false
}

/// Validates that `path` is not a UNC, device, or NTFS ADS path both before and after
/// canonicalization.
pub fn canonical_local_path(path: &Path) -> Result<PathBuf, PathBuf> {
    if is_unc_or_device_path_str(&path.to_string_lossy())
        || has_ntfs_ads_colon(path)
        || symlink_targets_unc(path)
    {
        return Err(path.to_path_buf());
    }
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if is_unc_or_device_path_str(&canon.to_string_lossy()) || has_ntfs_ads_colon(&canon) {
        return Err(canon);
    }
    let clean = strip_verbatim(&canon);
    if is_unc_or_device_path_str(&clean.to_string_lossy()) || has_ntfs_ads_colon(&clean) {
        return Err(clean);
    }
    Ok(clean)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalFileError {
    UncBlocked(PathBuf),
    SymlinkBlocked(PathBuf),
    NotFound(PathBuf),
    NotAFile(PathBuf),
    Io(String),
}

/// Validates a local regular file WITHOUT following symlinks or disallowed reparse points,
/// checking `is_unc_or_device_path_str`, `has_ntfs_ads_colon`, `symlink_targets_unc`, and
/// `symlink_metadata` *before* `canonicalize`.
pub fn canonical_local_regular_file(path: &Path) -> Result<PathBuf, LocalFileError> {
    if is_unc_or_device_path_str(&path.to_string_lossy()) || symlink_targets_unc(path) {
        return Err(LocalFileError::UncBlocked(path.to_path_buf()));
    }
    if has_ntfs_ads_colon(path) {
        return Err(LocalFileError::Io(
            "NTFS alternate data stream colon is not allowed.".to_string(),
        ));
    }
    let pre_meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(LocalFileError::NotFound(path.to_path_buf()));
        }
        Err(e) => return Err(LocalFileError::Io(e.to_string())),
    };
    if is_symlink_or_reparse_path(path, &pre_meta) {
        return Err(LocalFileError::SymlinkBlocked(path.to_path_buf()));
    }
    if !pre_meta.file_type().is_file() {
        return Err(LocalFileError::NotAFile(path.to_path_buf()));
    }
    let clean = canonical_local_path(path).map_err(LocalFileError::UncBlocked)?;
    let clean_meta = std::fs::symlink_metadata(&clean).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            LocalFileError::NotFound(clean.clone())
        } else {
            LocalFileError::Io(e.to_string())
        }
    })?;
    if is_symlink_or_reparse_path(&clean, &clean_meta) {
        return Err(LocalFileError::SymlinkBlocked(clean));
    }
    if !clean_meta.file_type().is_file() {
        return Err(LocalFileError::NotAFile(clean));
    }
    Ok(clean)
}

/// Returns `true` if `s` contains Unicode bidirectional formatting controls that could visually
/// disguise URLs or filenames in confirmation dialogs and previews.
pub fn contains_bidi_control(s: &str) -> bool {
    s.chars().any(is_bidi_control)
}

/// Removes Unicode bidirectional formatting controls from a display string.
pub fn strip_bidi_controls(s: &str) -> String {
    if !contains_bidi_control(s) {
        return s.to_string();
    }
    s.chars().filter(|&c| !is_bidi_control(c)).collect()
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Escapes `&`, `<`, `>`, `"`, `'` for safe HTML text and attribute interpolation.
pub fn escape_html_text(input: &str) -> String {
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

/// Escapes a string for safe inclusion inside a single- or double-quoted JS string literal,
/// neutralizing script-tag breakouts (`</script>`), line separators, and control characters.
pub fn escape_js_string(input: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            '\'' => out.push_str(r"\'"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '<' => out.push_str(r"\u003c"),
            '>' => out.push_str(r"\u003e"),
            '&' => out.push_str(r"\u0026"),
            '\u{2028}' => out.push_str(r"\u2028"),
            '\u{2029}' => out.push_str(r"\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(&mut out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Escapes a string for safe inclusion inside a CSS quoted string literal (`"..."` / `'...'`),
/// neutralizing quotes, backslashes, newlines, `<`, `>`, and NUL.
pub fn escape_css_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\0' => out.push_str(r"\fffd "),
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            '\'' => out.push_str(r"\'"),
            '\n' => out.push_str(r"\a "),
            '\r' => out.push_str(r"\d "),
            '<' => out.push_str(r"\3c "),
            '>' => out.push_str(r"\3e "),
            c => out.push(c),
        }
    }
    out
}

/// Strips BiDi formatting controls from error headlines and optional details so dialog boxes
/// display plain, unspoofable text with explicit headline/detail separation.
pub fn format_safe_error(headline: &str, detail: Option<&str>) -> (String, Option<String>) {
    (
        strip_bidi_controls(headline),
        detail.map(strip_bidi_controls),
    )
}

/// Ensures `dir` is a safe local directory (no UNC/device path, no NTFS ADS colon, no
/// symlink/reparse point in the app-owned tail below `base` or at the leaf), creating it if
/// missing and re-verifying after creation. Error messages never leak host or parent paths.
pub fn ensure_safe_dir_with_base(base: Option<&Path>, dir: &Path) -> Result<(), String> {
    let raw = dir.to_string_lossy();
    if is_unc_or_device_path_str(&raw) || has_ntfs_ads_colon(dir) || symlink_targets_unc(dir) {
        return Err("Invalid directory path".to_string());
    }
    if let Some(b) = base {
        if has_relative_symlink_component(b, dir) {
            return Err("Invalid directory path".to_string());
        }
    }
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_symlink_or_reparse_path(dir, &meta) || !meta.file_type().is_dir() {
                return Err("Invalid directory path".to_string());
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dir).map_err(|_| "Could not create directory".to_string())?;
            if symlink_targets_unc(dir) {
                return Err("Invalid directory path".to_string());
            }
            if let Some(b) = base {
                if has_relative_symlink_component(b, dir) {
                    return Err("Invalid directory path".to_string());
                }
            }
            let meta =
                std::fs::symlink_metadata(dir).map_err(|_| "Invalid directory path".to_string())?;
            if is_symlink_or_reparse_path(dir, &meta) || !meta.file_type().is_dir() {
                return Err("Invalid directory path".to_string());
            }
            Ok(())
        }
        Err(_) => Err("Invalid directory path".to_string()),
    }
}

/// Validates a 3-level app-owned directory such as `<config_dir>/Cael/Cael<Tool>/fonts`
/// or `<config_dir>/cael/cael<tool>/locales` without rejecting legitimate OS-level symlinks
/// above `<config_dir>`.
pub fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
    let base = dir.parent().and_then(Path::parent).and_then(Path::parent);
    ensure_safe_dir_with_base(base, dir)
}

/// Validates a 2-level publisher-owned shared directory such as `<config_dir>/Cael/fonts`
/// or `<config_dir>/cael/locales` without rejecting legitimate OS-level symlinks above
/// `<config_dir>`.
pub fn ensure_safe_shared_dir(dir: &Path) -> Result<(), String> {
    let base = dir.parent().and_then(Path::parent);
    ensure_safe_dir_with_base(base, dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_windows_reparse_tag_allowlist() {
        assert!(is_allowed_windows_reparse_tag(0x8000_0017));
        assert!(is_allowed_windows_reparse_tag(0x9000_001A));
        assert!(is_allowed_windows_reparse_tag(0x9000_101A));
        assert!(is_allowed_windows_reparse_tag(0x9000_F01A));

        assert!(!is_allowed_windows_reparse_tag(0xA000_000C));
        assert!(!is_allowed_windows_reparse_tag(0xA000_0003));
        assert!(!is_allowed_windows_reparse_tag(0x8000_000A));
        assert!(!is_allowed_windows_reparse_tag(0x8000_0014));
        assert!(!is_allowed_windows_reparse_tag(0x8000_001B));
        assert!(!is_allowed_windows_reparse_tag(0x1234_5678));
    }

    #[test]
    fn test_to_wide_null_and_strip_verbatim() {
        assert_eq!(to_wide_null("ab"), vec![b'a' as u16, b'b' as u16, 0]);
        assert_eq!(to_wide_null(""), vec![0]);

        let verbatim = Path::new(r"\\?\C:\docs\README.md");
        assert_eq!(strip_verbatim_str(verbatim), r"C:\docs\README.md");
        assert_eq!(
            strip_verbatim(verbatim),
            PathBuf::from(r"C:\docs\README.md")
        );

        let unc = Path::new(r"\\?\UNC\server\share\README.md");
        assert_eq!(strip_verbatim_str(unc), r"\\?\UNC\server\share\README.md");
        assert_eq!(strip_verbatim(unc), unc);

        let volume = Path::new(r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\a.md");
        assert_eq!(strip_verbatim(volume), volume);
    }

    #[test]
    fn test_canonical_local_path_blocks_unc_device_and_ads() {
        assert_eq!(
            canonical_local_path(Path::new(r"\\server\share\a.txt")),
            Err(PathBuf::from(r"\\server\share\a.txt"))
        );
        assert_eq!(
            canonical_local_path(Path::new(r"\\?\GLOBALROOT\Device\Mup\a\b")),
            Err(PathBuf::from(r"\\?\GLOBALROOT\Device\Mup\a\b"))
        );
        assert_eq!(
            canonical_local_path(Path::new(r"\\.\PhysicalDrive0")),
            Err(PathBuf::from(r"\\.\PhysicalDrive0"))
        );
        assert!(canonical_local_path(Path::new("file.txt:ads")).is_err());

        let dir = TempDir::new().unwrap();
        let file = dir.path().join("doc.txt");
        std::fs::write(&file, "hi").unwrap();
        let ok = canonical_local_path(&file).expect("local file should succeed");
        assert!(!ok.to_string_lossy().starts_with(r"\\?\"));
        assert!(ok.is_file());
    }

    #[test]
    fn test_escaping_and_bidi() {
        let spoof = "https://evil.com/\u{202E}txt.exe";
        assert!(contains_bidi_control(spoof));
        assert_eq!(strip_bidi_controls(spoof), "https://evil.com/txt.exe");

        assert_eq!(
            escape_html_text(r#"<a & 'b'="c">"#),
            "&lt;a &amp; &#39;b&#39;=&quot;c&quot;&gt;"
        );
        let js = escape_js_string("</script>\"'\n\r\t&\u{2028}\u{2029}\x00");
        assert!(!js.contains('<'));
        assert!(!js.contains('>'));
        assert!(!js.contains('\n'));
        assert!(js.contains(r"\u003c/script\u003e"));
        assert!(js.contains(r"\u0000"));

        let css = escape_css_string("a\"'\\\n\r<\0b");
        assert!(!css.contains('\0'));
        assert!(!css.contains('<'));
        assert!(css.contains(r"\fffd "));
        assert!(css.contains(r"\3c "));
    }

    #[test]
    fn test_windows_find_query_and_lexical_normalize_edge_cases() {
        assert_eq!(
            normalize_windows_find_query(r"\\?\C:\Docs\OneDrive\note.md"),
            Some(r"\\?\C:\Docs\OneDrive\note.md".to_string())
        );
        assert_eq!(
            normalize_windows_find_query(r"\\?\UNC\server\share\a.md"),
            None
        );
        assert_eq!(normalize_windows_find_query(r"C:\docs\*.md"), None);

        #[cfg(target_os = "windows")]
        {
            let collapsed =
                lexical_normalize_path(Path::new(r"C:\docs\nonexistent\..\junction\a.md"));
            assert_eq!(collapsed, PathBuf::from(r"C:\docs\junction\a.md"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let collapsed = lexical_normalize_path(Path::new("/docs/nonexistent/../junction/a.md"));
            assert_eq!(collapsed, PathBuf::from("/docs/junction/a.md"));
        }
    }

    #[test]
    fn test_ensure_safe_dir_rejects_unc_ads_and_files() {
        for bad in [
            r"\\server\share\Cael\CaelApp\fonts",
            r"//server/share/Cael/CaelApp/fonts",
            r"\\.\PhysicalDrive0",
            r"\\?\GLOBALROOT\Device\Mup\a\b",
            r"C:\safe\Cael\CaelApp\fonts:ads",
        ] {
            let err = ensure_safe_dir(Path::new(bad)).unwrap_err();
            assert_eq!(
                err, "Invalid directory path",
                "expected rejection for {bad}"
            );
        }

        let dir = TempDir::new().unwrap();
        let ads = dir.path().join("Cael").join("CaelApp").join("fonts:hidden");
        assert!(ensure_safe_dir_with_base(Some(dir.path()), &ads).is_err());

        let file_path = dir.path().join("Cael").join("CaelApp").join("fonts");
        std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
        std::fs::write(&file_path, b"not a dir").unwrap();
        let err = ensure_safe_dir_with_base(Some(dir.path()), &file_path).unwrap_err();
        assert_eq!(err, "Invalid directory path");
        assert!(!err.contains(&dir.path().to_string_lossy().to_string()));
    }

    #[test]
    fn test_ensure_safe_dir_creates_and_accepts_regular_dir() {
        let tmp = TempDir::new().unwrap();
        let app_dir = tmp.path().join("Cael").join("CaelApp").join("fonts");
        assert!(ensure_safe_dir_with_base(Some(tmp.path()), &app_dir).is_ok());
        assert!(app_dir.is_dir());
        assert!(ensure_safe_dir_with_base(Some(tmp.path()), &app_dir).is_ok());

        let shared_dir = tmp.path().join("Cael").join("fonts");
        assert!(ensure_safe_shared_dir(&shared_dir).is_ok());
        assert!(shared_dir.is_dir());
        assert!(ensure_safe_shared_dir(&shared_dir).is_ok());
    }

    #[test]
    fn test_ensure_safe_dir_rejects_symlinks_in_tail_and_leaf() {
        let tmp = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();

        let tail_link = tmp.path().join("Cael");
        #[cfg(unix)]
        let tail_ok = std::os::unix::fs::symlink(outside.path(), &tail_link).is_ok();
        #[cfg(windows)]
        let tail_ok = std::os::windows::fs::symlink_dir(outside.path(), &tail_link).is_ok();
        if tail_ok {
            let target = tail_link.join("CaelApp").join("fonts");
            assert!(ensure_safe_dir_with_base(Some(tmp.path()), &target).is_err());
        }

        let leaf_parent = tmp.path().join("Real").join("CaelApp");
        std::fs::create_dir_all(&leaf_parent).unwrap();
        let leaf_link = leaf_parent.join("fonts");
        #[cfg(unix)]
        let leaf_ok = std::os::unix::fs::symlink(outside.path(), &leaf_link).is_ok();
        #[cfg(windows)]
        let leaf_ok = std::os::windows::fs::symlink_dir(outside.path(), &leaf_link).is_ok();
        if leaf_ok {
            assert!(ensure_safe_dir_with_base(Some(tmp.path()), &leaf_link).is_err());
        }
    }
}
