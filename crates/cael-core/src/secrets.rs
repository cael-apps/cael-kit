//! Opt-in OS-keychain-backed AEAD blob storage and auto-clearing secret clipboard helpers.
//!
//! Enable with the `secrets` Cargo feature on `cael-core`.

use crate::storage::{atomic_write_file, read_bytes_capped};
use crate::util::{canonical_local_path, ensure_safe_dir, is_symlink_or_reparse_path};
use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{Key, Tag, XChaCha20Poly1305, XNonce};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// Upper bound on secrets accepted by [`SecretClipboard::copy_with_auto_clear`].
pub const MAX_SECRET_CLIPBOARD_BYTES: usize = 256 * 1024;

/// Length of an XChaCha20-Poly1305 nonce in bytes.
const NONCE_BYTES: usize = 24;
/// Length of a Poly1305 authentication tag in bytes.
const TAG_BYTES: usize = 16;

/// Abstraction over secure 256-bit master-key storage (OS keychain or mock in tests).
pub trait KeyStore: Send + Sync {
    fn get_master_key(&self) -> Result<Option<Zeroizing<[u8; 32]>>, String>;
    fn set_master_key(&self, key: &[u8; 32]) -> Result<(), String>;
}

/// Fail-closed OS keychain store backed by `keyring` (never falls back to plaintext files).
pub struct OsKeyringStore {
    service: String,
    account: String,
}

impl OsKeyringStore {
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
        }
    }
}

impl KeyStore for OsKeyringStore {
    fn get_master_key(&self) -> Result<Option<Zeroizing<[u8; 32]>>, String> {
        let entry = keyring::Entry::new(&self.service, &self.account)
            .map_err(|_| "OS keychain is unavailable.".to_string())?;
        match entry.get_password() {
            Ok(encoded) => {
                let encoded = Zeroizing::new(encoded);
                let bytes = Zeroizing::new(
                    hex::decode(encoded.trim())
                        .map_err(|_| "Stored vault master key is corrupted.".to_string())?,
                );
                if bytes.len() != 32 {
                    return Err("Stored vault master key has invalid length.".to_string());
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&bytes);
                Ok(Some(key))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(
                "OS keychain could not be unlocked or read; refusing plaintext fallback."
                    .to_string(),
            ),
        }
    }

    fn set_master_key(&self, key: &[u8; 32]) -> Result<(), String> {
        let entry = keyring::Entry::new(&self.service, &self.account)
            .map_err(|_| "OS keychain is unavailable.".to_string())?;
        let encoded = Zeroizing::new(hex::encode(key));
        entry.set_password(&encoded).map_err(|_| {
            "Could not save vault master key to OS keychain; refusing plaintext fallback."
                .to_string()
        })
    }
}

/// Encrypted local blob store using `XChaCha20-Poly1305` with an 8-byte domain magic header
/// bound alongside the 24-byte random nonce as AAD.
pub struct EncryptedBlobStore<K: KeyStore> {
    path: PathBuf,
    magic: [u8; 8],
    max_bytes: u64,
    keystore: K,
}

impl<K: KeyStore> EncryptedBlobStore<K> {
    pub fn new(path: PathBuf, magic: [u8; 8], max_bytes: u64, keystore: K) -> Self {
        Self {
            path,
            magic,
            max_bytes,
            keystore,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn get_or_create_key(&self, allow_create: bool) -> Result<Zeroizing<[u8; 32]>, String> {
        if let Some(existing) = self.keystore.get_master_key()? {
            return Ok(existing);
        }
        if !allow_create {
            return Err("Master key is missing from OS keychain.".to_string());
        }
        let mut key = Zeroizing::new([0u8; 32]);
        getrandom::fill(key.as_mut())
            .map_err(|_| "OS CSPRNG failed while creating master key.".to_string())?;
        self.keystore.set_master_key(&key)?;
        Ok(key)
    }

    /// Reads and decrypts the blob, returning `Ok(None)` when the file does not exist yet.
    /// Still probes the keychain on `NotFound` so callers get immediate fail-closed feedback.
    pub fn load_bytes(&self) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        match std::fs::symlink_metadata(&self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = self.keystore.get_master_key()?;
                return Ok(None);
            }
            Err(e) => return Err(format!("Could not inspect encrypted blob file: {e}")),
            Ok(meta) => {
                if is_symlink_or_reparse_path(&self.path, &meta) {
                    return Err("Refusing to open symlinked encrypted blob file.".to_string());
                }
            }
        }
        let key = self.get_or_create_key(false)?;
        let (raw, _fp) = read_bytes_capped(&self.path, self.max_bytes)
            .map_err(|e| format!("Could not read encrypted blob file: {e}"))?;
        if raw.len() < self.magic.len() + NONCE_BYTES + TAG_BYTES {
            return Err("Encrypted blob file is truncated or corrupted.".to_string());
        }
        if raw[..self.magic.len()] != self.magic {
            return Err("Encrypted blob file has invalid header magic.".to_string());
        }
        let nonce_start = self.magic.len();
        let nonce_end = nonce_start + NONCE_BYTES;
        let aad = &raw[..nonce_end];
        let nonce = XNonce::try_from(&raw[nonce_start..nonce_end])
            .map_err(|_| "Invalid encrypted blob nonce.".to_string())?;
        let ct_and_tag = &raw[nonce_end..];
        let split = ct_and_tag.len() - TAG_BYTES;
        let mut buf = Zeroizing::new(ct_and_tag[..split].to_vec());
        let tag = Tag::try_from(&ct_and_tag[split..])
            .map_err(|_| "Invalid encrypted blob auth tag.".to_string())?;
        let cipher = XChaCha20Poly1305::new(&Key::from(*key));
        cipher
            .decrypt_inout_detached(&nonce, aad, buf.as_mut_slice().into(), &tag)
            .map_err(|_| {
                "Encrypted blob decryption failed (wrong keychain key or tampered file)."
                    .to_string()
            })?;
        Ok(Some(buf))
    }

