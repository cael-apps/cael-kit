//! Single-pass placeholder interpolation and BiDi control-character sanitization.

#[inline]
pub(crate) fn is_unsafe_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Strips unsafe Unicode BiDi override and isolate controls (`U+202A..=U+202E`
/// and `U+2066..=U+2069`) while preserving RTL letters and directional marks
/// (`U+200E`, `U+200F`, `U+061C`).
pub fn strip_unsafe_bidi_controls(input: &str) -> String {
    if !input.chars().any(is_unsafe_bidi_control) {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if !is_unsafe_bidi_control(ch) {
            out.push(ch);
        }
    }
    out
}

/// Performs single-pass `{name}` placeholder substitution without recursive re-scanning.
///
/// Escaped braces `{{` and `}}` collapse to literal `{` and `}`. Unknown placeholders
/// and unclosed braces are preserved verbatim.
pub fn interpolate(template: &str, vars: &[(&str, &str)]) -> String {
    let bytes = template.as_bytes();
    if !bytes.contains(&b'{') && !bytes.contains(&b'}') {
        return template.to_string();
    }

    let mut out = String::with_capacity(template.len());
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    out.push('{');
                    i += 2;
                    continue;
                }
                // Scan forward for a closing `}` before any nested `{`.
                let mut j = i + 1;
                let mut closed = None;
                let mut nested = false;
                while j < bytes.len() {
                    if bytes[j] == b'}' {
                        closed = Some(j);
                        break;
                    }
                    if bytes[j] == b'{' {
                        nested = true;
                        break;
                    }
                    j += 1;
                }
                if let Some(close) = closed {
                    let name = &template[i + 1..close];
                    if let Some((_, val)) = vars.iter().find(|(k, _)| *k == name) {
                        out.push_str(val);
                    } else {
                        out.push_str(&template[i..=close]);
                    }
                    i = close + 1;
                } else if nested {
                    out.push_str(&template[i..j]);
                    i = j;
                } else {
                    out.push_str(&template[i..]);
                    break;
                }
            }
            b'}' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                    out.push('}');
                    i += 2;
                } else {
                    out.push('}');
                    i += 1;
                }
            }
            _ => {
                let start = i;
                while i < bytes.len() && bytes[i] != b'{' && bytes[i] != b'}' {
                    i += 1;
                }
                out.push_str(&template[start..i]);
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_interpolate_single_pass_and_escapes() {
        assert_eq!(
            interpolate("Hello {a} {{lit}} {b}", &[("a", "{b}"), ("b", "X")]),
            "Hello {b} {lit} X"
        );
        assert_eq!(interpolate("{a}", &[("a", "{a}")]), "{a}");
        assert_eq!(
            interpolate("Keep {unknown}", &[("a", "1")]),
            "Keep {unknown}"
        );
        assert_eq!(interpolate("Unclosed {a", &[("a", "1")]), "Unclosed {a");
        assert_eq!(interpolate("Stray } brace", &[]), "Stray } brace");
        assert_eq!(interpolate("{{{a}}}", &[("a", "X")]), "{X}");
        assert_eq!(
            interpolate("Stray { before {a}!", &[("a", "ok")]),
            "Stray { before ok!"
        );
        assert_eq!(
            interpolate("日本語 {name} 🎉", &[("name", "世界")]),
            "日本語 世界 🎉"
        );
    }

    #[test]
    fn test_strip_unsafe_bidi_preserves_rtl_and_marks() {
        assert_eq!(
            strip_unsafe_bidi_controls("مرحبا\u{200F}\u{202E}evil\u{2066}x\u{2069}"),
            "مرحبا\u{200F}evilx"
        );
        assert_eq!(
            strip_unsafe_bidi_controls(
                "\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}ok"
            ),
            "ok"
        );
        assert_eq!(
            strip_unsafe_bidi_controls("\u{200E}L\u{200F}R\u{061C}A"),
            "\u{200E}L\u{200F}R\u{061C}A"
        );
    }
}
