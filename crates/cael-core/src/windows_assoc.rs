use crate::util::{self, is_unc_or_device_path_str, strip_verbatim_str};
use crate::AppMeta;
use std::path::{Path, PathBuf};

pub trait RegistryBackend {
    fn set_sz(&mut self, subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String>;
    fn get_sz(&self, subkey: &str, value_name: Option<&str>) -> Option<String>;
    fn has_value(&self, subkey: &str, value_name: &str) -> bool;
    fn delete_tree(&mut self, subkey: &str) -> Result<(), String>;
    fn delete_value(&mut self, subkey: &str, value_name: &str);
}

fn exe_file_name(meta: &AppMeta, exe_path: &Path) -> String {
    exe_path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| meta.exe_fallback_name())
}

pub fn register_with_backend<R: RegistryBackend>(
    reg: &mut R,
    base_subkey: &str,
    meta: &AppMeta,
    exe_path: &Path,
) -> Result<(), String> {
    let exe_str = strip_verbatim_str(exe_path);
    let exe_name = exe_file_name(meta, exe_path);
    let command = format!("\"{exe_str}\" \"%1\"");
    let icon = format!("\"{exe_str}\",0");

    let prog_root = format!(r"{base_subkey}\{}", meta.prog_id);
    reg.set_sz(&prog_root, None, meta.file_type_name)?;
    reg.set_sz(&prog_root, Some("FriendlyTypeName"), meta.file_type_name)?;
    reg.set_sz(&format!(r"{prog_root}\DefaultIcon"), None, &icon)?;
    reg.set_sz(&format!(r"{prog_root}\shell\open\command"), None, &command)?;

    let app_root = format!(r"{base_subkey}\Applications\{exe_name}");
    reg.set_sz(&app_root, Some("FriendlyAppName"), meta.display_name)?;
    reg.set_sz(&format!(r"{app_root}\shell\open\command"), None, &command)?;

    if !meta.file_extensions.is_empty() {
        let sup_types = format!(r"{app_root}\SupportedTypes");
        for ext in meta.file_extensions {
            reg.set_sz(&sup_types, Some(ext), "")?;
            reg.set_sz(
                &format!(r"{base_subkey}\{ext}\OpenWithProgids"),
                Some(meta.prog_id),
                "",
            )?;
        }
    }

    Ok(())
}

pub fn unregister_with_backend<R: RegistryBackend>(
    reg: &mut R,
    base_subkey: &str,
    meta: &AppMeta,
) -> Result<(), String> {
    reg.delete_tree(&format!(r"{base_subkey}\{}", meta.prog_id))?;
    let fallback_exe = meta.exe_fallback_name();
    let exe_name = std::env::current_exe()
        .map(|p| exe_file_name(meta, &p))
        .unwrap_or_else(|_| fallback_exe.clone());
    reg.delete_tree(&format!(r"{base_subkey}\Applications\{exe_name}"))?;
    if !exe_name.eq_ignore_ascii_case(&fallback_exe) {
        reg.delete_tree(&format!(r"{base_subkey}\Applications\{fallback_exe}"))?;
    }
    for ext in meta.file_extensions {
        reg.delete_value(
            &format!(r"{base_subkey}\{ext}\OpenWithProgids"),
            meta.prog_id,
        );
    }
    Ok(())
}

pub fn is_registered_with_backend<R: RegistryBackend>(
    reg: &R,
    base_subkey: &str,
    meta: &AppMeta,
    exe_path: &Path,
) -> bool {
    let exe_str = strip_verbatim_str(exe_path);
    let expected_cmd = format!("\"{exe_str}\" \"%1\"");

    let Some(actual_cmd) = reg.get_sz(
        &format!(r"{base_subkey}\{}\shell\open\command", meta.prog_id),
        None,
    ) else {
        return false;
    };
    if !actual_cmd.eq_ignore_ascii_case(&expected_cmd) {
        return false;
    }
    meta.file_extensions.iter().all(|ext| {
        reg.has_value(
            &format!(r"{base_subkey}\{ext}\OpenWithProgids"),
            meta.prog_id,
        )
    })
}

fn desktop_entry_path_in(data_dir: &Path, meta: &AppMeta) -> PathBuf {
    data_dir.join("applications").join(meta.desktop_filename())
}