    /// Encrypts `plaintext` with a fresh random 24-byte nonce and writes it atomically with
    /// owner-only (`0600`) permissions on Unix.
    pub fn save_bytes(&self, plaintext: &[u8]) -> Result<(), String> {
        let overhead = (self.magic.len() + NONCE_BYTES + TAG_BYTES) as u64;
        if (plaintext.len() as u64).saturating_add(overhead) > self.max_bytes {
            return Err("Encrypted blob payload exceeds maximum allowed size.".to_string());
        }
        let key = self.get_or_create_key(true)?;
        let canonical_parent = match self.path.parent() {
            Some(p) => {
                ensure_safe_dir(p)?;
                Some(
                    canonical_local_path(p)
                        .map_err(|_| "Invalid encrypted blob parent directory.".to_string())?,
                )
            }
            None => None,
        };
        let mut nonce_bytes = [0u8; NONCE_BYTES];
        getrandom::fill(&mut nonce_bytes)
            .map_err(|_| "OS CSPRNG failed while generating nonce.".to_string())?;
        let nonce = XNonce::from(nonce_bytes);
        let mut aad = Vec::with_capacity(self.magic.len() + NONCE_BYTES);
        aad.extend_from_slice(&self.magic);
        aad.extend_from_slice(&nonce_bytes);

        let mut ct = Zeroizing::new(plaintext.to_vec());
        let cipher = XChaCha20Poly1305::new(&Key::from(*key));
        let tag = cipher
            .encrypt_inout_detached(&nonce, &aad, ct.as_mut_slice().into())
            .map_err(|_| "Encrypted blob encryption failed.".to_string())?;

        let mut out = Vec::with_capacity(aad.len() + ct.len() + tag.len());
        out.extend_from_slice(&aad);
        out.extend_from_slice(&ct);
        out.extend_from_slice(tag.as_slice());

        let written = atomic_write_file(
            &self.path,
            canonical_parent.as_deref(),
            &out,
            self.max_bytes,
        )
        .map_err(|e| format!("Failed to write encrypted blob atomically: {e}"))?;
        restrict_file_owner_only(&written);
        Ok(())
    }

    /// Reads, decrypts, and JSON-deserializes a blob payload.
    pub fn load_json<T: DeserializeOwned>(&self) -> Result<Option<T>, String> {
        let Some(buf) = self.load_bytes()? else {
            return Ok(None);
        };
        let value = serde_json::from_slice(&buf)
            .map_err(|_| "Decrypted blob payload is malformed.".to_string())?;
        Ok(Some(value))
    }

