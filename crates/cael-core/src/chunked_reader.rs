//! Safe, non-`mmap` chunked file reading, file-identity diffing, and UTF-8-boundary-safe
//! capped decoding for live/append-only and multi-GB files.

use crate::util::{canonical_local_regular_file, strip_bidi_controls, LocalFileError};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// Number of leading bytes fingerprinted to detect copytruncate/in-place replacement
/// even when the file size stays equal to or grows past the previous observation.
pub const HEADER_FINGERPRINT_BYTES: usize = 256;

/// Windows share flags allowing writers to append, rename, or truncate live files.
#[cfg(target_os = "windows")]
const WIN_SHARE_ALL: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004;

/// Errors returned when validating or opening a file for chunked shared reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChunkedReadError {
    UncBlocked,
    SymlinkBlocked,
    NotFound,
    NotAFile,
    Io(String),
}

impl std::fmt::Display for ChunkedReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UncBlocked => write!(f, "Network or device paths are blocked."),
            Self::SymlinkBlocked => write!(f, "Symbolic links and reparse points are blocked."),
            Self::NotFound => write!(f, "File not found."),
            Self::NotAFile => write!(f, "Target path is not a regular file."),
            Self::Io(msg) => write!(f, "{}", strip_bidi_controls(msg)),
        }
    }
}

impl std::error::Error for ChunkedReadError {}

impl From<LocalFileError> for ChunkedReadError {
    fn from(err: LocalFileError) -> Self {
        match err {
            LocalFileError::UncBlocked(_) => Self::UncBlocked,
            LocalFileError::SymlinkBlocked(_) => Self::SymlinkBlocked,
            LocalFileError::NotFound(_) => Self::NotFound,
            LocalFileError::NotAFile(_) => Self::NotAFile,
            LocalFileError::Io(msg) => Self::Io(msg),
        }
    }
}

/// Snapshot of a file's size, leading header bytes, and Unix `(dev, ino)` identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdentity {
    pub size: u64,
    pub header_prefix: Vec<u8>,
    pub unix_dev_ino: Option<(u64, u64)>,
}

/// Result of comparing two [`FileIdentity`] snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChange {
    Unchanged,
    Appended { from: u64, to: u64 },
    RotatedOrTruncated { new_size: u64 },
}

impl FileIdentity {
    /// Classifies how `latest` changed relative to `self`.
    pub fn diff(&self, latest: &FileIdentity) -> FileChange {
        if self.unix_dev_ino.is_some() && self.unix_dev_ino != latest.unix_dev_ino {
            return FileChange::RotatedOrTruncated {
                new_size: latest.size,
            };
        }
        if latest.size < self.size {
            return FileChange::RotatedOrTruncated {
                new_size: latest.size,
            };
        }
        // Any change to the previously observed leading bytes (up to 256 B) signals
        // copytruncate or in-place replacement without relying on Windows creation_time
        // (which mutates on write under Wine/POSIX ctime and is subject to NTFS tunneling).
        if !self.header_prefix.is_empty() && !latest.header_prefix.starts_with(&self.header_prefix)
        {
            return FileChange::RotatedOrTruncated {
                new_size: latest.size,
            };
        }
        if latest.size > self.size {
            FileChange::Appended {
                from: self.size,
                to: latest.size,
            }
        } else {
            FileChange::Unchanged
        }
    }
}

/// Validates and opens a regular local file in non-exclusive read-only mode with zero
/// symlink following and full Windows share flags (`READ | WRITE | DELETE`).
pub fn open_file_shared(path: &Path) -> Result<(PathBuf, File, FileIdentity), ChunkedReadError> {
    let clean = canonical_local_regular_file(path)?;
    let file = open_shared_readonly(&clean)?;
    let meta = file
        .metadata()
        .map_err(|e| ChunkedReadError::Io(e.to_string()))?;
    if !meta.file_type().is_file() {
        return Err(ChunkedReadError::NotAFile);
    }
    let identity =
        sample_identity(&file, &meta).map_err(|e| ChunkedReadError::Io(e.to_string()))?;
    Ok((clean, file, identity))
}