fn sanitize_desktop_field(raw: &str) -> String {
    raw.replace(['\r', '\n', '\0'], " ")
}

pub fn format_desktop_entry(meta: &AppMeta, exe_path: &Path) -> String {
    let raw = strip_verbatim_str(exe_path);
    let escaped_exec = raw
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`")
        .replace('%', "%%");
    let name = sanitize_desktop_field(meta.display_name);
    let comment = sanitize_desktop_field(meta.description);
    let categories = sanitize_desktop_field(meta.desktop_categories);
    let mime_line = if meta.mime_types.is_empty() {
        String::new()
    } else {
        let joined: Vec<String> = meta
            .mime_types
            .iter()
            .map(|m| sanitize_desktop_field(m))
            .collect();
        format!("MimeType={};\n", joined.join(";"))
    };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec=\"{escaped_exec}\" %f\n\
         Terminal=false\n\
         Categories={categories}\n\
         {mime_line}\
         StartupNotify=true\n"
    )
}

pub fn register_desktop_entry_in(
    data_dir: &Path,
    meta: &AppMeta,
    exe_path: &Path,
) -> Result<PathBuf, String> {
    let desktop_path = desktop_entry_path_in(data_dir, meta);
    if let Some(parent) = desktop_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let content = format_desktop_entry(meta, exe_path);
    std::fs::write(&desktop_path, content).map_err(|e| e.to_string())?;
    Ok(desktop_path)
}

pub fn unregister_desktop_entry_in(data_dir: &Path, meta: &AppMeta) -> Result<PathBuf, String> {
    let desktop_path = desktop_entry_path_in(data_dir, meta);
    match std::fs::remove_file(&desktop_path) {
        Ok(()) => Ok(desktop_path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(desktop_path),
        Err(e) => Err(e.to_string()),
    }
}

pub fn is_desktop_entry_registered_in(data_dir: &Path, meta: &AppMeta) -> bool {
    desktop_entry_path_in(data_dir, meta).is_file()
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{
        is_registered_with_backend, register_with_backend, unregister_with_backend, RegistryBackend,
    };
    use crate::util::to_wide_null;
    use crate::AppMeta;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD,
        REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::Shell::{
        SHChangeNotify, ShellExecuteW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    struct RegKey(HKEY);

    impl Drop for RegKey {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn reg_create(subkey: &str) -> Result<RegKey, String> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), &mut hkey) };
        if status.is_ok() {
            Ok(RegKey(hkey))
        } else {
            Err(format!("RegCreateKeyW({subkey}) failed: {:?}", status))
        }
    }

    fn reg_open_read(subkey: &str) -> Option<RegKey> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if status.is_ok() {
            Some(RegKey(hkey))
        } else {
            None
        }
    }

    fn reg_open_write(subkey: &str) -> Option<RegKey> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                Some(0),
                KEY_WRITE,
                &mut hkey,
            )
        };
        if status.is_ok() {
            Some(RegKey(hkey))
        } else {
            None
        }
    }

    fn reg_set_sz(key: &RegKey, value_name: Option<&str>, data: &str) -> Result<(), String> {
        let name_wide = value_name.map(to_wide_null);
        let name_ptr = match &name_wide {
            Some(w) => PCWSTR(w.as_ptr()),
            None => PCWSTR::null(),
        };
        let data_wide = to_wide_null(data);
        let bytes = unsafe {
            std::slice::from_raw_parts(data_wide.as_ptr() as *const u8, data_wide.len() * 2)
        };
        let status = unsafe { RegSetValueExW(key.0, name_ptr, Some(0), REG_SZ, Some(bytes)) };
        if status.is_ok() {
            Ok(())
        } else {
            Err(format!("RegSetValueExW failed: {:?}", status))
        }
    }

    fn reg_get_sz(key: &RegKey, value_name: Option<&str>) -> Option<String> {
        let name_wide = value_name.map(to_wide_null);
        let name_ptr = match &name_wide {
            Some(w) => PCWSTR(w.as_ptr()),
            None => PCWSTR::null(),
        };
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        if !status.is_ok() || kind != REG_SZ || size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if !status.is_ok() {
            return None;
        }
        let u16_slice =
            unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u16, (size as usize) / 2) };
        let end = u16_slice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(u16_slice.len());
        Some(String::from_utf16_lossy(&u16_slice[..end]))
    }

    fn reg_has_value(key: &RegKey, value_name: &str) -> bool {
        let name_wide = to_wide_null(value_name);
        let mut size = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name_wide.as_ptr()),
                None,
                None,
                None,
                Some(&mut size),
            )
        };
        status.is_ok()
    }

    fn reg_delete_tree(subkey: &str) -> Result<(), String> {
        let wide = to_wide_null(subkey);
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
        if status.is_ok() || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("RegDeleteTreeW({subkey}) failed: {:?}", status))
        }
    }

    fn reg_delete_value(subkey: &str, value_name: &str) {
        if let Some(key) = reg_open_write(subkey) {
            let wide = to_wide_null(value_name);
            let _ = unsafe { RegDeleteValueW(key.0, PCWSTR(wide.as_ptr())) };
        }
    }

    struct HkcuRegistry;

    impl RegistryBackend for HkcuRegistry {
        fn set_sz(
            &mut self,
            subkey: &str,
            value_name: Option<&str>,
            data: &str,
        ) -> Result<(), String> {
            let key = reg_create(subkey)?;
            reg_set_sz(&key, value_name, data)
        }

        fn get_sz(&self, subkey: &str, value_name: Option<&str>) -> Option<String> {
            let key = reg_open_read(subkey)?;
            reg_get_sz(&key, value_name)
        }

        fn has_value(&self, subkey: &str, value_name: &str) -> bool {
            reg_open_read(subkey).is_some_and(|key| reg_has_value(&key, value_name))
        }

        fn delete_tree(&mut self, subkey: &str) -> Result<(), String> {
            reg_delete_tree(subkey)
        }

        fn delete_value(&mut self, subkey: &str, value_name: &str) {
            reg_delete_value(subkey, value_name);
        }
    }

    pub fn register(meta: &AppMeta) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        register_with_backend(&mut HkcuRegistry, r"Software\Classes", meta, &exe)?;
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
        Ok(())
    }

    pub fn unregister(meta: &AppMeta) -> Result<(), String> {
        unregister_with_backend(&mut HkcuRegistry, r"Software\Classes", meta)?;
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
        Ok(())
    }

    pub fn is_registered(meta: &AppMeta) -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        is_registered_with_backend(&HkcuRegistry, r"Software\Classes", meta, &exe)
    }

    pub(super) fn shell_execute_open(target: &str) -> Result<(), String> {
        let wide = to_wide_null(target);
        let hinst = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if (hinst.0 as isize) <= 32 {
            Err(format!(
                "ShellExecuteW failed with code {}",
                hinst.0 as isize
            ))
        } else {
            Ok(())
        }
    }

    pub(super) fn reveal_in_explorer_os(clean: &str, _path: &Path) -> Result<(), String> {
        if clean.contains('"') {
            return Err("Invalid path for Explorer reveal".to_string());
        }
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{clean}\""))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn open_default_apps_settings() -> Result<(), String> {
        shell_execute_open("ms-settings:defaultapps")
    }

    pub fn is_system_dark_mode() -> bool {
        let Some(key) =
            reg_open_read(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        else {
            return false;
        };
        let mut kind = REG_VALUE_TYPE::default();
        let mut value = 1u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                w!("AppsUseLightTheme"),
                None,
                Some(&mut kind),
                Some(&mut value as *mut u32 as *mut u8),
                Some(&mut size),
            )
        };
        status.is_ok() && kind == REG_DWORD && value == 0
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{
        is_desktop_entry_registered_in, register_desktop_entry_in, unregister_desktop_entry_in,
    };
    use crate::AppMeta;
    use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
    use std::path::Path;
    use std::process::Command;

    const FILE_URI_ENCODE_SET: &AsciiSet = &CONTROLS
        .add(b' ')
        .add(b'"')
        .add(b'\'')
        .add(b'#')
        .add(b'%')
        .add(b'<')
        .add(b'>')
        .add(b'?')
        .add(b'`')
        .add(b'{')
        .add(b'}')
        .add(b'\\');

    fn spawn_xdg_open(target: &str) -> Result<(), String> {
        let mut cmd = Command::new("xdg-open");
        crate::util::scrub_child_env(&mut cmd);
        cmd.arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub(super) fn shell_execute_open(target: &str) -> Result<(), String> {
        spawn_xdg_open(target)
    }

    pub(super) fn reveal_in_explorer_os(clean: &str, path: &Path) -> Result<(), String> {
        let encoded = utf8_percent_encode(clean, FILE_URI_ENCODE_SET).to_string();
        let file_uri = if encoded.starts_with('/') {
            format!("file://{encoded}")
        } else {
            format!("file:///{encoded}")
        };
        let fallback_dir = path.parent().unwrap_or(path).to_string_lossy().into_owned();
        let _ = std::thread::Builder::new()
            .name("cael-reveal-file".to_string())
            .spawn(move || {
                let mut gdbus = Command::new("gdbus");
                crate::util::scrub_child_env(&mut gdbus);
                let ok = gdbus
                    .args([
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.FileManager1",
                        "--object-path",
                        "/org/freedesktop/FileManager1",
                        "--method",
                        "org.freedesktop.FileManager1.ShowItems",
                        &format!("['{file_uri}']"),
                        "",
                    ])
                    .output()
                    .is_ok_and(|o| o.status.success());
                if !ok {
                    let _ = spawn_xdg_open(&fallback_dir);
                }
            });
        Ok(())
    }

    pub fn register(meta: &AppMeta) -> Result<(), String> {
        let data_dir = dirs::data_local_dir()
            .ok_or_else(|| "Unable to locate XDG data directory".to_string())?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let desktop_path = register_desktop_entry_in(&data_dir, meta, &exe)?;
        if let Some(apps_dir) = desktop_path.parent() {
            let mut cmd = Command::new("update-desktop-database");
            crate::util::scrub_child_env(&mut cmd);
            let _ = cmd.arg(apps_dir).output();
        }
        if !meta.mime_types.is_empty() {
            let desktop_name = meta.desktop_filename();
            let mut cmd = Command::new("xdg-mime");
            crate::util::scrub_child_env(&mut cmd);
            cmd.arg("default").arg(&desktop_name);
            for mime in meta.mime_types {
                cmd.arg(mime);
            }
            let _ = cmd.output();
        }
        Ok(())
    }

    pub fn unregister(meta: &AppMeta) -> Result<(), String> {
        let data_dir = dirs::data_local_dir()
            .ok_or_else(|| "Unable to locate XDG data directory".to_string())?;
        let desktop_path = unregister_desktop_entry_in(&data_dir, meta)?;
        if let Some(apps_dir) = desktop_path.parent() {
            let mut cmd = Command::new("update-desktop-database");
            crate::util::scrub_child_env(&mut cmd);
            let _ = cmd.arg(apps_dir).output();
        }
        Ok(())
    }

    pub fn is_registered(meta: &AppMeta) -> bool {
        let Some(data_dir) = dirs::data_local_dir() else {
            return false;
        };
        is_desktop_entry_registered_in(&data_dir, meta)
    }

    pub fn open_default_apps_settings() -> Result<(), String> {
        Ok(())
    }

    pub fn is_system_dark_mode() -> bool {
        if let Ok(output) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
                if text.contains("prefer-dark") {
                    return true;
                }
                if text.contains("prefer-light") || text.contains("default") {
                    return false;
                }
            }
        }
        if let Ok(output) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
                if text.contains("dark") {
                    return true;
                }
            }
        }
        std::env::var("GTK_THEME")
            .map(|v| v.to_ascii_lowercase().contains("dark"))
            .unwrap_or(false)
    }
}

