use crate::util;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "lf",
            LineEnding::CrLf => "crlf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentFingerprint {
    pub len: u64,
    pub hash1: u64,
    pub hash2: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedTextFile {
    pub text: String,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub had_invalid_utf8: bool,
    pub fingerprint: ContentFingerprint,
}

/// Computes a fast, deterministic 128-bit content fingerprint + byte length
/// used to suppress self-save file-watcher notifications without blind time windows.
pub fn compute_fingerprint(bytes: &[u8]) -> ContentFingerprint {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;
    const MIX_INIT: u64 = 0x9e37_79b9_7f4a_7c15;
    const MIX_PRIME: u64 = 0xff51_afd7_ed55_8ccd;

    let mut h1 = FNV_OFFSET;
    let mut h2 = MIX_INIT;
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(FNV_PRIME);
        h2 = h2.rotate_left(11) ^ u64::from(b).wrapping_mul(MIX_PRIME);
        h2 = h2.wrapping_add(0x517c_c1b7_2722_0a95);
    }
    h2 ^= bytes.len() as u64;
    h2 = h2.wrapping_mul(MIX_PRIME);
    h2 ^= h2 >> 33;

    ContentFingerprint {
        len: bytes.len() as u64,
        hash1: h1,
        hash2: h2,
    }
}

pub fn detect_line_ending(text: &str) -> LineEnding {
    let bytes = text.as_bytes();
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            crlf += 1;
            i += 2;
        } else if bytes[i] == b'\n' {
            lf += 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    if crlf > 0 && crlf >= lf {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    }
}

pub fn normalize_line_endings_lf(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

pub fn encode_text_bytes(content: &str, line_ending: LineEnding, has_bom: bool) -> Vec<u8> {
    let lf = normalize_line_endings_lf(content);
    let body = match line_ending {
        LineEnding::Lf => lf,
        LineEnding::CrLf => {
            let mut out = String::with_capacity(lf.len() + lf.matches('\n').count());
            for ch in lf.chars() {
                if ch == '\n' {
                    out.push('\r');
                }
                out.push(ch);
            }
            out
        }
    };
    let mut bytes = Vec::with_capacity(body.len() + if has_bom { 3 } else { 0 });
    if has_bom {
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

fn size_limit_error(max_bytes: u64) -> io::Error {
    let label = if max_bytes >= 1024 * 1024 {
        format!("{} MB", max_bytes / (1024 * 1024))
    } else {
        format!("{max_bytes} bytes")
    };
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("File exceeds maximum supported size ({label})."),
    )
}

pub fn open_verified_local_file(path: &Path) -> io::Result<File> {
    if util::is_unc_or_device_path_str(&path.to_string_lossy())
        || util::has_ntfs_ads_colon(path)
        || util::symlink_targets_unc(path)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "UNC, device, and NTFS alternate data stream paths are blocked.",
        ));
    }
    let pre_meta = std::fs::symlink_metadata(path)?;
    if util::is_symlink_or_reparse_path(path, &pre_meta) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Refusing to follow symbolic link or reparse point.",
        ));
    }
    if !pre_meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Path is not a regular file.",
        ));
    }
    let clean = util::canonical_local_path(path).map_err(|_| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "UNC, device, and NTFS alternate data stream paths are blocked.",
        )
    })?;
    let clean_meta = std::fs::symlink_metadata(&clean)?;
    if util::is_symlink_or_reparse_path(&clean, &clean_meta) || !clean_meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Resolved target is not a regular local file.",
        ));
    }
    let file = util::open_nofollow(&clean)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Opened handle is not a regular file.",
        ));
    }
    Ok(file)
}

pub fn read_bytes_capped(path: &Path, max_bytes: u64) -> io::Result<(Vec<u8>, ContentFingerprint)> {
    let file = open_verified_local_file(path)?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > max_bytes {
            return Err(size_limit_error(max_bytes));
        }
    }

    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(size_limit_error(max_bytes));
    }

    let fingerprint = compute_fingerprint(&bytes);
    Ok((bytes, fingerprint))
}

