//! Pure-Rust catalog, CLDR plural, and BiDi-safe localization engine.

pub mod catalog;
pub mod format;
pub mod plural;
pub mod tag;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use catalog::{decompress_catalog_gzip, parse_and_sanitize_catalog};
pub use format::{interpolate, strip_unsafe_bidi_controls};
pub use plural::cldr_cardinal_category;
pub use tag::{resolve_fallback_chain, sanitize_config_language, sanitize_locale_tag};

/// Default fallback locale when no better match is available.
pub const DEFAULT_LOCALE: &str = "en-US";
/// Maximum accepted length (bytes/chars) for a BCP 47 locale tag.
pub const MAX_LOCALE_TAG_LEN: usize = 35;
/// Maximum number of fallback hops returned by [`resolve_fallback_chain`].
pub const MAX_FALLBACK_HOPS: usize = 8;
/// Maximum number of translation keys allowed in a single catalog.
pub const MAX_CATALOG_KEYS: usize = 5_000;
/// Maximum length (in Unicode scalar values) of a catalog key.
pub const MAX_KEY_LEN: usize = 128;
/// Maximum length (in Unicode scalar values) of a catalog value.
pub const MAX_VALUE_LEN: usize = 4_096;
/// Maximum allowed decompressed byte size for a gzipped catalog.
pub const MAX_DECOMPRESSED_BYTES: usize = 1_048_576;

/// Base text direction for a locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextDir {
    #[default]
    Ltr,
    Rtl,
}

impl TextDir {
    /// Returns `"ltr"` or `"rtl"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }
}

/// Optional `_meta` header inside a locale catalog.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LocaleMeta {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "nativeName")]
    pub native_name: String,
    #[serde(default)]
    pub dir: TextDir,
    #[serde(default)]
    pub fallback: Option<String>,
}

/// CLDR cardinal plural categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

/// Pluralized message forms keyed by CLDR cardinal category.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluralForms {
    #[serde(default)]
    pub zero: Option<String>,
    #[serde(default)]
    pub one: Option<String>,
    #[serde(default)]
    pub two: Option<String>,
    #[serde(default)]
    pub few: Option<String>,
    #[serde(default)]
    pub many: Option<String>,
    pub other: String,
}

impl PluralForms {
    /// Returns the template for `category`, falling back to `other` if omitted.
    pub fn select(&self, category: PluralCategory) -> &str {
        match category {
            PluralCategory::Zero => self.zero.as_deref(),
            PluralCategory::One => self.one.as_deref(),
            PluralCategory::Two => self.two.as_deref(),
            PluralCategory::Few => self.few.as_deref(),
            PluralCategory::Many => self.many.as_deref(),
            PluralCategory::Other => None,
        }
        .unwrap_or(&self.other)
    }
}

/// A catalog entry: either a plain string or a set of CLDR plural forms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CatalogValue {
    Text(String),
    Plural(PluralForms),
}

/// A parsed and sanitized locale catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCatalog {
    pub meta: LocaleMeta,
    pub strings: BTreeMap<String, CatalogValue>,
    /// True iff the source JSON `_meta` object explicitly included a `"dir"` field.
    pub dir_explicit: bool,
}

/// Lightweight summary of an available locale for UI pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocaleSummary {
    pub code: String,
    pub name: String,
    pub native_name: String,
    pub dir: TextDir,
    pub source: String,
}

/// Non-fatal warning encountered while loading optional/user locale catalogs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadWarning {
    pub file: String,
    pub message: String,
}

/// Runtime string lookup and formatting engine bound to an active locale.
#[derive(Debug, Clone)]
pub struct Localizer {
    active_locale: String,
    dir: TextDir,
    strings: BTreeMap<String, CatalogValue>,
}

impl Localizer {
    /// Creates a new [`Localizer`] from a resolved locale and merged string table.
    pub fn new(
        active_locale: String,
        dir: TextDir,
        strings: BTreeMap<String, CatalogValue>,
    ) -> Self {
        Self {
            active_locale,
            dir,
            strings,
        }
    }

    /// Returns the active canonical locale tag.
    pub fn active_locale(&self) -> &str {
        &self.active_locale
    }

    /// Returns the base text direction of the active locale.
    pub fn dir(&self) -> TextDir {
        self.dir
    }

    /// Returns the merged string table.
    pub fn strings(&self) -> &BTreeMap<String, CatalogValue> {
        &self.strings
    }

    /// Looks up a plain message by key, returning the key itself if missing.
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        match self.strings.get(key) {
            Some(CatalogValue::Text(s)) => s.as_str(),
            Some(CatalogValue::Plural(p)) => p.other.as_str(),
            None => key,
        }
    }

    /// Looks up a message by key and performs single-pass placeholder interpolation.
    pub fn t_fmt(&self, key: &str, vars: &[(&str, &str)]) -> String {
        interpolate(self.t(key), vars)
    }

    /// Selects the CLDR cardinal plural form for `count` and interpolates `vars`.
    pub fn t_plural(&self, key: &str, count: u64, vars: &[(&str, &str)]) -> String {
        let template = match self.strings.get(key) {
            Some(CatalogValue::Plural(forms)) => {
                let category = cldr_cardinal_category(&self.active_locale, count as f64);
                forms.select(category)
            }
            Some(CatalogValue::Text(s)) => s.as_str(),
            None => key,
        };
        if vars.iter().any(|(k, _)| *k == "count") {
            return interpolate(template, vars);
        }
        let count_str = count.to_string();
        let mut with_count = Vec::with_capacity(vars.len() + 1);
        with_count.push(("count", count_str.as_str()));
        with_count.extend_from_slice(vars);
        interpolate(template, &with_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_plural_missing_branch_falls_back_to_other() {
        let mut strings = BTreeMap::new();
        strings.insert(
            "files".to_string(),
            CatalogValue::Plural(PluralForms {
                one: Some("ملف واحد".to_string()),
                other: "{count} ملفات".to_string(),
                ..PluralForms::default()
            }),
        );
        let loc = Localizer::new("ar".to_string(), TextDir::Rtl, strings);
        assert_eq!(loc.dir(), TextDir::Rtl);
        assert_eq!(loc.dir().as_str(), "rtl");
        assert_eq!(loc.active_locale(), "ar");
        assert_eq!(loc.t_plural("files", 1, &[]), "ملف واحد");
        // Arabic count 3 maps to Few, which is missing -> falls back to `other`.
        assert_eq!(loc.t_plural("files", 3, &[]), "3 ملفات");
        // Caller-supplied `count` overrides automatic formatting.
        assert_eq!(loc.t_plural("files", 3, &[("count", "٣")]), "٣ ملفات");
        // Missing key returns the key itself.
        assert_eq!(loc.t("missing.key"), "missing.key");
        assert_eq!(loc.t_fmt("missing.key", &[("a", "b")]), "missing.key");
    }
}
