use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppMeta {
    pub display_name: &'static str,
    pub slug: &'static str,
    pub winget_id: &'static str,
    pub repo_owner: &'static str,
    pub repo_slug: &'static str,
    pub description: &'static str,
    pub prog_id: &'static str,
    pub file_type_name: &'static str,
    pub file_extensions: &'static [&'static str],
    pub mime_types: &'static [&'static str],
    pub desktop_categories: &'static str,
}

impl AppMeta {
    pub fn config_dir(&self) -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        self.config_dir_with_base(&base)
    }

    pub fn config_dir_with_base(&self, base: &Path) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            base.join("Cael").join(self.display_name)
        }
        #[cfg(not(target_os = "windows"))]
        {
            base.join("cael").join(self.slug)
        }
    }

    pub fn data_dir(&self) -> PathBuf {
        let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        self.data_dir_with_base(&base)
    }

    pub fn data_dir_with_base(&self, base: &Path) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            base.join("Cael").join(self.display_name)
        }
        #[cfg(not(target_os = "windows"))]
        {
            base.join("cael").join(self.slug)
        }
    }

    pub fn config_toml_path(&self) -> PathBuf {
        self.config_dir().join("config.toml")
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.config_dir().join("themes")
    }

    pub fn themes_dir_with_base(&self, base: &Path) -> PathBuf {
        self.config_dir_with_base(base).join("themes")
    }

    pub fn shared_themes_dir() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        Self::shared_themes_dir_with_base(&base)
    }

    pub fn shared_themes_dir_with_base(base: &Path) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            base.join("Cael").join("themes")
        }
        #[cfg(not(target_os = "windows"))]
        {
            base.join("cael").join("themes")
        }
    }

    pub fn locales_dir(&self) -> PathBuf {
        self.config_dir().join("locales")
    }

    pub fn locales_dir_with_base(&self, base: &Path) -> PathBuf {
        self.config_dir_with_base(base).join("locales")
    }

    pub fn shared_locales_dir() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        Self::shared_locales_dir_with_base(&base)
    }

    pub fn shared_locales_dir_with_base(base: &Path) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            base.join("Cael").join("locales")
        }
        #[cfg(not(target_os = "windows"))]
        {
            base.join("cael").join("locales")
        }
    }

    pub fn fonts_dir(&self) -> PathBuf {
        self.config_dir().join("fonts")
    }

    pub fn fonts_dir_with_base(&self, base: &Path) -> PathBuf {
        self.config_dir_with_base(base).join("fonts")
    }

    pub fn shared_fonts_dir() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        Self::shared_fonts_dir_with_base(&base)
    }

    pub fn shared_fonts_dir_with_base(base: &Path) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            base.join("Cael").join("fonts")
        }
        #[cfg(not(target_os = "windows"))]
        {
            base.join("cael").join("fonts")
        }
    }

    pub fn custom_css_path(&self) -> PathBuf {
        self.config_dir().join("custom.css")
    }

    pub fn webview_dir(&self, gpu_acceleration: bool) -> PathBuf {
        #[cfg(target_os = "windows")]
        {
            self.data_dir().join(if gpu_acceleration {
                "WebView2-gpu"
            } else {
                "WebView2"
            })
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = gpu_acceleration;
            self.data_dir().join("WebKit")
        }
    }

    pub fn ephemeral_webview_dir(&self, gpu_acceleration: bool, pid: u32) -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            let suffix = if gpu_acceleration { "-gpu" } else { "" };
            Some(
                self.data_dir()
                    .join(format!("WebView2{suffix}-ephemeral-{pid}")),
            )
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (gpu_acceleration, pid);
            None
        }
    }

    pub fn repo_url(&self) -> String {
        format!("https://github.com/{}/{}", self.repo_owner, self.repo_slug)
    }

    pub fn desktop_filename(&self) -> String {
        format!("{}.desktop", self.slug)
    }

    pub fn exe_fallback_name(&self) -> String {
        format!("{}.exe", self.slug)
    }

    pub fn user_agent(&self, version: &str) -> String {
        format!("{}/{}", self.display_name, version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_META: AppMeta = AppMeta {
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

    #[test]
    fn test_app_meta_paths_and_strings() {
        let base = Path::new("base");
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                SAMPLE_META.config_dir_with_base(base),
                base.join("Cael").join("CaelJson")
            );
            assert_eq!(
                SAMPLE_META.data_dir_with_base(base),
                base.join("Cael").join("CaelJson")
            );
            assert!(SAMPLE_META.webview_dir(false).ends_with("WebView2"));
            assert!(SAMPLE_META.webview_dir(true).ends_with("WebView2-gpu"));
            assert!(SAMPLE_META
                .ephemeral_webview_dir(false, 42)
                .unwrap()
                .ends_with("WebView2-ephemeral-42"));
            assert!(SAMPLE_META
                .ephemeral_webview_dir(true, 42)
                .unwrap()
                .ends_with("WebView2-gpu-ephemeral-42"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                SAMPLE_META.config_dir_with_base(base),
                base.join("cael").join("caeljson")
            );
            assert_eq!(
                SAMPLE_META.data_dir_with_base(base),
                base.join("cael").join("caeljson")
            );
            assert!(SAMPLE_META.webview_dir(false).ends_with("WebKit"));
            assert!(SAMPLE_META.webview_dir(true).ends_with("WebKit"));
            assert_eq!(SAMPLE_META.ephemeral_webview_dir(false, 42), None);
        }

        assert_eq!(
            SAMPLE_META.repo_url(),
            "https://github.com/cael-apps/caeljson"
        );
        assert_eq!(SAMPLE_META.desktop_filename(), "caeljson.desktop");
        assert_eq!(SAMPLE_META.exe_fallback_name(), "caeljson.exe");
        assert_eq!(SAMPLE_META.user_agent("0.1.0"), "CaelJson/0.1.0");
    }

    #[test]
    fn test_locales_dir_paths() {
        let base = Path::new("base");
        let meta = AppMeta {
            display_name: "CaelFoo",
            slug: "caelfoo",
            ..SAMPLE_META
        };
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                meta.locales_dir_with_base(base),
                base.join("Cael").join("CaelFoo").join("locales")
            );
            assert_eq!(
                AppMeta::shared_locales_dir_with_base(base),
                base.join("Cael").join("locales")
            );
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                meta.locales_dir_with_base(base),
                base.join("cael").join("caelfoo").join("locales")
            );
            assert_eq!(
                AppMeta::shared_locales_dir_with_base(base),
                base.join("cael").join("locales")
            );
        }
    }

    #[test]
    fn test_themes_dir_paths() {
        let base = Path::new("base");
        let meta = AppMeta {
            display_name: "CaelFoo",
            slug: "caelfoo",
            ..SAMPLE_META
        };
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                meta.themes_dir_with_base(base),
                base.join("Cael").join("CaelFoo").join("themes")
            );
            assert_eq!(
                AppMeta::shared_themes_dir_with_base(base),
                base.join("Cael").join("themes")
            );
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                meta.themes_dir_with_base(base),
                base.join("cael").join("caelfoo").join("themes")
            );
            assert_eq!(
                AppMeta::shared_themes_dir_with_base(base),
                base.join("cael").join("themes")
            );
        }
    }

    #[test]
    fn test_fonts_dir_paths() {
        let base = Path::new("base");
        let meta = AppMeta {
            display_name: "CaelFoo",
            slug: "caelfoo",
            ..SAMPLE_META
        };
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                meta.fonts_dir_with_base(base),
                base.join("Cael").join("CaelFoo").join("fonts")
            );
            assert_eq!(
                AppMeta::shared_fonts_dir_with_base(base),
                base.join("Cael").join("fonts")
            );
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                meta.fonts_dir_with_base(base),
                base.join("cael").join("caelfoo").join("fonts")
            );
            assert_eq!(
                AppMeta::shared_fonts_dir_with_base(base),
                base.join("cael").join("fonts")
            );
        }
    }
}