pub fn read_text_file_detailed(path: &Path, max_bytes: u64) -> io::Result<LoadedTextFile> {
    let (bytes, fingerprint) = read_bytes_capped(path, max_bytes)?;
    let has_bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let (decoded, had_invalid_utf8) = match String::from_utf8(bytes) {
        Ok(s) => (s, false),
        Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), true),
    };
    let text = strip_bom(&decoded).to_string();
    let line_ending = detect_line_ending(&text);

    Ok(LoadedTextFile {
        text,
        line_ending,
        has_bom,
        had_invalid_utf8,
        fingerprint,
    })
}

pub fn fingerprint_file(path: &Path, max_bytes: u64) -> io::Result<ContentFingerprint> {
    let (_bytes, fp) = read_bytes_capped(path, max_bytes)?;
    Ok(fp)
}

fn has_invalid_filename_chars(name: &str) -> bool {
    name.chars().any(|c| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    })
}

/// Returns true if `name` is a reserved Windows device filename (with or without extension or spaces).
pub fn is_windows_reserved_name(name: &str) -> bool {
    let trimmed = name.trim_end_matches([' ', '.']);
    if trimmed.is_empty() {
        return true;
    }
    let before_stream = trimmed.split(':').next().unwrap_or(trimmed);
    let stem = before_stream
        .split('.')
        .next()
        .unwrap_or(before_stream)
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "CLOCK$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Normalizes a user-chosen Save As path, optionally appending `default_ext` if no extension
/// is given and validating against `allowed_exts` when provided, while rejecting UNC/device
/// paths, NTFS ADS colons, invalid filename characters, and Windows reserved device names.
pub fn normalize_save_as_path(
    raw: &Path,
    default_ext: Option<&str>,
    allowed_exts: Option<&[&str]>,
) -> io::Result<PathBuf> {
    let raw_str = raw.to_string_lossy();
    if raw_str.trim().is_empty() || raw_str.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid save path.",
        ));
    }
    if util::is_unc_or_device_path_str(&raw_str) || util::has_ntfs_ads_colon(raw) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "For security, saving to UNC, device, or NTFS ADS paths is blocked.",
        ));
    }
    let Some(file_name) = raw.file_name().and_then(|s| s.to_str()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Save path must include a file name.",
        ));
    };
    if file_name.is_empty()
        || has_invalid_filename_chars(file_name)
        || file_name.ends_with(['.', ' '])
        || is_windows_reserved_name(file_name)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid or reserved file name.",
        ));
    }

    let normalized = if raw.extension().is_none() {
        if let Some(ext) = default_ext.map(str::trim).filter(|e| !e.is_empty()) {
            let clean_ext = ext.trim_start_matches('.');
            let mut os: OsString = raw.as_os_str().to_os_string();
            os.push(".");
            os.push(clean_ext);
            PathBuf::from(os)
        } else {
            raw.to_path_buf()
        }
    } else {
        raw.to_path_buf()
    };

    if let Some(exts) = allowed_exts {
        let ext_ok = normalized
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                exts.iter()
                    .any(|allowed| allowed.trim_start_matches('.').eq_ignore_ascii_case(ext))
            });
        if !ext_ok {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save target extension is not permitted.",
            ));
        }
    }

    Ok(normalized)
}

enum TargetSafetyError {
    Fatal(io::Error),
    Transient(io::Error),
}

fn is_transient_replace_io_error(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    ) {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        // ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32),
        // ERROR_LOCK_VIOLATION (33), ERROR_USER_MAPPED_FILE (1224)
        if matches!(err.raw_os_error(), Some(5 | 32 | 33 | 1224)) {
            return true;
        }
    }
    false
}

