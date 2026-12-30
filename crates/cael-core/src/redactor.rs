//! Linear-time secret and optional PII redaction for copy/export previews.
//!
//! Enable with the `redactor` Cargo feature on `cael-core`.

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Selects which secret and PII categories [`redact_text`] masks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RedactOptions {
    pub auth_headers: bool,
    pub jwt: bool,
    pub api_keys: bool,
    pub private_keys: bool,
    pub key_value_secrets: bool,
    pub emails: bool,
    pub ips: bool,
}

impl Default for RedactOptions {
    fn default() -> Self {
        Self {
            auth_headers: true,
            jwt: true,
            api_keys: true,
            private_keys: true,
            key_value_secrets: true,
            emails: false,
            ips: false,
        }
    }
}

/// Non-leaking preview entry describing one redaction hit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionPreviewItem {
    pub category: String,
    pub hint: String,
    pub replacement: String,
}

/// Output of [`redact_text`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionResult {
    pub redacted: String,
    pub counts: BTreeMap<String, usize>,
    pub total_replacements: usize,
    pub previews: Vec<RedactionPreviewItem>,
}

struct CompiledRedactors {
    pem_block: Regex,
    auth_bearer: Regex,
    auth_basic: Regex,
    cookie_header: Regex,
    jwt: Regex,
    aws_key: Regex,
    api_key_prefixes: Regex,
    kv_secret: Regex,
    email: Regex,
    ipv4: Regex,
    ipv6: Regex,
}

fn redactors() -> &'static CompiledRedactors {
    static INSTANCE: OnceLock<CompiledRedactors> = OnceLock::new();
    INSTANCE.get_or_init(|| CompiledRedactors {
        // Handles real newlines AND JSON-escaped `\n` inside structured PEM strings.
        pem_block: Regex::new(
            r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?:\\r\\n|\\n|[\s\S])*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
        )
        .expect("pem regex"),
        // Matches raw spaces and URL-encoded `%20`.
        auth_bearer: Regex::new(
            r"(?i)\b(bearer)(?:\s+|%20)([A-Za-z0-9._~+/=-]{6,}(?:%2[eE][A-Za-z0-9._~+/=-]+)*)",
        )
        .expect("bearer regex"),
        auth_basic: Regex::new(r"(?i)\b(basic)(?:\s+|%20)([A-Za-z0-9+/=%_-]{6,})")
            .expect("basic regex"),
        cookie_header: Regex::new(r"(?i)\b((?:set-)?cookie\s*[:=]\s*)([^\r\n;]{1,2048})")
            .expect("cookie regex"),
        // Matches standard `.` and URL-encoded `%2E` JWT separators.
        jwt: Regex::new(
            r"\beyJ[A-Za-z0-9_-]{4,}(?:\.|%2[eE])eyJ[A-Za-z0-9_-]{4,}(?:\.|%2[eE])[A-Za-z0-9_-]{4,}\b",
        )
        .expect("jwt regex"),
        aws_key: Regex::new(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").expect("aws key regex"),
        api_key_prefixes: Regex::new(
            r"\b(?:sk-[A-Za-z0-9_-]{16,}|ghp_[A-Za-z0-9]{20,}|gho_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{22,}|AIza[0-9A-Za-z_-]{35}|xox[baprs]-[A-Za-z0-9-]{10,}|cf_[A-Za-z0-9_-]{20,})\b",
        )
        .expect("api key regex"),
        // JSON/query/header key=value secrets, including URL-encoded `=` (`%3D`) and `:` (`%3A`).
        kv_secret: Regex::new(
            r#"(?i)("(?:password|passwd|secret|api[_-]?key|access[_-]?token|refresh[_-]?token|client[_-]?secret|x-api-key)"\s*:\s*")([^"]{1,1024})(")|\b(password|passwd|secret|api[_-]?key|access[_-]?token|refresh[_-]?token|client[_-]?secret|x-api-key)(\s*[:=]\s*|%3[dD]|%3[aA])([^\s&;"',}\]]{1,1024})"#,
        )
        .expect("kv secret regex"),
        email: Regex::new(r"\b[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9.-]{1,253}\.[A-Za-z]{2,24}\b")
            .expect("email regex"),
        ipv4: Regex::new(
            r"\b(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(?:\.(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}\b",
        )
        .expect("ipv4 regex"),
        ipv6: Regex::new(
            r"(?i)\b(?:[0-9a-f]{1,4}:){7}[0-9a-f]{1,4}\b|\b(?:[0-9a-f]{1,4}:){1,6}:[0-9a-f]{1,4}\b",
        )
        .expect("ipv6 regex"),
    })
}

