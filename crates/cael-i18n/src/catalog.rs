//! Bounded gzip decompression, JSON catalog parsing, and sanitization.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::GzDecoder;
use serde_json::Value;

use crate::format::{is_unsafe_bidi_control, strip_unsafe_bidi_controls};
use crate::tag::sanitize_locale_tag;
use crate::{
    CatalogValue, LocaleMeta, PluralForms, RawCatalog, MAX_CATALOG_KEYS, MAX_DECOMPRESSED_BYTES,
    MAX_KEY_LEN, MAX_VALUE_LEN,
};

/// Decompresses a gzipped catalog strictly bounded to `max_bytes`.
///
/// Returns `Err` if the input is corrupt/truncated or expands beyond `max_bytes`,
/// without allocating unbounded memory.
pub fn decompress_catalog_gzip(compressed: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let decoder = GzDecoder::new(compressed);
    let mut out = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    decoder
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|e| format!("invalid gzip catalog: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!(
            "decompressed catalog exceeds {max_bytes} bytes limit"
        ));
    }
    Ok(out)
}

fn sanitize_value_string(s: &str, key: &str) -> Result<String, String> {
    if s.chars().count() > MAX_VALUE_LEN {
        return Err(format!(
            "value for key '{key}' exceeds {MAX_VALUE_LEN} characters"
        ));
    }
    Ok(strip_unsafe_bidi_controls(s))
}

fn sanitize_opt_value(opt: Option<&str>, key: &str) -> Result<Option<String>, String> {
    match opt {
        Some(s) => Ok(Some(sanitize_value_string(s, key)?)),
        None => Ok(None),
    }
}

fn validate_key(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("catalog key must not be empty".to_string());
    }
    if key.chars().count() > MAX_KEY_LEN {
        return Err(format!("catalog key exceeds {MAX_KEY_LEN} characters"));
    }
    if key
        .chars()
        .any(|c| c.is_control() || is_unsafe_bidi_control(c))
    {
        return Err("catalog key contains disallowed control characters".to_string());
    }
    Ok(())
}