fn check_existing_target_safety_step(
    final_target: &Path,
    canon_parent: &Path,
) -> Result<(), TargetSafetyError> {
    match std::fs::symlink_metadata(final_target) {
        Ok(meta) => {
            if util::is_symlink_or_reparse_path(final_target, &meta) {
                return Err(TargetSafetyError::Fatal(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Refusing to save through a symbolic link or reparse point.",
                )));
            }
            if !meta.file_type().is_file() {
                return Err(TargetSafetyError::Fatal(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Save target exists and is not a regular file.",
                )));
            }
            let raw_canon_target = match std::fs::canonicalize(final_target) {
                Ok(p) => p,
                Err(e) if is_transient_replace_io_error(&e) => {
                    return Err(TargetSafetyError::Transient(e));
                }
                Err(e) => return Err(TargetSafetyError::Fatal(e)),
            };
            if util::is_unc_or_device_path_str(&raw_canon_target.to_string_lossy()) {
                return Err(TargetSafetyError::Fatal(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Save target resolves to a blocked UNC or device path.",
                )));
            }
            let canon_target = util::strip_verbatim(&raw_canon_target);
            if util::is_unc_or_device_path_str(&canon_target.to_string_lossy()) {
                return Err(TargetSafetyError::Fatal(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Save target resolves to a blocked UNC or device path.",
                )));
            }
            match canon_target.parent() {
                Some(p) if util::paths_equal(p, canon_parent) => Ok(()),
                _ => {
                    // On Windows NTFS, concurrent rename/replace can transiently cause
                    // GetFinalPathNameByHandleW to resolve an unlinked inode to `\$Extend\$Deleted\...`.
                    // Re-check `symlink_metadata` / retry before failing closed.
                    Err(TargetSafetyError::Transient(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "Save target resolves outside its parent directory.",
                    )))
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) if is_transient_replace_io_error(&e) => Err(TargetSafetyError::Transient(e)),
        Err(e) => Err(TargetSafetyError::Fatal(e)),
    }
}

fn check_existing_target_safety(final_target: &Path, canon_parent: &Path) -> io::Result<()> {
    let mut last_err = None;
    for attempt in 0..16u64 {
        match check_existing_target_safety_step(final_target, canon_parent) {
            Ok(()) => return Ok(()),
            Err(TargetSafetyError::Fatal(e)) => return Err(e),
            Err(TargetSafetyError::Transient(e)) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(((attempt + 1).min(4)) * 5));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Save target safety check failed.",
        )
    }))
}

