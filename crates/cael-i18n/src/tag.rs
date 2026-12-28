//! BCP 47 locale tag sanitization, alias normalization, and fallback chain resolution.

use std::collections::HashMap;

use crate::{DEFAULT_LOCALE, MAX_FALLBACK_HOPS, MAX_LOCALE_TAG_LEN};

/// Validates and canonicalizes a BCP 47-style locale tag.
///
/// Normalizes `_` to `-`, lowercases the primary language subtag (2–3 ASCII letters),
/// title-cases a 4-letter script subtag, and uppercases a 2-letter or 3-digit region
/// subtag. Returns `None` if empty, longer than [`crate::MAX_LOCALE_TAG_LEN`], or
/// structurally invalid.
pub fn sanitize_locale_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_LOCALE_TAG_LEN {
        return None;
    }

    let mut out = String::with_capacity(trimmed.len());
    let mut in_extension = false;

    for (idx, part) in trimmed.split(['-', '_']).enumerate() {
        if part.is_empty() || part.len() > 8 {
            return None;
        }
        if idx == 0 {
            if !(2..=3).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_alphabetic()) {
                return None;
            }
            for b in part.bytes() {
                out.push(b.to_ascii_lowercase() as char);
            }
            continue;
        }

        if !part.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        out.push('-');

        if part.len() == 1 {
            in_extension = true;
            out.push(part.as_bytes()[0].to_ascii_lowercase() as char);
        } else if !in_extension && part.len() == 4 && part.bytes().all(|b| b.is_ascii_alphabetic())
        {
            for (i, b) in part.bytes().enumerate() {
                let ch = if i == 0 {
                    b.to_ascii_uppercase()
                } else {
                    b.to_ascii_lowercase()
                };
                out.push(ch as char);
            }
        } else if !in_extension
            && ((part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
                || (part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit())))
        {
            for b in part.bytes() {
                out.push(b.to_ascii_uppercase() as char);
            }
        } else {
            for b in part.bytes() {
                out.push(b.to_ascii_lowercase() as char);
            }
        }
    }

    Some(out)
}

fn canonical_alias(tag: &str) -> Option<&'static str> {
    match tag {
        "no" | "no-NO" => Some("nb"),
        "tl" | "tl-PH" => Some("fil"),
        "zh" | "zh-Hans" | "zh-SG" | "zh-Hans-CN" | "zh-Hans-SG" => Some("zh-CN"),
        "zh-Hant" | "zh-HK" | "zh-MO" | "zh-Hant-TW" | "zh-Hant-HK" | "zh-Hant-MO" => Some("zh-TW"),
        _ => None,
    }
}

fn static_fallback(tag: &str) -> Option<&str> {
    if let Some(alias) = canonical_alias(tag) {
        return Some(alias);
    }
    if tag.starts_with("no-") {
        return Some("nb");
    }
    if tag.starts_with("tl-") {
        return Some("fil");
    }
    if tag.starts_with("zh-Hant-") {
        return Some("zh-TW");
    }
    if tag.starts_with("zh-Hans-") {
        return Some("zh-CN");
    }
    match tag {
        // Canonical base/regional targets must not strip back to bare <lang>
        // (prevents self-loops like en-GB -> en -> en-GB and zh-TW -> zh -> zh-CN).
        "en-GB" | "en-CA" | "es-ES" | "pt-BR" | "fr-FR" | "de-DE" | "it" | "nl" | "zh-CN"
        | "zh-TW" => {
            return None;
        }
        "en-AU" | "en-NZ" | "en-IE" | "en-ZA" | "en-IN" | "en-SG" | "en" => return Some("en-GB"),
        "es-MX" | "es-AR" | "es-CO" | "es-CL" | "es-PE" | "es-VE" | "es-EC" | "es-GT" | "es-CU"
        | "es-BO" | "es-DO" | "es-HN" | "es-PY" | "es-SV" | "es-NI" | "es-CR" | "es-PA"
        | "es-UY" | "es-PR" | "es-US" => return Some("es-419"),
        "es-419" | "es" => return Some("es-ES"),
        "pt-PT" | "pt-AO" | "pt-MZ" | "pt" => return Some("pt-BR"),
        "fr-CA" | "fr-BE" | "fr-CH" | "fr-LU" | "fr" => return Some("fr-FR"),
        "de-AT" | "de-CH" | "de-LI" | "de-LU" | "de" => return Some("de-DE"),
        "it-CH" | "it-IT" => return Some("it"),
        "nl-BE" | "nl-NL" => return Some("nl"),
        _ => {}
    }
    tag.split_once('-').map(|(lang, _)| lang)
}

