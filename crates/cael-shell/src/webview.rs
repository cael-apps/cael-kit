use cael_core::AppMeta;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebViewLaunchOptions {
    pub ephemeral: bool,
    pub gpu_acceleration: bool,
    pub devtools: bool,
}

impl Default for WebViewLaunchOptions {
    fn default() -> Self {
        Self {
            ephemeral: true,
            gpu_acceleration: false,
            devtools: cfg!(debug_assertions),
        }
    }
}

/// Must be called before spawning any background threads or initializing GTK/EventLoop on Linux,
/// because `std::env::set_var` across concurrent threads is POSIX UB.
/// When `gpu_acceleration` is false and `WEBKIT_DISABLE_COMPOSITING_MODE` is unset, sets it to `"1"`
/// and marks `cael_core::util::mark_webkit_compositing_env_set()` so child processes scrub it.
pub fn init_linux_webkit_env_pre_threads(gpu_acceleration: bool) {
    #[cfg(not(target_os = "windows"))]
    {
        if !gpu_acceleration && std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_none() {
            std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
            cael_core::util::mark_webkit_compositing_env_set();
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = gpu_acceleration;
    }
}

pub fn build_webview2_browser_args(gpu_acceleration: bool) -> String {
    let mut args = String::from(
        "--disable-background-networking \
         --disable-component-update \
         --disable-domain-reliability \
         --disable-extensions \
         --disable-sync \
         --disable-speech-api \
         --disable-speech-synthesis-api \
         --disable-breakpad \
         --disable-crash-reporter \
         --disable-gpu-shader-disk-cache \
         --disk-cache-size=1 \
         --media-cache-size=1 \
         --renderer-process-limit=1 \
         --disable-features=SpareRendererForSitePerProcess,Translate,OptimizationHints,AutofillServerCommunication,MediaRouter,DialMediaRouteProvider,msEdgeLLM,msEdgeShoppingAssistant,msEdgeCollections,msEdgeSidebarV2,msSmartScreenProtection",
    );
    if !gpu_acceleration {
        args.push_str(" --disable-gpu --disable-gpu-compositing");
    }
    args
}

/// Removes the per-process ephemeral WebView2 profile directory on exit.
///
/// Because `tao::EventLoop::run(...) -> !` diverges on process exit without running main-stack
/// destructors, callers MUST flush pending config saves, drop the `WebView` and `WebContext`
/// first, and then call `ephemeral_guard.cleanup_now()` inside `Event::LoopDestroyed`.
#[derive(Debug)]
pub struct EphemeralProfileGuard(Option<PathBuf>);

impl EphemeralProfileGuard {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self(dir)
    }

    pub fn path(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    pub fn cleanup_now(&mut self) {
        let Some(dir) = self.0.take() else {
            return;
        };
        if cael_core::util::is_unc_or_device_path_str(&dir.to_string_lossy())
            || cael_core::util::symlink_targets_unc(&dir)
        {
            return;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&dir) {
            if cael_core::util::is_symlink_or_reparse_path(&dir, &meta) {
                return;
            }
        }
        for attempt in 0..4 {
            if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                break;
            }
            if attempt < 3 {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

impl Drop for EphemeralProfileGuard {
    fn drop(&mut self) {
        self.cleanup_now();
    }
}

#[cfg(target_os = "windows")]
fn is_windows_process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;
    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => {
            let mut exit_code = 0u32;
            let ok = unsafe { GetExitCodeProcess(handle, &mut exit_code) }.is_ok();
            let _ = unsafe { CloseHandle(handle) };
            !ok || exit_code == STILL_ACTIVE
        }
        Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

/// Cleans up orphaned per-process `WebView2*-ephemeral-<pid>` directories left behind by
/// previously crashed sessions (never touching the current process's active directory, any
/// concurrent live process's directory, or any persistent non-ephemeral profile).
pub fn cleanup_stale_ephemeral_profiles(meta: &AppMeta) {
    #[cfg(target_os = "windows")]
    {
        let my_pid = std::process::id();
        let root = meta.data_dir();
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if !name_str.starts_with("WebView2") {
                    continue;
                }
                let Some((_, pid_str)) = name_str.rsplit_once("-ephemeral-") else {
                    continue;
                };
                let Ok(pid) = pid_str.parse::<u32>() else {
                    continue;
                };
                if pid == my_pid || is_windows_process_alive(pid) {
                    continue;
                }
                if let Ok(m) = std::fs::symlink_metadata(&path) {
                    if !cael_core::util::is_symlink_or_reparse_path(&path, &m)
                        && m.file_type().is_dir()
                    {
                        let _ = std::fs::remove_dir_all(&path);
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = meta;
    }
}

pub fn prepare_web_context(
    meta: &AppMeta,
    opts: &WebViewLaunchOptions,
) -> (wry::WebContext, EphemeralProfileGuard) {
    if opts.ephemeral {
        if let Some(dir) = meta.ephemeral_webview_dir(opts.gpu_acceleration, std::process::id()) {
            let _ = std::fs::create_dir_all(&dir);
            (
                wry::WebContext::new(Some(dir.clone())),
                EphemeralProfileGuard::new(Some(dir)),
            )
        } else {
            (wry::WebContext::new(None), EphemeralProfileGuard::new(None))
        }
    } else {
        let dir = meta.webview_dir(opts.gpu_acceleration);
        let _ = std::fs::create_dir_all(&dir);
        (
            wry::WebContext::new(Some(dir)),
            EphemeralProfileGuard::new(None),
        )
    }
}

#[cfg(target_os = "windows")]
pub fn tune_webview2_runtime(webview: &wry::WebView) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings4, ICoreWebView2Settings5, ICoreWebView2Settings6, ICoreWebView2_19,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    };
    use windows::core::Interface;
    use wry::WebViewExtWindows;

    let controller = webview.controller();
    let Ok(core) = (unsafe { controller.CoreWebView2() }) else {
        return;
    };
    if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
        unsafe {
            let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
    }
    if let Ok(settings) = unsafe { core.Settings() } {
        unsafe {
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            let _ = settings.SetIsStatusBarEnabled(false);
        }
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            unsafe {
                let _ = s4.SetIsGeneralAutofillEnabled(false);
                let _ = s4.SetIsPasswordAutosaveEnabled(false);
            }
        }
        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            unsafe {
                let _ = s5.SetIsPinchZoomEnabled(false);
            }
        }
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            unsafe {
                let _ = s6.SetIsSwipeNavigationEnabled(false);
            }
        }
    }
}

pub fn custom_protocol_origin(scheme: &str) -> String {
    let clean: String = scheme
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '+' || *c == '.')
        .collect();
    let scheme = if clean.is_empty() { "cael" } else { &clean };
    if cfg!(target_os = "windows") {
        format!("http://{scheme}.localhost")
    } else {
        format!("{scheme}://localhost")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_launch_options_defaults_and_browser_args() {
        let opts = WebViewLaunchOptions::default();
        assert!(opts.ephemeral);
        assert!(!opts.gpu_acceleration);
        assert_eq!(opts.devtools, cfg!(debug_assertions));

        let low_mem = build_webview2_browser_args(false);
        assert!(low_mem.contains("--disable-background-networking"));
        assert!(low_mem.contains("SpareRendererForSitePerProcess"));
        assert!(low_mem.contains("--disk-cache-size=1"));
        assert!(low_mem.contains("--disable-gpu"));
        assert!(low_mem.contains("--disable-gpu-compositing"));

        let gpu_on = build_webview2_browser_args(true);
        assert!(gpu_on.contains("SpareRendererForSitePerProcess"));
        assert!(!gpu_on.contains("--disable-gpu "));
        assert!(!gpu_on.contains("--disable-gpu-compositing"));
    }

    #[test]
    fn test_ephemeral_profile_guard_cleanup_now_and_drop() {
        let tmp = TempDir::new().unwrap();
        let dir1 = tmp.path().join("WebView2-ephemeral-999991");
        std::fs::create_dir_all(dir1.join("EBWebView")).unwrap();
        std::fs::write(dir1.join("EBWebView").join("lock.dat"), b"test").unwrap();

        let mut guard = EphemeralProfileGuard::new(Some(dir1.clone()));
        assert_eq!(guard.path(), Some(dir1.as_path()));
        guard.cleanup_now();
        assert!(!dir1.exists());
        assert!(guard.path().is_none());
        // Second call is an idempotent no-op.
        guard.cleanup_now();

        let dir2 = tmp.path().join("WebView2-ephemeral-999992");
        std::fs::create_dir_all(&dir2).unwrap();
        std::fs::write(dir2.join("state.bin"), b"123").unwrap();
        {
            let _drop_guard = EphemeralProfileGuard::new(Some(dir2.clone()));
        }
        assert!(!dir2.exists());
    }

    #[test]
    fn test_custom_protocol_origin_format() {
        let origin = custom_protocol_origin("mdapp");
        #[cfg(target_os = "windows")]
        assert_eq!(origin, "http://mdapp.localhost");
        #[cfg(not(target_os = "windows"))]
        assert_eq!(origin, "mdapp://localhost");

        let sanitized = custom_protocol_origin("cael;evil://");
        #[cfg(target_os = "windows")]
        assert_eq!(sanitized, "http://caelevil.localhost");
        #[cfg(not(target_os = "windows"))]
        assert_eq!(sanitized, "caelevil://localhost");
    }
}