    /// JSON-serializes (into zeroizing memory), encrypts, and atomically writes `value`.
    pub fn save_json<T: Serialize>(&self, value: &T) -> Result<(), String> {
        let plaintext = Zeroizing::new(
            serde_json::to_vec(value).map_err(|_| "Failed to serialize blob data.".to_string())?,
        );
        self.save_bytes(&plaintext)
    }
}

/// Restricts a file to owner read/write (`0600`) on Unix platforms.
pub fn restrict_file_owner_only(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Platform clipboard backend abstraction for [`SecretClipboard`].
pub trait ClipboardBackend: Send + Sync {
    fn write_secret(&self, text: &str) -> Result<(), String>;
    fn read_text(&self) -> Result<Option<Zeroizing<String>>, String>;
    fn clear(&self) -> Result<(), String>;
}

#[derive(Default)]
struct GuardState {
    generation: u64,
    copied_hash: Option<Zeroizing<[u8; 32]>>,
}

/// Copies secrets to the OS clipboard (excluding history/cloud sync on Windows and passing
/// `--sensitive` to `wl-copy` on Wayland) and clears the clipboard only if it still holds the
/// exact secret hash we placed there.
#[derive(Clone)]
pub struct SecretClipboard {
    backend: Arc<dyn ClipboardBackend>,
    state: Arc<Mutex<GuardState>>,
}

impl SecretClipboard {
    pub fn new(backend: Arc<dyn ClipboardBackend>) -> Self {
        Self {
            backend,
            state: Arc::new(Mutex::new(GuardState::default())),
        }
    }

    pub fn system() -> Self {
        Self::new(Arc::new(OsClipboard))
    }

    pub fn copy_with_auto_clear(&self, secret: &str, clear_after: Duration) -> Result<u64, String> {
        if secret.len() > MAX_SECRET_CLIPBOARD_BYTES {
            return Err("Secret exceeds clipboard size limit.".to_string());
        }
        self.backend.write_secret(secret)?;
        let digest = sha256_bytes(secret.as_bytes());
        let gen = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.generation = st.generation.wrapping_add(1).max(1);
            st.copied_hash = Some(digest);
            st.generation
        };

        let me = self.clone();
        let _ = std::thread::Builder::new()
            .name("cael-clip-clear".to_string())
            .spawn(move || {
                std::thread::sleep(clear_after);
                let _ = me.clear_if_matching(gen);
            });

        Ok(gen)
    }

    pub fn clear_if_matching(&self, expected_gen: u64) -> Result<bool, String> {
        let expected_hash = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.generation != expected_gen {
                return Ok(false);
            }
            match st.copied_hash.as_ref() {
                Some(h) => h.clone(),
                None => return Ok(false),
            }
        };

        let current = self.backend.read_text()?;
        let matches = match current {
            Some(ref text) => {
                let current_hash = sha256_bytes(text.as_bytes());
                bool::from(current_hash.ct_eq(expected_hash.as_ref()))
            }
            None => false,
        };

        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.generation != expected_gen {
            return Ok(false);
        }
        st.copied_hash = None;
        if matches {
            self.backend.clear()?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn clear_now_if_owned(&self) -> Result<bool, String> {
        let current_gen = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.copied_hash.is_none() {
                return Ok(false);
            }
            st.generation
        };
        self.clear_if_matching(current_gen)
    }
}

fn sha256_bytes(data: &[u8]) -> Zeroizing<[u8; 32]> {
    let digest = Sha256::digest(data);
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&digest);
    out
}

struct OsClipboard;

#[cfg(target_os = "windows")]
impl ClipboardBackend for OsClipboard {
    fn write_secret(&self, text: &str) -> Result<(), String> {
        use crate::util::to_wide_null;
        use windows::core::w;
        use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW,
            SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
        };

        const CF_UNICODETEXT: u32 = 13;