/// Validates that `target` is safe to write atomically: rejects UNC/device paths,
/// NTFS ADS colons, null bytes, reserved device names, symlink/reparse targets,
/// non-regular files, and parent-directory mismatches against `expected_parent`.
/// Bare relative filenames (`"out.json"`) resolve their parent to `"."`.
pub fn verify_save_target(target: &Path, expected_parent: Option<&Path>) -> io::Result<PathBuf> {
    let raw_str = target.to_string_lossy();
    if raw_str.trim().is_empty() || raw_str.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid save path.",
        ));
    }
    if util::is_unc_or_device_path_str(&raw_str) || util::has_ntfs_ads_colon(target) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "For security, saving to UNC, device, or NTFS ADS paths is blocked.",
        ));
    }

    let Some(file_name_os) = target.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Save path must include a file name.",
        ));
    };
    let mut comps = target.components();
    if !matches!(comps.next_back(), Some(Component::Normal(_))) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Save path must end with a normal file name.",
        ));
    }
    let file_name = file_name_os
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Non-UTF-8 file name."))?;
    if file_name.is_empty()
        || has_invalid_filename_chars(file_name)
        || file_name.ends_with(['.', ' '])
        || is_windows_reserved_name(file_name)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid or reserved file name.",
        ));
    }

    // Reject multi-hop UNC/device symlinks on target BEFORE symlink_metadata().
    if util::symlink_targets_unc(target) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Refusing to save through a symlink pointing to a UNC or device path.",
        ));
    }

    // Check symlink_metadata on the raw target before canonicalizing parent.
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if util::is_symlink_or_reparse_path(target, &meta) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to save through a symbolic link or reparse point.",
            ));
        }
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save target exists and is not a regular file.",
            ));
        }
    }

    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        Some(_) => Path::new("."),
        None => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Save path must have a valid parent directory.",
            ));
        }
    };
    if util::is_unc_or_device_path_str(&parent.to_string_lossy())
        || util::has_ntfs_ads_colon(parent)
        || util::symlink_targets_unc(parent)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "For security, saving to UNC, device, or NTFS ADS paths is blocked.",
        ));
    }

    let raw_canon_parent = std::fs::canonicalize(parent)?;
    if util::is_unc_or_device_path_str(&raw_canon_parent.to_string_lossy()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Parent directory resolves to a blocked UNC or device path.",
        ));
    }
    let canon_parent = util::strip_verbatim(&raw_canon_parent);
    if util::is_unc_or_device_path_str(&canon_parent.to_string_lossy()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Parent directory resolves to a blocked UNC or device path.",
        ));
    }
    if !canon_parent.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Parent directory does not exist.",
        ));
    }

    if let Some(exp) = expected_parent {
        if util::is_unc_or_device_path_str(&exp.to_string_lossy()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Expected parent directory is blocked.",
            ));
        }
        let clean_exp = util::strip_verbatim(exp);
        if !util::paths_equal(&canon_parent, &clean_exp) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Save parent directory changed unexpectedly.",
            ));
        }
    }

    let final_target = canon_parent.join(file_name);
    check_existing_target_safety(&final_target, &canon_parent)?;
    Ok(final_target)
}

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn create_unique_temp_file(parent: &Path) -> io::Result<(PathBuf, File)> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();

    for _ in 0..16 {
        let mut rnd = [0u8; 4];
        getrandom::fill(&mut rnd).map_err(|e| io::Error::other(e.to_string()))?;
        let rand_hex = u32::from_le_bytes(rnd);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".cael-{pid}-{rand_hex:08x}-{seq}.tmp"));

        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "Unable to allocate unique temporary save file.",
    ))
}

fn atomic_write_with_replace<F>(
    target: &Path,
    expected_parent: Option<&Path>,
    bytes: &[u8],
    max_bytes: u64,
    mut replace_fn: F,
) -> io::Result<PathBuf>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    if bytes.len() as u64 > max_bytes {
        return Err(size_limit_error(max_bytes));
    }
    let final_target = verify_save_target(target, expected_parent)?;
    let canon_parent = final_target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing parent directory."))?;

    let existing_perms = std::fs::symlink_metadata(&final_target)
        .ok()
        .map(|m| m.permissions());

    let (tmp_path, mut tmp_file) = create_unique_temp_file(canon_parent)?;
    let mut guard = TempFileGuard(Some(tmp_path.clone()));

    tmp_file.write_all(bytes)?;
    tmp_file.flush()?;
    if let Some(perms) = existing_perms {
        #[cfg(unix)]
        {
            let _ = tmp_file.set_permissions(perms);
        }
        #[cfg(not(unix))]
        {
            let _ = perms;
        }
    }
    tmp_file.sync_all()?;
    drop(tmp_file);

    // Re-verify immediately before each replace attempt to shrink the TOCTOU window.
    let mut last_err = None;
    for attempt in 0..30u64 {
        match check_existing_target_safety_step(&final_target, canon_parent) {
            Ok(()) => {}
            Err(TargetSafetyError::Fatal(e)) => return Err(e),
            Err(TargetSafetyError::Transient(e)) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(((attempt + 1).min(5)) * 5));
                continue;
            }
        }
        match replace_fn(&tmp_path, &final_target) {
            Ok(()) => {
                guard.disarm();
                #[cfg(unix)]
                {
                    if let Ok(dir) = File::open(canon_parent) {
                        let _ = dir.sync_all();
                    }
                }
                return Ok(final_target);
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(((attempt + 1).min(5)) * 5));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| io::Error::other("Failed to replace target file.")))
}