pub use platform::{
    is_registered, is_system_dark_mode, open_default_apps_settings, register, unregister,
};

pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.chars().any(|c| c.is_control()) || util::contains_bidi_control(trimmed) {
        return Err("Refused external URL with control or BiDi characters".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:"))
    {
        return Err("Refused unsafe external URL".to_string());
    }
    platform::shell_execute_open(trimmed)
}

pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let clean = strip_verbatim_str(path);
    if is_unc_or_device_path_str(&clean)
        || util::has_ntfs_ads_colon(path)
        || util::symlink_targets_unc(path)
        || !path.exists()
    {
        return Err("Invalid path for file reveal".to_string());
    }
    platform::reveal_in_explorer_os(&clean, path)
}

pub fn open_folder(path: &Path) -> Result<(), String> {
    let clean = strip_verbatim_str(path);
    if is_unc_or_device_path_str(&clean)
        || util::has_ntfs_ads_colon(path)
        || util::symlink_targets_unc(path)
        || !path.is_dir()
    {
        return Err("Invalid directory path".to_string());
    }
    platform::shell_execute_open(&clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const JSON_META: AppMeta = AppMeta {
        display_name: "CaelJson",
        slug: "caeljson",
        winget_id: "Cael.CaelJson",
        repo_owner: "cael-apps",
        repo_slug: "caeljson",
        description: "Fast offline JSON viewer",
        prog_id: "CaelJson.Document",
        file_type_name: "JSON Document",
        file_extensions: &[".json", ".jsonl"],
        mime_types: &["application/json"],
        desktop_categories: "Utility;Viewer;",
    };

    const DIR_META: AppMeta = AppMeta {
        display_name: "CaelDir",
        slug: "caeldir",
        winget_id: "Cael.CaelDir",
        repo_owner: "cael-apps",
        repo_slug: "caeldir",
        description: "Fast disk usage analyzer",
        prog_id: "CaelDir.Folder",
        file_type_name: "Directory",
        file_extensions: &[],
        mime_types: &[],
        desktop_categories: "Utility;Filesystem;",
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
        fn set_sz(
            &mut self,
            subkey: &str,
            value_name: Option<&str>,
            data: &str,
        ) -> Result<(), String> {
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
    fn test_hkcu_association_roundtrip_and_empty_extensions() {
        let mut reg = InMemoryRegistry::default();
        let test_key = r"Software\Classes";
        let fake_exe = PathBuf::from(r"C:\Apps\CaelJson\caeljson.exe");

        assert!(!is_registered_with_backend(
            &reg, test_key, &JSON_META, &fake_exe
        ));
        register_with_backend(&mut reg, test_key, &JSON_META, &fake_exe).unwrap();
        assert!(is_registered_with_backend(
            &reg, test_key, &JSON_META, &fake_exe
        ));
        unregister_with_backend(&mut reg, test_key, &JSON_META).unwrap();
        assert!(!is_registered_with_backend(
            &reg, test_key, &JSON_META, &fake_exe
        ));

        let mut dir_reg = InMemoryRegistry::default();
        let dir_exe = PathBuf::from(r"C:\Apps\CaelDir\caeldir.exe");
        register_with_backend(&mut dir_reg, test_key, &DIR_META, &dir_exe).unwrap();
        assert!(is_registered_with_backend(
            &dir_reg, test_key, &DIR_META, &dir_exe
        ));
        unregister_with_backend(&mut dir_reg, test_key, &DIR_META).unwrap();
        assert!(!is_registered_with_backend(
            &dir_reg, test_key, &DIR_META, &dir_exe
        ));
    }

    #[test]
    fn test_desktop_entry_registration_with_and_without_mime_types() {
        let dir = tempfile::TempDir::new().unwrap();
        let exe = PathBuf::from("/opt/caeldir/bin/caeldir");

        let created = register_desktop_entry_in(dir.path(), &DIR_META, &exe).unwrap();
        assert!(is_desktop_entry_registered_in(dir.path(), &DIR_META));
        let text = std::fs::read_to_string(&created).unwrap();
        assert!(text.contains("Name=CaelDir"));
        assert!(!text.contains("MimeType="));

        unregister_desktop_entry_in(dir.path(), &DIR_META).unwrap();
        assert!(!is_desktop_entry_registered_in(dir.path(), &DIR_META));
    }

    #[test]
    fn test_open_external_url_rejects_unsafe_schemes() {
        assert!(open_external_url("javascript:alert(1)").is_err());
        assert!(open_external_url("file:///C:/Windows/win.ini").is_err());
        assert!(open_external_url("https://example.com/\u{202E}exe").is_err());
        assert!(open_external_url("https://example.com/\nX").is_err());
    }
}