        unsafe fn alloc_and_copy(bytes: &[u8]) -> Result<HANDLE, String> {
            let hmem =
                GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|_| "Clipboard alloc failed.")?;
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                return Err("Clipboard lock failed.".to_string());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(hmem);
            Ok(HANDLE(hmem.0))
        }

        unsafe {
            OpenClipboard(Some(HWND::default()))
                .map_err(|_| "Could not open Windows clipboard.".to_string())?;
            let result = (|| -> Result<(), String> {
                EmptyClipboard().map_err(|_| "Could not empty clipboard.".to_string())?;

                let wide = to_wide_null(text);
                let byte_len = wide.len().saturating_mul(2);
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, byte_len);
                let h_text = alloc_and_copy(bytes)?;
                if SetClipboardData(CF_UNICODETEXT, Some(h_text)).is_err() {
                    return Err("Could not set clipboard text.".to_string());
                }

                // Exclude from clipboard history, cloud sync, and monitor processing.
                let zero_dword = 0u32.to_le_bytes();
                let fmt_monitor =
                    RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
                if fmt_monitor != 0 {
                    if let Ok(h) = alloc_and_copy(&zero_dword) {
                        let _ = SetClipboardData(fmt_monitor, Some(h));
                    }
                }
                let fmt_history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
                if fmt_history != 0 {
                    if let Ok(h) = alloc_and_copy(&zero_dword) {
                        let _ = SetClipboardData(fmt_history, Some(h));
                    }
                }
                let fmt_cloud = RegisterClipboardFormatW(w!("CanUploadToCloudClipboard"));
                if fmt_cloud != 0 {
                    if let Ok(h) = alloc_and_copy(&zero_dword) {
                        let _ = SetClipboardData(fmt_cloud, Some(h));
                    }
                }
                Ok(())
            })();
            let _ = CloseClipboard();
            result
        }
    }

    fn read_text(&self) -> Result<Option<Zeroizing<String>>, String> {
        use windows::Win32::Foundation::{HGLOBAL, HWND};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

        const CF_UNICODETEXT: u32 = 13;

        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                return Ok(None);
            }
            if OpenClipboard(Some(HWND::default())).is_err() {
                return Ok(None);
            }
            let out = (|| -> Option<Zeroizing<String>> {
                let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
                let hglobal = HGLOBAL(handle.0);
                let byte_size = GlobalSize(hglobal);
                if byte_size == 0 || byte_size > MAX_SECRET_CLIPBOARD_BYTES * 4 {
                    return None;
                }
                let ptr = GlobalLock(hglobal) as *const u16;
                if ptr.is_null() {
                    return None;
                }
                let max_units = byte_size / 2;
                let slice = std::slice::from_raw_parts(ptr, max_units);
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let text = Zeroizing::new(String::from_utf16_lossy(&slice[..end]));
                let _ = GlobalUnlock(hglobal);
                Some(text)
            })();
            let _ = CloseClipboard();
            Ok(out)
        }
    }

    fn clear(&self) -> Result<(), String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};

        unsafe {
            OpenClipboard(Some(HWND::default()))
                .map_err(|_| "Could not open Windows clipboard to clear secret.".to_string())?;
            let res = EmptyClipboard().map_err(|_| "Could not empty clipboard.".to_string());
            let _ = CloseClipboard();
            res
        }
    }
}

#[cfg(not(target_os = "windows"))]
impl ClipboardBackend for OsClipboard {
    fn write_secret(&self, text: &str) -> Result<(), String> {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let candidates: &[(&str, &[&str])] = &[
            ("wl-copy", &["--sensitive"]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ];
        for (bin, args) in candidates {
            let mut cmd = Command::new(bin);
            crate::util::scrub_child_env(&mut cmd);
            if let Ok(mut child) = cmd
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                if let Ok(status) = child.wait() {
                    if status.success() {
                        return Ok(());
                    }
                }
            }
        }
        Err("No clipboard helper available (install wl-clipboard, xclip, or xsel).".to_string())
    }

    fn read_text(&self) -> Result<Option<Zeroizing<String>>, String> {
        use std::io::Read;
        use std::process::{Command, Stdio};

        let candidates: &[(&str, &[&str])] = &[
            ("wl-paste", &["--no-newline"]),
            ("xclip", &["-selection", "clipboard", "-o"]),
            ("xsel", &["--clipboard", "--output"]),
        ];
        for (bin, args) in candidates {
            let mut cmd = Command::new(bin);
            crate::util::scrub_child_env(&mut cmd);
            if let Ok(mut child) = cmd
                .args(*args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                let mut buf = Zeroizing::new(Vec::new());
                if let Some(stdout) = child.stdout.take() {
                    let _ = stdout
                        .take((MAX_SECRET_CLIPBOARD_BYTES + 1) as u64)
                        .read_to_end(&mut buf);
                }
                if let Ok(status) = child.wait() {
                    if status.success() && buf.len() <= MAX_SECRET_CLIPBOARD_BYTES {
                        return Ok(Some(Zeroizing::new(
                            String::from_utf8_lossy(&buf).into_owned(),
                        )));
                    }
                }
            }
        }
        Ok(None)
    }