/// Sanitizes a configured language preference (`"system"` or a canonical locale tag).
///
/// Applies canonical alias mapping (e.g., `"NO"` -> `"nb"`, `"zh-Hans"` -> `"zh-CN"`).
/// Invalid values safely fall back to `"system"`.
pub fn sanitize_config_language(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("system") {
        return "system".to_string();
    }
    match sanitize_locale_tag(trimmed) {
        Some(tag) => canonical_alias(&tag).map(str::to_string).unwrap_or(tag),
        None => "system".to_string(),
    }
}

/// Resolves the ordered fallback chain for `tag` (excluding `tag` itself).
///
/// Consults `meta_fallbacks` first, then built-in alias/regional fallbacks, guarding
/// against cycles and capping the chain at [`crate::MAX_FALLBACK_HOPS`] while always
/// terminating with [`crate::DEFAULT_LOCALE`] for non-default tags.
pub fn resolve_fallback_chain(tag: &str, meta_fallbacks: &HashMap<String, String>) -> Vec<String> {
    let Some(start) = sanitize_locale_tag(tag) else {
        return vec![DEFAULT_LOCALE.to_string()];
    };
    if start == DEFAULT_LOCALE {
        return Vec::new();
    }

    let mut visited = Vec::with_capacity(MAX_FALLBACK_HOPS + 1);
    visited.push(start.clone());
    let mut chain = Vec::with_capacity(MAX_FALLBACK_HOPS);
    let mut current = start;
    let max_before_default = MAX_FALLBACK_HOPS.saturating_sub(1);

    while chain.len() < max_before_default {
        let next = meta_fallbacks
            .get(&current)
            .and_then(|raw| sanitize_locale_tag(raw))
            .or_else(|| static_fallback(&current).map(str::to_string));

        let Some(next) = next else {
            break;
        };
        if next == DEFAULT_LOCALE || visited.contains(&next) {
            break;
        }
        visited.push(next.clone());
        chain.push(next.clone());
        current = next;
    }

    chain.push(DEFAULT_LOCALE.to_string());
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_locale_tag_and_config_language() {
        assert_eq!(sanitize_locale_tag("en_gb").as_deref(), Some("en-GB"));
        assert_eq!(sanitize_locale_tag("es-419").as_deref(), Some("es-419"));
        assert_eq!(sanitize_locale_tag("zh-hans").as_deref(), Some("zh-Hans"));
        assert_eq!(
            sanitize_locale_tag("zh_hant_tw").as_deref(),
            Some("zh-Hant-TW")
        );
        assert_eq!(sanitize_locale_tag("../en-US"), None);
        assert_eq!(sanitize_locale_tag("en.US"), None);
        assert_eq!(sanitize_locale_tag(""), None);
        assert_eq!(sanitize_locale_tag("en--US"), None);
        assert_eq!(sanitize_locale_tag("-en"), None);
        assert_eq!(sanitize_locale_tag("en-"), None);
        assert_eq!(sanitize_locale_tag("en/US"), None);
        assert_eq!(sanitize_locale_tag("éñ-US"), None);
        assert_eq!(sanitize_locale_tag("en\0US"), None);
        let too_long = "en-".to_string() + &"a".repeat(33);
        assert!(too_long.len() > crate::MAX_LOCALE_TAG_LEN);
        assert_eq!(sanitize_locale_tag(&too_long), None);

        assert_eq!(sanitize_config_language("system"), "system");
        assert_eq!(sanitize_config_language("SYSTEM"), "system");
        assert_eq!(sanitize_config_language("bad/tag"), "system");
        assert_eq!(sanitize_config_language(""), "system");
        assert_eq!(sanitize_config_language("NO"), "nb");
        assert_eq!(sanitize_config_language("tl"), "fil");
        assert_eq!(sanitize_config_language("tl-PH"), "fil");
        assert_eq!(sanitize_config_language("zh-Hans"), "zh-CN");
        assert_eq!(sanitize_config_language("zh-HK"), "zh-TW");
    }

    #[test]
    fn test_fallback_chain_aliases_and_cycles() {
        let empty = HashMap::new();
        assert_eq!(resolve_fallback_chain("no", &empty), vec!["nb", "en-US"]);
        assert_eq!(resolve_fallback_chain("tl", &empty), vec!["fil", "en-US"]);
        assert_eq!(
            resolve_fallback_chain("tl-US", &empty),
            vec!["fil", "en-US"]
        );
        assert_eq!(
            resolve_fallback_chain("zh-HK", &empty),
            vec!["zh-TW", "en-US"]
        );
        assert_eq!(resolve_fallback_chain("zh", &empty), vec!["zh-CN", "en-US"]);
        assert_eq!(
            resolve_fallback_chain("en-AU", &empty),
            vec!["en-GB", "en-US"]
        );
        assert_eq!(
            resolve_fallback_chain("es-MX", &empty),
            vec!["es-419", "es-ES", "en-US"]
        );
        assert_eq!(
            resolve_fallback_chain("pt-PT", &empty),
            vec!["pt-BR", "en-US"]
        );
        assert_eq!(
            resolve_fallback_chain("fr-CA", &empty),
            vec!["fr-FR", "en-US"]
        );
        assert_eq!(
            resolve_fallback_chain("de-CH", &empty),
            vec!["de-DE", "en-US"]
        );
        assert_eq!(resolve_fallback_chain("en-GB", &empty), vec!["en-US"]);
        assert_eq!(resolve_fallback_chain("en-CA", &empty), vec!["en-US"]);
        assert_eq!(resolve_fallback_chain("it-CH", &empty), vec!["it", "en-US"]);
        assert_eq!(resolve_fallback_chain("it-IT", &empty), vec!["it", "en-US"]);
        assert_eq!(resolve_fallback_chain("nl-BE", &empty), vec!["nl", "en-US"]);
        assert_eq!(resolve_fallback_chain("nl-NL", &empty), vec!["nl", "en-US"]);
        assert_eq!(resolve_fallback_chain("zh-TW", &empty), vec!["en-US"]);
        assert!(resolve_fallback_chain("en-US", &empty).is_empty());
    }

    #[test]
    fn test_fallback_chain_generic_subtag_stripping() {
        let empty = HashMap::new();
        assert_eq!(resolve_fallback_chain("ja-JP", &empty), vec!["ja", "en-US"]);
        assert_eq!(resolve_fallback_chain("uk-UA", &empty), vec!["uk", "en-US"]);
        assert_eq!(resolve_fallback_chain("ar-SA", &empty), vec!["ar", "en-US"]);
        assert_eq!(resolve_fallback_chain("ar-EG", &empty), vec!["ar", "en-US"]);
        assert_eq!(resolve_fallback_chain("nb-NO", &empty), vec!["nb", "en-US"]);
        assert_eq!(resolve_fallback_chain("ko-KR", &empty), vec!["ko", "en-US"]);
        assert_eq!(
            resolve_fallback_chain("es-GQ", &empty),
            vec!["es", "es-ES", "en-US"]
        );
        assert_eq!(
            resolve_fallback_chain("fr-MA", &empty),
            vec!["fr", "fr-FR", "en-US"]
        );
        assert_eq!(
            resolve_fallback_chain("ar-Arab-SA", &empty),
            vec!["ar", "en-US"]
        );
    }

    #[test]
    fn test_fallback_chain_cycle_and_depth_cap() {
        let mut cyclic = HashMap::new();
        cyclic.insert("xx".to_string(), "yy".to_string());
        cyclic.insert("yy".to_string(), "xx".to_string());
        let cycle_chain = resolve_fallback_chain("xx", &cyclic);
        assert_eq!(cycle_chain, vec!["yy", "en-US"]);

        let mut deep = HashMap::new();
        for i in 0..12 {
            deep.insert(
                format!("l{}", (b'a' + i) as char),
                format!("l{}", (b'b' + i) as char),
            );
        }
        let deep_chain = resolve_fallback_chain("la", &deep);
        assert!(
            deep_chain.len() <= crate::MAX_FALLBACK_HOPS,
            "chain exceeded cap: {deep_chain:?}"
        );
        assert_eq!(deep_chain.last().map(String::as_str), Some("en-US"));

        // Hostile meta fallback is ignored cleanly.
        let mut hostile = HashMap::new();
        hostile.insert("xx".to_string(), "../evil".to_string());
        assert_eq!(resolve_fallback_chain("xx", &hostile), vec!["en-US"]);
    }
}
