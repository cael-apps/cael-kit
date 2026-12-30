pub mod app_meta;
pub mod chunked_reader;
pub mod fonts;
pub mod i18n;
pub mod metrics;
#[cfg(feature = "redactor")]
pub mod redactor;
#[cfg(feature = "secrets")]
pub mod secrets;
pub mod single_instance;
pub mod storage;
pub mod themes;
pub mod updater;
pub mod util;
pub mod watcher;
pub mod windows_assoc;

pub use app_meta::AppMeta;