pub fn atomic_write_file(
    target: &Path,
    expected_parent: Option<&Path>,
    bytes: &[u8],
    max_bytes: u64,
) -> io::Result<PathBuf> {
    atomic_write_with_replace(target, expected_parent, bytes, max_bytes, |tmp, dst| {
        std::fs::rename(tmp, dst)
    })
}

pub fn atomic_write_text(
    target: &Path,
    expected_parent: Option<&Path>,
    content: &str,
    line_ending: LineEnding,
    has_bom: bool,
    max_bytes: u64,
) -> io::Result<(PathBuf, ContentFingerprint)> {
    let encoded = encode_text_bytes(content, line_ending, has_bom);
    let fp = compute_fingerprint(&encoded);
    let written = atomic_write_file(target, expected_parent, &encoded, max_bytes)?;
    Ok((written, fp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_line_ending_detection_and_normalization() {
        assert_eq!(detect_line_ending("a\nb\nc"), LineEnding::Lf);
        assert_eq!(detect_line_ending("a\r\nb\r\nc"), LineEnding::CrLf);
        assert_eq!(detect_line_ending("a\r\nb\nc"), LineEnding::CrLf);
        assert_eq!(detect_line_ending("a\r\nb\nc\nd"), LineEnding::Lf);
        assert_eq!(detect_line_ending("single line"), LineEnding::Lf);

        assert_eq!(normalize_line_endings_lf("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(normalize_line_endings_lf("plain\n"), "plain\n");
    }

    #[test]
    fn test_bom_and_line_ending_roundtrip_without_double_bom() {
        let dir = TempDir::new().unwrap();
        let crlf_bom = dir.path().join("crlf_bom.txt");
        let original = b"\xEF\xBB\xBFHello\r\n\r\nWorld\r\n";
        std::fs::write(&crlf_bom, original).unwrap();

        let loaded = read_text_file_detailed(&crlf_bom, 1024 * 1024).unwrap();
        assert!(loaded.has_bom);
        assert!(!loaded.had_invalid_utf8);
        assert_eq!(loaded.line_ending, LineEnding::CrLf);
        assert_eq!(loaded.text, "Hello\r\n\r\nWorld\r\n");
        assert_eq!(loaded.fingerprint, compute_fingerprint(original));

        let edited = "Hello\n\nWorld\n";
        let (written, new_fp) = atomic_write_text(
            &crlf_bom,
            None,
            edited,
            loaded.line_ending,
            loaded.has_bom,
            1024 * 1024,
        )
        .unwrap();
        assert_eq!(written.file_name().unwrap(), "crlf_bom.txt");

        let disk = std::fs::read(&crlf_bom).unwrap();
        assert_eq!(disk, original);
        assert_eq!(new_fp, compute_fingerprint(&disk));
    }

    #[test]
    fn test_atomic_write_cleans_temp_file_on_rename_failure() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("doc.json");
        std::fs::write(&target, b"{}").unwrap();

        let err = atomic_write_with_replace(&target, None, b"{\"a\":1}", 1024, |_tmp, _dst| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulated rename failure",
            ))
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read(&target).unwrap(), b"{}");

        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp files leaked: {leftovers:?}");
    }

    #[test]
    fn test_normalize_save_as_path_with_options() {
        let dir = TempDir::new().unwrap();
        let no_ext = dir.path().join("data");
        assert_eq!(
            normalize_save_as_path(&no_ext, Some(".json"), Some(&[".json", "jsonl"])).unwrap(),
            dir.path().join("data.json")
        );
        let ok_jsonl = dir.path().join("events.jsonl");
        assert_eq!(
            normalize_save_as_path(&ok_jsonl, Some(".json"), Some(&[".json", ".jsonl"])).unwrap(),
            ok_jsonl
        );
        assert!(normalize_save_as_path(
            &dir.path().join("bad.exe"),
            Some(".json"),
            Some(&[".json"])
        )
        .is_err());
        assert!(normalize_save_as_path(&dir.path().join("CON.json"), None, None).is_err());
    }
}