    fn clear(&self) -> Result<(), String> {
        use std::process::{Command, Stdio};

        let candidates: &[(&str, &[&str])] = &[
            ("wl-copy", &["--clear"]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--clear"]),
        ];
        for (bin, args) in candidates {
            let mut cmd = Command::new(bin);
            crate::util::scrub_child_env(&mut cmd);
            if let Ok(mut child) = cmd
                .args(*args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Ok(status) = child.wait() {
                    if status.success() {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tempfile::TempDir;

    #[derive(Clone, Default)]
    struct MockKeyStore(Arc<Mutex<Option<Zeroizing<[u8; 32]>>>>);

    impl KeyStore for MockKeyStore {
        fn get_master_key(&self) -> Result<Option<Zeroizing<[u8; 32]>>, String> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn set_master_key(&self, key: &[u8; 32]) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(Zeroizing::new(*key));
            Ok(())
        }
    }

    #[derive(Clone, Default)]
    struct MockClipboard(Arc<Mutex<Option<String>>>);

    impl ClipboardBackend for MockClipboard {
        fn write_secret(&self, text: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(text.to_string());
            Ok(())
        }
        fn read_text(&self) -> Result<Option<Zeroizing<String>>, String> {
            Ok(self.0.lock().unwrap().clone().map(Zeroizing::new))
        }
        fn clear(&self) -> Result<(), String> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    #[test]
    fn test_encrypted_blob_roundtrip_tamper_wrong_key_and_magic() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("Cael").join("CaelTest").join("blob.cael");
        let ks = MockKeyStore::default();
        let store = EncryptedBlobStore::new(path.clone(), *b"CTEST1\0\x01", 64 * 1024, ks.clone());

        assert!(store.load_bytes().unwrap().is_none());

        let mut payload = BTreeMap::new();
        payload.insert("API_TOKEN".to_string(), "super-secret-value".to_string());
        store.save_json(&payload).unwrap();

        let disk = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&disk).contains("super-secret-value"));

        let loaded: BTreeMap<String, String> = store.load_json().unwrap().unwrap();
        assert_eq!(loaded, payload);

        // Wrong master key fails closed.
        let wrong_ks = MockKeyStore(Arc::new(Mutex::new(Some(Zeroizing::new([0xAA; 32])))));
        let wrong_store =
            EncryptedBlobStore::new(path.clone(), *b"CTEST1\0\x01", 64 * 1024, wrong_ks);
        assert!(wrong_store.load_bytes().is_err());

        // Wrong magic header fails closed.
        let bad_magic =
            EncryptedBlobStore::new(path.clone(), *b"OTHER1\0\x01", 64 * 1024, ks.clone());
        assert!(bad_magic.load_bytes().is_err());

        // Tampered ciphertext byte fails AEAD verification.
        let mut tampered = disk.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        std::fs::write(&path, &tampered).unwrap();
        assert!(store.load_bytes().is_err());

        // Truncated file fails cleanly.
        std::fs::write(&path, b"CTEST1").unwrap();
        assert!(store.load_bytes().is_err());

        // Oversized save rejected before touching keychain/disk.
        let tiny = EncryptedBlobStore::new(dir.path().join("tiny.cael"), *b"CTEST1\0\x01", 40, ks);
        assert!(tiny.save_bytes(&[0u8; 32]).is_err());
    }

    #[test]
    fn test_secret_clipboard_generation_guard_and_auto_clear() {
        let backend = Arc::new(MockClipboard::default());
        let clip = SecretClipboard::new(backend.clone());

        // Oversized secret rejected.
        assert!(clip
            .copy_with_auto_clear(
                &"a".repeat(MAX_SECRET_CLIPBOARD_BYTES + 1),
                Duration::from_secs(60)
            )
            .is_err());

        let g1 = clip
            .copy_with_auto_clear("secret-one", Duration::from_secs(60))
            .unwrap();
        // User copies something else before timer fires -> must NOT clear user content.
        backend.write_secret("user-text").unwrap();
        assert!(!clip.clear_if_matching(g1).unwrap());
        assert_eq!(backend.read_text().unwrap().unwrap().as_str(), "user-text");

        // Stale generation does not clear newer secret.
        let g2 = clip
            .copy_with_auto_clear("secret-two", Duration::from_secs(60))
            .unwrap();
        assert!(!clip.clear_if_matching(g1).unwrap());
        assert_eq!(backend.read_text().unwrap().unwrap().as_str(), "secret-two");
        assert!(clip.clear_now_if_owned().unwrap());
        assert!(backend.read_text().unwrap().is_none());
        assert!(!clip.clear_if_matching(g2).unwrap());

        // Auto-clear fires on matching secret (bounded poll avoids flaky fixed sleeps under CI/Wine).
        let _g3 = clip
            .copy_with_auto_clear("secret-three", Duration::from_millis(40))
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while backend.read_text().unwrap().is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(backend.read_text().unwrap().is_none());
    }
}