fn open_shared_readonly(path: &Path) -> Result<File, ChunkedReadError> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(WIN_SHARE_ALL)
            .open(path)
            .map_err(|e| ChunkedReadError::Io(e.to_string()))
    }
    #[cfg(not(target_os = "windows"))]
    {
        crate::util::open_nofollow(path).map_err(|e| ChunkedReadError::Io(e.to_string()))
    }
}

/// Reads bytes at an absolute file offset without relying on `mmap` (zero `SIGBUS` risk).
pub fn read_at_offset(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_at(buf, offset)
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::FileExt;
        file.seek_read(buf, offset)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        use std::io::{Read, Seek, SeekFrom};
        let mut cloned = file.try_clone()?;
        cloned.seek(SeekFrom::Start(offset))?;
        cloned.read(buf)
    }
}

/// Samples current file identity from an already-open handle.
pub fn sample_identity(file: &File, meta: &std::fs::Metadata) -> io::Result<FileIdentity> {
    let size = meta.len();
    let sample_len = (size as usize).min(HEADER_FINGERPRINT_BYTES);
    let mut header = vec![0u8; sample_len];
    let read_n = if sample_len > 0 {
        read_at_offset(file, 0, &mut header)?
    } else {
        0
    };
    header.truncate(read_n);

    #[cfg(unix)]
    let unix_dev_ino = {
        use std::os::unix::fs::MetadataExt;
        Some((meta.dev(), meta.ino()))
    };
    #[cfg(not(unix))]
    let unix_dev_ino = None;

    Ok(FileIdentity {
        size,
        header_prefix: header,
        unix_dev_ino,
    })
}

/// Samples identity of a path by opening it safely (detects rename-replace rotations).
pub fn inspect_path_identity(path: &Path) -> Result<FileIdentity, ChunkedReadError> {
    let (_clean, _file, id) = open_file_shared(path)?;
    Ok(id)
}