fn mask_hint(raw: &str) -> String {
    let char_count = raw.chars().count();
    if char_count <= 6 {
        "****".to_string()
    } else {
        let prefix: String = raw.chars().take(4).collect();
        format!("{prefix}… ({char_count} chars)")
    }
}

fn record_hit(
    counts: &mut BTreeMap<String, usize>,
    previews: &mut Vec<RedactionPreviewItem>,
    category: &str,
    matched: &str,
    replacement: &str,
) {
    *counts.entry(category.to_string()).or_insert(0) += 1;
    if previews.len() < 40 {
        previews.push(RedactionPreviewItem {
            category: category.to_string(),
            hint: mask_hint(matched),
            replacement: replacement.to_string(),
        });
    }
}

/// Redacts secrets and optional PII from `input` using strictly linear-time regex passes.
/// Order matters: multi-line PEM blocks and structured headers run before generic tokens.
pub fn redact_text(input: &str, opts: RedactOptions) -> RedactionResult {
    let r = redactors();
    let mut text = input.to_string();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut previews: Vec<RedactionPreviewItem> = Vec::new();

    if opts.private_keys {
        text = r
            .pem_block
            .replace_all(&text, |caps: &Captures| {
                record_hit(
                    &mut counts,
                    &mut previews,
                    "private_key",
                    &caps[0],
                    "[REDACTED:private_key]",
                );
                "[REDACTED:private_key]"
            })
            .into_owned();
    }

    if opts.jwt {
        text = r
            .jwt
            .replace_all(&text, |caps: &Captures| {
                record_hit(
                    &mut counts,
                    &mut previews,
                    "jwt",
                    &caps[0],
                    "[REDACTED:jwt]",
                );
                "[REDACTED:jwt]"
            })
            .into_owned();
    }

    if opts.auth_headers {
        text = r
            .auth_bearer
            .replace_all(&text, |caps: &Captures| {
                record_hit(
                    &mut counts,
                    &mut previews,
                    "bearer_token",
                    &caps[2],
                    "[REDACTED:bearer]",
                );
                format!("{} [REDACTED:bearer]", &caps[1])
            })
            .into_owned();

        text = r
            .auth_basic
            .replace_all(&text, |caps: &Captures| {
                record_hit(
                    &mut counts,
                    &mut previews,
                    "basic_auth",
                    &caps[2],
                    "[REDACTED:basic]",
                );
                format!("{} [REDACTED:basic]", &caps[1])
            })
            .into_owned();

        text = r
            .cookie_header
            .replace_all(&text, |caps: &Captures| {
                if caps[2].starts_with("[REDACTED:") {
                    return caps[0].to_string();
                }
                record_hit(
                    &mut counts,
                    &mut previews,
                    "cookie",
                    &caps[2],
                    "[REDACTED:cookie]",
                );
                format!("{}[REDACTED:cookie]", &caps[1])
            })
            .into_owned();
    }

    if opts.api_keys {
        text = r
            .aws_key
            .replace_all(&text, |caps: &Captures| {
                record_hit(
                    &mut counts,
                    &mut previews,
                    "aws_key",
                    &caps[0],
                    "[REDACTED:aws_key]",
                );
                "[REDACTED:aws_key]"
            })
            .into_owned();

        text = r
            .api_key_prefixes
            .replace_all(&text, |caps: &Captures| {
                record_hit(
                    &mut counts,
                    &mut previews,
                    "api_key",
                    &caps[0],
                    "[REDACTED:api_key]",
                );
                "[REDACTED:api_key]"
            })
            .into_owned();
    }

    if opts.key_value_secrets {
        text = r
            .kv_secret
            .replace_all(&text, |caps: &Captures| {
                if let (Some(pre), Some(val), Some(post)) = (caps.get(1), caps.get(2), caps.get(3))
                {
                    if val.as_str().starts_with("[REDACTED:") {
                        return caps[0].to_string();
                    }
                    record_hit(
                        &mut counts,
                        &mut previews,
                        "secret_field",
                        val.as_str(),
                        "[REDACTED:secret]",
                    );
                    format!("{}[REDACTED:secret]{}", pre.as_str(), post.as_str())
                } else if let (Some(key), Some(sep), Some(val)) =
                    (caps.get(4), caps.get(5), caps.get(6))
                {
                    if val.as_str().starts_with("[REDACTED:") {
                        return caps[0].to_string();
                    }
                    record_hit(
                        &mut counts,
                        &mut previews,
                        "secret_field",
                        val.as_str(),
                        "[REDACTED:secret]",
                    );
                    format!("{}{}[REDACTED:secret]", key.as_str(), sep.as_str())
                } else {
                    caps[0].to_string()
                }
            })
            .into_owned();
    }

    if opts.emails {
        text = r
            .email
            .replace_all(&text, |caps: &Captures| {
                record_hit(
                    &mut counts,
                    &mut previews,
                    "email",
                    &caps[0],
                    "[REDACTED:email]",
                );
                "[REDACTED:email]"
            })
            .into_owned();
    }

    if opts.ips {
        text = r
            .ipv4
            .replace_all(&text, |caps: &Captures| {
                record_hit(&mut counts, &mut previews, "ip", &caps[0], "[REDACTED:ip]");
                "[REDACTED:ip]"
            })
            .into_owned();

        text = r
            .ipv6
            .replace_all(&text, |caps: &Captures| {
                record_hit(&mut counts, &mut previews, "ip", &caps[0], "[REDACTED:ip]");
                "[REDACTED:ip]"
            })
            .into_owned();
    }

    let total_replacements = counts.values().sum();
    RedactionResult {
        redacted: text,
        counts,
        total_replacements,
        previews,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redacts_bearer_jwt_apikey_url_encoded_and_multiline_pem() {
        let sample = concat!(
            "Authorization: Bearer%20my_super_secret_token_123\n",
            "Authorization: Basic dXNlcjpwYXNzMTIz\n",
            "Cookie: session=abcdef0123456789\n",
            "url=https://example.com/cb?access_token%3Dsk-1234567890abcdefghijklmnop&tok=eyJhbGciOiJIUzI1NiJ9%2EeyJzdWIiOiIxIn0%2Esig123456\n",
            "aws=AKIAIOSFODNN7EXAMPLE\n",
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAtest\n-----END RSA PRIVATE KEY-----\n",
            "{\"password\":\"hunter2\",\"client_ip\":\"203.0.113.42\",\"user\":\"dev@example.com\"}"
        );
        let opts = RedactOptions {
            emails: true,
            ips: true,
            ..RedactOptions::default()
        };
        let res = redact_text(sample, opts);
        assert!(!res.redacted.contains("my_super_secret_token_123"));
        assert!(!res.redacted.contains("dXNlcjpwYXNzMTIz"));
        assert!(!res.redacted.contains("abcdef0123456789"));
        assert!(!res.redacted.contains("sk-1234567890"));
        assert!(!res.redacted.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!res.redacted.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(!res.redacted.contains("MIIEowIBAAKCAQEAtest"));
        assert!(!res.redacted.contains("hunter2"));
        assert!(!res.redacted.contains("203.0.113.42"));
        assert!(!res.redacted.contains("dev@example.com"));
        assert!(res.total_replacements >= 10);
        // Ensure preview hints never expose raw secret tails.
        assert!(res.previews.iter().all(|p| !p.hint.contains("hunter2")));
        assert!(res
            .previews
            .iter()
            .all(|p| !p.hint.contains("my_super_secret_token_123")));
    }

    #[test]
    fn test_default_keeps_emails_and_ips_unless_enabled() {
        let sample = "user dev@example.com connected from 203.0.113.42";
        let default_res = redact_text(sample, RedactOptions::default());
        assert_eq!(default_res.redacted, sample);
        assert_eq!(default_res.total_replacements, 0);
    }

    #[test]
    fn test_hostile_multibyte_json_pem_and_preview_cap() {
        let mut big = String::new();
        for i in 0..60 {
            big.push_str(&format!("password=pw{i}_🔐secret\n"));
        }
        big.push_str(
            "\"k\":\"-----BEGIN EC PRIVATE KEY-----\\nMHcCAQEEtest\\n-----END EC PRIVATE KEY-----\"",
        );
        let res = redact_text(&big, RedactOptions::default());
        assert!(!res.redacted.contains("MHcCAQEEtest"));
        assert!(!res.redacted.contains("pw0_🔐secret"));
        assert_eq!(res.previews.len(), 40);
        assert_eq!(res.total_replacements, 61);
    }
}
