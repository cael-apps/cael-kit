//! Pure integer/fractional CLDR cardinal plural category matching (no regex, no heap alloc).

use crate::PluralCategory;

/// Returns the CLDR cardinal plural category for `count` under locale `tag`.
pub fn cldr_cardinal_category(tag: &str, count: f64) -> PluralCategory {
    if !count.is_finite() {
        return PluralCategory::Other;
    }

    let n = count.abs();
    if n >= u64::MAX as f64 {
        return PluralCategory::Other;
    }
    let is_int = n.fract() == 0.0;
    let i = if is_int { n as u64 } else { 0 };
    let v_zero = is_int;

    let mut parts = tag.split(['-', '_']);
    let base_raw = parts.next().unwrap_or(tag).as_bytes();
    let region_raw = parts.next().unwrap_or("").as_bytes();

    let mut buf = [0u8; 3];
    if base_raw.is_empty() || base_raw.len() > 3 {
        return if v_zero && i == 1 {
            PluralCategory::One
        } else {
            PluralCategory::Other
        };
    }
    for (idx, b) in base_raw.iter().enumerate() {
        buf[idx] = b.to_ascii_lowercase();
    }
    let base = &buf[..base_raw.len()];

    match base {
        // Other-only languages
        b"ja" | b"ko" | b"zh" | b"vi" | b"th" | b"id" | b"ms" | b"my" | b"km" | b"lo" | b"ka"
        | b"az" | b"kk" | b"uz" | b"ky" | b"yo" | b"ig" | b"su" | b"jv" | b"dz" | b"bo" => {
            PluralCategory::Other
        }
        // Arabic
        b"ar" => {
            if !v_zero {
                PluralCategory::Other
            } else if i == 0 {
                PluralCategory::Zero
            } else if i == 1 {
                PluralCategory::One
            } else if i == 2 {
                PluralCategory::Two
            } else if (3..=10).contains(&(i % 100)) {
                PluralCategory::Few
            } else if (11..=99).contains(&(i % 100)) {
                PluralCategory::Many
            } else {
                PluralCategory::Other
            }
        }
        // East Slavic (Ukrainian, Russian, Belarusian)
        b"uk" | b"ru" | b"be" => {
            if !v_zero {
                PluralCategory::Other
            } else if i % 10 == 1 && i % 100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&(i % 10)) && !(12..=14).contains(&(i % 100)) {
                PluralCategory::Few
            } else {
                PluralCategory::Many
            }
        }
        // Polish
        b"pl" => {
            if !v_zero {
                PluralCategory::Other
            } else if i == 1 {
                PluralCategory::One
            } else if (2..=4).contains(&(i % 10)) && !(12..=14).contains(&(i % 100)) {
                PluralCategory::Few
            } else {
                PluralCategory::Many
            }
        }
        // Czech, Slovak
        b"cs" | b"sk" => {
            if !v_zero {
                PluralCategory::Many
            } else if i == 1 {
                PluralCategory::One
            } else if (2..=4).contains(&i) {
                PluralCategory::Few
            } else {
                PluralCategory::Other
            }
        }
        // Bosnian, Croatian, Serbian
        b"hr" | b"sr" | b"bs" => {
            if !v_zero {
                PluralCategory::Other
            } else if i % 10 == 1 && i % 100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&(i % 10)) && !(12..=14).contains(&(i % 100)) {
                PluralCategory::Few
            } else {
                PluralCategory::Other
            }
        }
        // Slovenian
        b"sl" => {
            if !v_zero {
                PluralCategory::Few
            } else if i % 100 == 1 {
                PluralCategory::One
            } else if i % 100 == 2 {
                PluralCategory::Two
            } else if (3..=4).contains(&(i % 100)) {
                PluralCategory::Few
            } else {
                PluralCategory::Other
            }
        }
        // Lithuanian
        b"lt" => {
            if !v_zero {
                PluralCategory::Many
            } else if i % 10 == 1 && !(11..=19).contains(&(i % 100)) {
                PluralCategory::One
            } else if (2..=9).contains(&(i % 10)) && !(11..=19).contains(&(i % 100)) {
                PluralCategory::Few
            } else {
                PluralCategory::Other
            }
        }
        // Latvian
        b"lv" => {
            if !v_zero {
                PluralCategory::Other
            } else if i % 10 == 0 || (11..=19).contains(&(i % 100)) {
                PluralCategory::Zero
            } else if i % 10 == 1 && i % 100 != 11 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        // Romanian
        b"ro" | b"mo" => {
            if !v_zero {
                PluralCategory::Few
            } else if i == 1 {
                PluralCategory::One
            } else if i == 0 || (2..=19).contains(&(i % 100)) {
                PluralCategory::Few
            } else {
                PluralCategory::Other
            }
        }
        // Hebrew
        b"he" | b"iw" => {
            if !v_zero {
                PluralCategory::Other
            } else if i == 1 {
                PluralCategory::One
            } else if i == 2 {
                PluralCategory::Two
            } else if i > 10 && i % 10 == 0 {
                PluralCategory::Many
            } else {
                PluralCategory::Other
            }
        }
        // French (0, 1, and fractional [0, 2) -> One)
        b"fr" => {
            if (v_zero && (i == 0 || i == 1)) || (!v_zero && n < 2.0) {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        // Portuguese (pt-PT uses v==0 && i==1; pt-BR uses i==0..1)
        b"pt" => {
            if region_raw.len() == 2
                && region_raw[0].eq_ignore_ascii_case(&b'p')
                && region_raw[1].eq_ignore_ascii_case(&b't')
            {
                if v_zero && i == 1 {
                    PluralCategory::One
                } else {
                    PluralCategory::Other
                }
            } else if (v_zero && (i == 0 || i == 1)) || (!v_zero && n < 2.0) {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        // Hindi, Persian, Bengali, Gujarati, Kannada, Zulu (0 and 1 -> One)
        b"hi" | b"fa" | b"bn" | b"gu" | b"kn" | b"zu" | b"am" => {
            if (v_zero && i == 0) || n == 1.0 || (!v_zero && n < 1.0) {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        // Macedonian
        b"mk" => {
            if v_zero && i % 10 == 1 && i % 100 != 11 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        // Welsh
        b"cy" => {
            if !v_zero {
                PluralCategory::Other
            } else {
                match i {
                    0 => PluralCategory::Zero,
                    1 => PluralCategory::One,
                    2 => PluralCategory::Two,
                    3 => PluralCategory::Few,
                    6 => PluralCategory::Many,
                    _ => PluralCategory::Other,
                }
            }
        }
        // Irish
        b"ga" => {
            if !v_zero {
                PluralCategory::Other
            } else {
                match i {
                    1 => PluralCategory::One,
                    2 => PluralCategory::Two,
                    3..=6 => PluralCategory::Few,
                    7..=10 => PluralCategory::Many,
                    _ => PluralCategory::Other,
                }
            }
        }
        // Standard one/other (en, de, nl, sv, da, nb, nn, no, fi, et, el, hu, it, es, ca,
        // gl, eu, sq, bg, tr, ur, mr, pa, te, ml, ta, sw, af, xh, fil, tl, ne, si, mn, hy, ...)
        _ => {
            if v_zero && i == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cldr_plurals_arabic_and_ukrainian() {
        // Arabic
        assert_eq!(cldr_cardinal_category("ar", 0.0), PluralCategory::Zero);
        assert_eq!(cldr_cardinal_category("ar", 1.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("ar", 2.0), PluralCategory::Two);
        assert_eq!(cldr_cardinal_category("ar", 3.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("ar", 10.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("ar", 11.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("ar", 99.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("ar", 100.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("ar", 102.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("ar", 103.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("ar", 111.0), PluralCategory::Many);

        // Ukrainian
        assert_eq!(cldr_cardinal_category("uk", 0.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("uk", 1.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("uk", 2.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("uk", 4.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("uk", 5.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("uk", 11.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("uk", 14.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("uk", 21.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("uk", 22.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("uk", 25.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("uk", 1.5), PluralCategory::Other);

        // Japanese (other only)
        for n in [0.0, 1.0, 2.0, 100.0] {
            assert_eq!(cldr_cardinal_category("ja", n), PluralCategory::Other);
        }

        // English
        assert_eq!(cldr_cardinal_category("en-US", 1.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("en-US", 0.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("en-US", 2.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("en-US", 1.5), PluralCategory::Other);

        // Polish
        assert_eq!(cldr_cardinal_category("pl", 1.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("pl", 2.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("pl", 5.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("pl", 12.0), PluralCategory::Many);
        assert_eq!(cldr_cardinal_category("pl", 22.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("pl", 1.5), PluralCategory::Other);

        // Czech & Slovak
        for lang in ["cs", "sk"] {
            assert_eq!(cldr_cardinal_category(lang, 1.0), PluralCategory::One);
            assert_eq!(cldr_cardinal_category(lang, 2.0), PluralCategory::Few);
            assert_eq!(cldr_cardinal_category(lang, 4.0), PluralCategory::Few);
            assert_eq!(cldr_cardinal_category(lang, 5.0), PluralCategory::Other);
            assert_eq!(cldr_cardinal_category(lang, 1.5), PluralCategory::Many);
        }

        // Croatian
        assert_eq!(cldr_cardinal_category("hr", 1.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("hr", 2.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("hr", 5.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("hr", 12.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("hr", 22.0), PluralCategory::Few);

        // Lithuanian
        assert_eq!(cldr_cardinal_category("lt", 1.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("lt", 2.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("lt", 10.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("lt", 11.0), PluralCategory::Other);
        assert_eq!(cldr_cardinal_category("lt", 21.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("lt", 1.5), PluralCategory::Many);

        // Romanian
        assert_eq!(cldr_cardinal_category("ro", 1.0), PluralCategory::One);
        assert_eq!(cldr_cardinal_category("ro", 0.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("ro", 2.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("ro", 19.0), PluralCategory::Few);
        assert_eq!(cldr_cardinal_category("ro", 20.0), PluralCategory::Other);

        // Non-finite floats and values >= u64::MAX as f64 (2^64) are always Other.
        assert_eq!(
            cldr_cardinal_category("en", f64::NAN),
            PluralCategory::Other
        );
        assert_eq!(
            cldr_cardinal_category("ar", f64::INFINITY),
            PluralCategory::Other
        );
        assert_eq!(
            cldr_cardinal_category("ar", u64::MAX as f64),
            PluralCategory::Other
        );
    }
}
