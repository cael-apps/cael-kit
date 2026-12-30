# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| Latest release | Yes |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately through GitHub Security Advisories:
https://github.com/cael-apps/cael-kit/security/advisories/new

Include a clear description of the issue, reproduction steps, and the affected crate and version.

## Security Architecture Summary

`cael-kit` provides shared security, privacy, and desktop runtime primitives designed to treat opened files, paths, IPC messages, and rendered inputs as untrusted:

- **Pre-open path and symlink validation:** UNC shares, raw device paths (`\\?\GLOBALROOT\...`, `\\.\...`, `//host/...`), NTFS Alternate Data Stream colons, Windows reserved device names, and disallowed symlinks or reparse points are blocked **before** `std::fs::canonicalize()` or opening files (`IO_REPARSE_TAG_WOF` and `IO_REPARSE_TAG_CLOUD*` allowlisted on Windows; `O_NOFOLLOW` enforced on Unix).
- **Atomic file writes:** Writes use same-directory `create_new` temporary files (`0o600` on Unix) with `Drop` cleanup guards, `sync_all()`, pre-replace TOCTOU target re-verification, and bounded file sizes while preserving `CRLF`/`LF` line endings and UTF-8 BOM.
- **Owner-only single-instance IPC:** Windows named pipes enforce `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE`, current-user SID DACLs, server PID/SID verification, and bounded overlapped reads. Unix domain sockets reside under `$XDG_RUNTIME_DIR` (or an owner-verified cache directory) with `0600` permissions and EUID checks.
- **Strict per-render CSP and script-tag escaping:** `cael-shell` generates fresh 128-bit cryptographic nonces (`default-src 'none'`; no `'unsafe-inline'` or `'unsafe-eval'` in `script-src`), rejects malformed CSP origin tokens containing whitespace or `;`, and escapes `<`, `>`, `&`, `U+2028`, and `U+2029` when embedding JSON in `<script>` tags.
- **Ephemeral, low-memory WebView defaults:** Hardware GPU acceleration defaults to off (`--disable-gpu` and separate `WebView2` vs `WebView2-gpu` User Data Folders on Windows; pre-thread `WEBKIT_DISABLE_COMPOSITING_MODE=1` scrubbed from child processes on Linux), and profiles default to ephemeral/incognito with stale profile cleanup.
- **BiDi spoofing and dialog continuation protection:** Unicode bidirectional control characters are stripped from formatted error messages, URLs, and in-app dialog content, and pending dialog responses are bound to `(nav_version, tab_id)` so stale or out-of-order replies cannot mutate active state.
- **Opt-in update checks only:** `cael_core::updater` sends no background or startup requests; user-triggered checks validate slash-delimited repository URL prefixes and enforce strict timeouts and a 512 KB response limit.