/// Parses and sanitizes a UTF-8 JSON locale catalog.
///
/// Enforces [`crate::MAX_CATALOG_KEYS`], [`crate::MAX_KEY_LEN`], and
/// [`crate::MAX_VALUE_LEN`], rejects invalid metadata/types, and strips unsafe
/// BiDi override/isolate controls from all accepted strings.
pub fn parse_and_sanitize_catalog(bytes: &[u8], fallback_tag: &str) -> Result<RawCatalog, String> {
    if bytes.len() > MAX_DECOMPRESSED_BYTES {
        return Err(format!(
            "catalog exceeds {MAX_DECOMPRESSED_BYTES} bytes limit"
        ));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|e| format!("catalog is not valid UTF-8: {e}"))?;
    let root =
        serde_json::from_str::<Value>(text).map_err(|e| format!("invalid catalog JSON: {e}"))?;
    let Value::Object(mut map) = root else {
        return Err("catalog root must be a JSON object".to_string());
    };

    let (mut meta, dir_explicit) = match map.remove("_meta") {
        Some(meta_val) => {
            let Some(meta_obj) = meta_val.as_object() else {
                return Err("catalog '_meta' must be a JSON object".to_string());
            };
            let explicit = meta_obj.contains_key("dir");
            let parsed = serde_json::from_value::<LocaleMeta>(meta_val)
                .map_err(|e| format!("invalid catalog '_meta': {e}"))?;
            (parsed, explicit)
        }
        None => (LocaleMeta::default(), false),
    };

    meta.code = if meta.code.trim().is_empty() {
        sanitize_locale_tag(fallback_tag)
            .ok_or_else(|| "invalid fallback locale tag".to_string())?
    } else {
        sanitize_locale_tag(&meta.code).ok_or_else(|| "invalid '_meta.code'".to_string())?
    };
    meta.name = sanitize_value_string(&meta.name, "_meta.name")?;
    meta.native_name = sanitize_value_string(&meta.native_name, "_meta.nativeName")?;
    meta.fallback = match meta.fallback.take() {
        Some(fb) if !fb.trim().is_empty() => {
            Some(sanitize_locale_tag(&fb).ok_or_else(|| "invalid '_meta.fallback'".to_string())?)
        }
        _ => None,
    };

    let strings_map = match map.remove("strings") {
        Some(Value::Object(m)) => m,
        _ => return Err("catalog 'strings' must be a JSON object".to_string()),
    };
    if !map.is_empty() {
        return Err("catalog contains unexpected top-level key".to_string());
    }

    if strings_map.len() > MAX_CATALOG_KEYS {
        return Err(format!(
            "catalog contains {} keys, exceeding limit of {MAX_CATALOG_KEYS}",
            strings_map.len()
        ));
    }

    let mut strings = BTreeMap::new();
    for (key, value) in strings_map {
        validate_key(&key)?;
        let entry = match value {
            Value::String(s) => CatalogValue::Text(sanitize_value_string(&s, &key)?),
            Value::Object(_) => {
                let forms = serde_json::from_value::<PluralForms>(value)
                    .map_err(|e| format!("invalid plural object for key '{key}': {e}"))?;
                CatalogValue::Plural(PluralForms {
                    zero: sanitize_opt_value(forms.zero.as_deref(), &key)?,
                    one: sanitize_opt_value(forms.one.as_deref(), &key)?,
                    two: sanitize_opt_value(forms.two.as_deref(), &key)?,
                    few: sanitize_opt_value(forms.few.as_deref(), &key)?,
                    many: sanitize_opt_value(forms.many.as_deref(), &key)?,
                    other: sanitize_value_string(&forms.other, &key)?,
                })
            }
            _ => return Err(format!("unsupported value type for key '{key}'")),
        };
        strings.insert(key, entry);
    }

    Ok(RawCatalog {
        meta,
        strings,
        dir_explicit,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::write::GzEncoder;
    use flate2::Compression;

    use super::*;
    use crate::{
        CatalogValue, TextDir, MAX_CATALOG_KEYS, MAX_DECOMPRESSED_BYTES, MAX_KEY_LEN, MAX_VALUE_LEN,
    };

    #[test]
    fn test_parse_catalog_caps_and_sanitization() {
        // Happy path + RLO stripping
        let raw = r#"{
            "_meta": { "code": "ar", "name": "Arabic", "nativeName": "العربية\u202E", "dir": "rtl" },
            "strings": {
                "greeting": "مرحبا\u202E",
                "items": { "one": "ملف", "other": "{count} ملفات\u2066" }
            }
        }"#;
        let parsed = parse_and_sanitize_catalog(raw.as_bytes(), "en-US").unwrap();
        assert_eq!(parsed.meta.code, "ar");
        assert_eq!(parsed.meta.dir, TextDir::Rtl);
        assert!(parsed.dir_explicit);
        assert_eq!(parsed.meta.native_name, "العربية");
        assert_eq!(
            parsed.strings.get("greeting"),
            Some(&CatalogValue::Text("مرحبا".to_string()))
        );
        match parsed.strings.get("items") {
            Some(CatalogValue::Plural(p)) => assert_eq!(p.other, "{count} ملفات"),
            other => panic!("expected plural, got {other:?}"),
        }

        // > 5,000 keys rejected
        let mut too_many = String::from("{\"strings\":{");
        for i in 0..=MAX_CATALOG_KEYS {
            if i > 0 {
                too_many.push(',');
            }
            too_many.push_str(&format!("\"k{i}\":\"v\""));
        }
        too_many.push_str("}}");
        assert!(parse_and_sanitize_catalog(too_many.as_bytes(), "en-US").is_err());

        // > 128-char key rejected
        let long_key = format!(
            "{{\"strings\":{{\"{}\":\"v\"}}}}",
            "a".repeat(MAX_KEY_LEN + 1)
        );
        assert!(parse_and_sanitize_catalog(long_key.as_bytes(), "en-US").is_err());

        // > 4,096-char value rejected
        let long_val = format!(
            "{{\"strings\":{{\"k\":\"{}\"}}}}",
            "v".repeat(MAX_VALUE_LEN + 1)
        );
        assert!(parse_and_sanitize_catalog(long_val.as_bytes(), "en-US").is_err());

        // Non-UTF-8 rejected
        assert!(parse_and_sanitize_catalog(&[0xff, 0xfe], "en-US").is_err());

        // Invalid JSON rejected
        assert!(parse_and_sanitize_catalog(b"{not json", "en-US").is_err());

        // Non-object root rejected
        assert!(parse_and_sanitize_catalog(b"[]", "en-US").is_err());

        // Missing or non-object `strings` rejected
        assert_eq!(
            parse_and_sanitize_catalog(b"{}", "en-US").unwrap_err(),
            "catalog 'strings' must be a JSON object"
        );
        assert_eq!(
            parse_and_sanitize_catalog(br#"{"strings":[]}"#, "en-US").unwrap_err(),
            "catalog 'strings' must be a JSON object"
        );
        // Flat drop-in or unexpected top-level key rejected loudly
        assert!(parse_and_sanitize_catalog(
            br#"{"_meta":{"code":"en-US"},"common.ok":"OK"}"#,
            "en-US"
        )
        .is_err());
        assert!(
            parse_and_sanitize_catalog(br#"{"strings":{"k":"v"},"extra\u202E":1}"#, "en-US")
                .unwrap_err()
                .contains("unexpected top-level key")
        );

        // Invalid plural branch rejected
        assert!(parse_and_sanitize_catalog(
            br#"{"strings":{"k":{"one":"a","other":"b","bogus":"c"}}}"#,
            "en-US"
        )
        .is_err());

        // `dir_explicit` distinguishes omitted `"dir"` from explicit `"ltr"`.
        let omitted_dir = parse_and_sanitize_catalog(
            br#"{"_meta":{"code":"ar","name":"Arabic (Custom)"},"strings":{}}"#,
            "ar",
        )
        .unwrap();
        assert!(!omitted_dir.dir_explicit);
        assert_eq!(omitted_dir.meta.dir, TextDir::Ltr);

        let no_meta = parse_and_sanitize_catalog(br#"{"strings":{"k":"v"}}"#, "ar").unwrap();
        assert!(!no_meta.dir_explicit);

        let explicit_ltr = parse_and_sanitize_catalog(
            br#"{"_meta":{"code":"ar","name":"Arabic (LTR)","dir":"ltr"},"strings":{}}"#,
            "ar",
        )
        .unwrap();
        assert!(explicit_ltr.dir_explicit);
        assert_eq!(explicit_ltr.meta.dir, TextDir::Ltr);
    }

    #[test]
    fn test_parse_catalog_invalid_tags_omit_untrusted_text() {
        let hostile_payload = format!("\u{202E}\x1b[31mEVIL{}", "x".repeat(500));
        let assert_safe_err = |err: String| {
            assert!(
                !err.chars().any(is_unsafe_bidi_control),
                "error leaked unsafe BiDi control: {err:?}"
            );
            assert!(
                !err.chars().any(char::is_control),
                "error leaked control character: {err:?}"
            );
            assert!(
                err.len() <= 64,
                "error unexpectedly long ({} bytes)",
                err.len()
            );
            assert!(!err.contains("EVIL"), "error echoed untrusted payload");
        };

        // Invalid fallback_tag (when _meta.code is absent)
        let err = parse_and_sanitize_catalog(br#"{"strings":{}}"#, &hostile_payload).unwrap_err();
        assert_safe_err(err);

        // Invalid _meta.code
        let bad_code = serde_json::json!({ "_meta": { "code": hostile_payload }, "strings": {} })
            .to_string()
            .into_bytes();
        let err = parse_and_sanitize_catalog(&bad_code, "en-US").unwrap_err();
        assert_safe_err(err);

        // Invalid _meta.fallback
        let bad_fb = serde_json::json!({
            "_meta": { "code": "fr-FR", "fallback": hostile_payload },
            "strings": {}
        })
        .to_string()
        .into_bytes();
        let err = parse_and_sanitize_catalog(&bad_fb, "en-US").unwrap_err();
        assert_safe_err(err);
    }

    #[test]
    fn test_decompress_catalog_gzip_rejects_corrupt_and_bomb() {
        // Corrupt bytes rejected
        assert!(decompress_catalog_gzip(b"not gzip", MAX_DECOMPRESSED_BYTES).is_err());
        assert!(decompress_catalog_gzip(&[], MAX_DECOMPRESSED_BYTES).is_err());

        // Valid small gzip round-trips cleanly
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(br#"{"hello":"world"}"#).unwrap();
        let gz = enc.finish().unwrap();
        let out = decompress_catalog_gzip(&gz, MAX_DECOMPRESSED_BYTES).unwrap();
        assert_eq!(out, br#"{"hello":"world"}"#);

        // 2 MiB zeros gzipped bomb with 1 MiB cap rejected
        let mut bomb_enc = GzEncoder::new(Vec::new(), Compression::fast());
        let chunk = vec![0u8; 64 * 1024];
        for _ in 0..32 {
            bomb_enc.write_all(&chunk).unwrap();
        }
        let bomb = bomb_enc.finish().unwrap();
        assert!(bomb.len() < MAX_DECOMPRESSED_BYTES);
        assert!(decompress_catalog_gzip(&bomb, MAX_DECOMPRESSED_BYTES).is_err());
    }
}