/// Decodes raw bytes lossily as UTF-8, capping output to `cap_bytes` without splitting a
/// valid multibyte UTF-8 character at the boundary. Embedded NUL bytes are rendered as `␀`.
pub fn decode_utf8_lossy_capped(raw: &[u8], cap_bytes: usize) -> (String, bool) {
    let mut truncated = raw.len() > cap_bytes;
    let mut slice = if truncated { &raw[..cap_bytes] } else { raw };

    // Avoid cutting inside a valid trailing multibyte UTF-8 sequence when truncating.
    if truncated && !slice.is_empty() {
        let max_back = slice.len().min(3);
        let mut cut = slice.len();
        for back in 0..max_back {
            let idx = slice.len() - 1 - back;
            let b = slice[idx];
            if (b & 0b1100_0000) == 0b1000_0000 {
                continue;
            }
            let expected_len = if b & 0b1000_0000 == 0 {
                1
            } else if b & 0b1110_0000 == 0b1100_0000 {
                2
            } else if b & 0b1111_0000 == 0b1110_0000 {
                3
            } else if b & 0b1111_1000 == 0b1111_0000 {
                4
            } else {
                1
            };
            if back + 1 < expected_len {
                cut = idx;
            }
            break;
        }
        if cut < slice.len() {
            slice = &slice[..cut];
            truncated = true;
        }
    }

    let lossy = String::from_utf8_lossy(slice);
    let text = if lossy.as_bytes().contains(&0) {
        lossy.replace('\0', "\u{2400}")
    } else {
        lossy.into_owned()
    };
    (text, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_decode_utf8_lossy_respects_multibyte_boundaries_and_invalid_bytes() {
        let mut raw = "hello 🌍".as_bytes().to_vec();
        raw.extend_from_slice(&[0xff, 0xfe, 0x00, b'z']);
        let (full, trunc) = decode_utf8_lossy_capped(&raw, 1024);
        assert!(!trunc);
        assert!(full.contains("🌍"));
        assert!(full.contains('\u{FFFD}'));
        assert!(full.contains('\u{2400}'));
        assert!(full.ends_with('z'));

        // Cap inside 4-byte emoji should back off cleanly before emoji lead byte.
        let emoji = "ab🌍cd".as_bytes();
        let (cut, was_trunc) = decode_utf8_lossy_capped(emoji, 4);
        assert!(was_trunc);
        assert_eq!(cut, "ab");

        // Cap right after complete 2-byte UTF-8 char preserves it.
        let two_byte = "aéZ".as_bytes();
        let (cut2, was_trunc2) = decode_utf8_lossy_capped(two_byte, 3);
        assert!(was_trunc2);
        assert_eq!(cut2, "aé");

        // Zero cap returns empty truncated string safely.
        let (empty, was_trunc0) = decode_utf8_lossy_capped(b"abc", 0);
        assert!(was_trunc0);
        assert_eq!(empty, "");
    }

    #[test]
    fn test_open_shared_blocks_unc_and_ads_and_allows_concurrent_truncate() {
        assert!(matches!(
            open_file_shared(Path::new(r"\\server\share\a.log")),
            Err(ChunkedReadError::UncBlocked)
        ));
        assert!(matches!(
            open_file_shared(Path::new(r"\\.\PhysicalDrive0")),
            Err(ChunkedReadError::UncBlocked)
        ));

        let dir = TempDir::new().unwrap();
        let p = dir.path().join("live.log");
        std::fs::write(&p, b"line1\nline2\n").unwrap();
        let (_clean, file, id1) = open_file_shared(&p).unwrap();

        // Append while reader holds handle open.
        use std::io::Write;
        let mut writer = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        writer.write_all(b"line3\n").unwrap();
        drop(writer);
        let id2 = sample_identity(&file, &file.metadata().unwrap()).unwrap();
        assert_eq!(id1.diff(&id2), FileChange::Appended { from: 12, to: 18 });

        // Truncate while reader holds handle open.
        std::fs::write(&p, b"short\n").unwrap();
        let id3 = sample_identity(&file, &file.metadata().unwrap()).unwrap();
        assert_eq!(
            id2.diff(&id3),
            FileChange::RotatedOrTruncated { new_size: 6 }
        );
    }

    #[test]
    fn test_copytruncate_detected_by_header_prefix_small_and_large() {
        let small_a = FileIdentity {
            size: 12,
            header_prefix: b"line1\nline2\n".to_vec(),
            unix_dev_ino: None,
        };
        let small_appended = FileIdentity {
            size: 18,
            header_prefix: b"line1\nline2\nline3\n".to_vec(),
            unix_dev_ino: None,
        };
        assert_eq!(
            small_a.diff(&small_appended),
            FileChange::Appended { from: 12, to: 18 }
        );

        let small_replaced = FileIdentity {
            size: 20,
            header_prefix: b"brand_new_log_file!\n".to_vec(),
            unix_dev_ino: None,
        };
        assert_eq!(
            small_a.diff(&small_replaced),
            FileChange::RotatedOrTruncated { new_size: 20 }
        );

        let large_a = FileIdentity {
            size: 512,
            header_prefix: vec![b'A'; HEADER_FINGERPRINT_BYTES],
            unix_dev_ino: Some((1, 2)),
        };
        let large_b = FileIdentity {
            size: 600,
            header_prefix: vec![b'B'; HEADER_FINGERPRINT_BYTES],
            unix_dev_ino: Some((1, 2)),
        };
        assert_eq!(
            large_a.diff(&large_b),
            FileChange::RotatedOrTruncated { new_size: 600 }
        );
    }

    #[test]
    fn test_read_at_offset_and_display_strips_bidi() {
        let dir = TempDir::new().unwrap();
        let p = dir.path().join("data.bin");
        std::fs::write(&p, b"0123456789abcdef").unwrap();
        let (_clean, file, _id) = open_file_shared(&p).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(read_at_offset(&file, 10, &mut buf).unwrap(), 4);
        assert_eq!(&buf, b"abcd");

        let err = ChunkedReadError::Io("boom\u{202E}txt.exe".to_string());
        assert_eq!(err.to_string(), "boomtxt.exe");
    }
}
