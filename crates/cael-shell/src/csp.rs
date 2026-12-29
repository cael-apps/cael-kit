use base64::engine::general_purpose::STANDARD_NO_PAD;
use base64::Engine;
use serde::Serialize;

#[derive(Debug, Clone)]
pub struct CspOptions<'a> {
    pub nonce: &'a str,
    pub app_origin: &'a str,
    pub extra_img_origins: &'a [&'a str],
    pub allow_remote_https_images: bool,
    pub allow_data_images: bool,
    pub allow_unsafe_inline_styles: bool,
}

impl Default for CspOptions<'_> {
    fn default() -> Self {
        Self {
            nonce: "",
            app_origin: "",
            extra_img_origins: &[],
            allow_remote_https_images: false,
            allow_data_images: true,
            allow_unsafe_inline_styles: true,
        }
    }
}

pub fn generate_nonce() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("OS CSPRNG must succeed");
    STANDARD_NO_PAD.encode(bytes)
}

fn is_valid_csp_origin(origin: &str) -> bool {
    !origin.is_empty()
        && !origin
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, ';' | ',' | '\'' | '"'))
}

fn sanitize_csp_nonce(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '-' | '_' | '='))
        .collect()
}

pub fn build_csp(opts: &CspOptions<'_>) -> String {
    let safe_nonce = sanitize_csp_nonce(opts.nonce);
    let safe_app_origin = is_valid_csp_origin(opts.app_origin).then_some(opts.app_origin);

    let mut style_sources = vec!["'self'"];
    if let Some(app) = safe_app_origin {
        style_sources.push(app);
    }
    if opts.allow_unsafe_inline_styles {
        style_sources.push("'unsafe-inline'");
    }

    let mut img_sources = vec!["'self'"];
    if let Some(app) = safe_app_origin {
        img_sources.push(app);
    }
    for &extra in opts.extra_img_origins {
        if is_valid_csp_origin(extra) && !img_sources.contains(&extra) {
            img_sources.push(extra);
        }
    }
    if opts.allow_remote_https_images {
        img_sources.push("https:");
    }
    if opts.allow_data_images {
        img_sources.push("data:");
    }

    let mut font_sources = vec!["'self'"];
    if let Some(app) = safe_app_origin {
        font_sources.push(app);
    }

    format!(
        "default-src 'none'; script-src 'nonce-{safe_nonce}'; style-src {}; img-src {}; font-src {}; connect-src 'none'; object-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none';",
        style_sources.join(" "),
        img_sources.join(" "),
        font_sources.join(" ")
    )
}

pub fn safe_json_for_script_tag<T: Serialize>(value: &T) -> String {
    let json = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    let needs_escape = json.bytes().any(|b| matches!(b, b'<' | b'>' | b'&'))
        || json.contains('\u{2028}')
        || json.contains('\u{2029}');
    if !needs_escape {
        return json;
    }
    let mut out = String::with_capacity(json.len() + 32);
    let mut last = 0usize;
    for (idx, ch) in json.char_indices() {
        let esc = match ch {
            '<' => "\\u003c",
            '>' => "\\u003e",
            '&' => "\\u0026",
            '\u{2028}' => "\\u2028",
            '\u{2029}' => "\\u2029",
            _ => continue,
        };
        out.push_str(&json[last..idx]);
        out.push_str(esc);
        last = idx + ch.len_utf8();
    }
    out.push_str(&json[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nonce_uniqueness_and_strict_csp_defaults() {
        let n1 = generate_nonce();
        let n2 = generate_nonce();
        assert_ne!(n1, n2);
        assert!(n1.len() >= 20);

        let csp = build_csp(&CspOptions {
            nonce: &n1,
            app_origin: "http://cael.localhost",
            extra_img_origins: &["http://caelfile.localhost"],
            ..Default::default()
        });
        assert!(csp.contains("default-src 'none';"));
        assert!(csp.contains(&format!("script-src 'nonce-{n1}';")));
        assert!(
            !csp.contains("script-src 'nonce-")
                || !csp.split(';').any(|d| {
                    let t = d.trim();
                    t.starts_with("script-src")
                        && (t.contains("'unsafe-inline'") || t.contains("'unsafe-eval'"))
                })
        );
        assert!(csp.contains("style-src 'self' http://cael.localhost 'unsafe-inline';"));
        assert!(
            csp.contains("img-src 'self' http://cael.localhost http://caelfile.localhost data:;")
        );
        assert!(!csp.contains("https:"));
        assert!(csp.contains("font-src 'self' http://cael.localhost;"));
        assert!(csp.contains("connect-src 'none';"));
        assert!(csp.contains("object-src 'none';"));
        assert!(csp.contains("frame-src 'none';"));
        assert!(csp.contains("base-uri 'none';"));
        assert!(csp.contains("form-action 'none';"));
    }

    #[test]
    fn test_csp_rejects_directive_injection_and_unsafe_script_keywords() {
        let cleaned = sanitize_csp_nonce("abc'; script-src 'unsafe-inline' 'unsafe-eval");
        assert_eq!(cleaned, "abcscript-srcunsafe-inlineunsafe-eval");
        assert!(!cleaned.contains('\''));
        assert!(!cleaned.contains(';'));
        assert!(!cleaned.contains(' '));

        let dynamic_nonce = generate_nonce();
        let hostile = build_csp(&CspOptions {
            nonce: &dynamic_nonce,
            app_origin: "http://app.localhost; script-src 'unsafe-inline'",
            extra_img_origins: &[
                "http://good.localhost",
                "https://evil.com; object-src *",
                "https://evil.com\r\nscript-src 'unsafe-eval'",
                "https://evil.com\0bad",
                "https://evil.com,http://other",
                "https://evil.com 'unsafe-inline'",
                "'unsafe-inline'",
            ],
            allow_remote_https_images: true,
            allow_data_images: false,
            allow_unsafe_inline_styles: false,
        });

        assert!(hostile.contains(&format!("script-src 'nonce-{dynamic_nonce}';")));
        assert!(!hostile.contains("evil.com"));
        assert!(!hostile.contains("object-src *"));
        assert!(!hostile.contains("'unsafe-inline'"));
        assert!(!hostile.contains("'unsafe-eval'"));
        assert!(!hostile.contains('\r'));
        assert!(!hostile.contains('\n'));
        assert!(!hostile.contains('\0'));
        assert!(hostile.contains("img-src 'self' http://good.localhost https:;"));
        assert!(hostile.contains("style-src 'self';"));
        assert!(hostile.contains("object-src 'none';"));
    }

    #[test]
    fn test_safe_json_for_script_tag_escapes_breakouts() {
        let payload = serde_json::json!({
            "html": "</script><script>alert(1)</script>&\u{2028}\u{2029}",
            "plain": "hello world"
        });
        let safe = safe_json_for_script_tag(&payload);
        assert!(!safe.contains("</script>"));
        assert!(!safe.contains('<'));
        assert!(!safe.contains('>'));
        assert!(!safe.contains('&'));
        assert!(!safe.contains('\u{2028}'));
        assert!(!safe.contains('\u{2029}'));
        assert!(safe.contains(r"\u003c/script\u003e"));
        assert!(safe.contains(r"\u0026"));
        assert!(safe.contains(r"\u2028"));
        assert!(safe.contains(r"\u2029"));

        let parsed: serde_json::Value = serde_json::from_str(&safe).unwrap();
        assert_eq!(parsed, payload);
    }
}
