use cael_core::storage::atomic_write_file;
use cael_core::themes::{extract_theme_bg_rgb, find_theme_block};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[test]
fn regression_themes_find_theme_block_skips_comment_braces_before_rule_body() {
    let css_open_brace_comment = r#"
html[data-theme="dark"] /* { fake */ {
  --bg: #112233;
  --text: #eeeeee;
}
"#;
    assert!(find_theme_block(css_open_brace_comment, true).is_some());
    assert_eq!(
        extract_theme_bg_rgb(css_open_brace_comment, true),
        (0x11, 0x22, 0x33)
    );

    let css_pair_brace_comment = r#"
html[data-theme="light"] /* { fake } */ {
  --bg: #ddeeff;
  --text: #111111;
}
"#;
    assert!(find_theme_block(css_pair_brace_comment, false).is_some());
    assert_eq!(
        extract_theme_bg_rgb(css_pair_brace_comment, false),
        (0xdd, 0xee, 0xff)
    );
}

#[test]
fn regression_concurrent_atomic_write_file_contention() {
    let dir = TempDir::new().unwrap();
    let target = Arc::new(dir.path().join("contended.txt"));
    std::fs::write(&*target, b"init").unwrap();

    let mut handles = Vec::new();
    for t in 0..8 {
        let p = Arc::clone(&target);
        handles.push(std::thread::spawn(move || {
            for i in 0..20 {
                let payload = format!("thread-{t}-iter-{i}-{}", "x".repeat(128));
                atomic_write_file(&p, None, payload.as_bytes(), 64 * 1024).unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    let final_str = std::fs::read_to_string(&*target).unwrap();
    assert!(final_str.starts_with("thread-"));
}

#[test]
fn regression_themes_find_theme_block_is_linear_on_pathological_1mb_input() {
    // 1 MB of repeated `html[data-theme="dark"];` without `{` would go O(N^2) if `i` didn't
    // jump past `;` / EOF.
    let unit = "html[data-theme=\"dark\"];";
    let repeats = (1024 * 1024) / unit.len();
    let mut big_semicolons = unit.repeat(repeats);
    big_semicolons.push_str("html[data-theme=\"dark\"] { --bg: #123456; }");

    let t0 = Instant::now();
    assert_eq!(
        extract_theme_bg_rgb(&big_semicolons, true),
        (0x12, 0x34, 0x56)
    );
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "semicolon-separated pathological CSS took {:?}",
        t0.elapsed()
    );

    // 1 MB of repeated `data-theme="dark" ` with no `{` and trailing unclosed `/*`
    let no_brace_unit = "html[data-theme=\"dark\"] ";
    let mut big_no_brace = no_brace_unit.repeat((1024 * 1024) / no_brace_unit.len());
    big_no_brace.push_str("/* unclosed comment");

    let t1 = Instant::now();
    assert_eq!(find_theme_block(&big_no_brace, true), None);
    assert!(
        t1.elapsed() < Duration::from_secs(1),
        "no-brace pathological CSS took {:?}",
        t1.elapsed()
    );
}
