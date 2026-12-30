# Third-Party Licenses & Notices

`cael-kit` embeds the following open-source font assets inside `crates/cael-ui/assets/fonts/` and builds on open-source Rust crates.

## Bundled Font Assets (`crates/cael-ui/assets/fonts/`)

| Font Family | Format | License | Source |
| --- | --- | --- | --- |
| **Atkinson Hyperlegible Next** (upright + italic variable, weights `200 800`) | WOFF2 | SIL OFL 1.1 (`crates/cael-ui/assets/fonts/OFL.txt`) | https://github.com/googlefonts/atkinson-hyperlegible-next (`7925f50f`) |
| **Atkinson Hyperlegible Mono** (upright + italic variable, weights `200 800`) | WOFF2 | SIL OFL 1.1 (`crates/cael-ui/assets/fonts/OFL.txt`) | https://github.com/googlefonts/atkinson-hyperlegible-next-mono (`154d5036`) |

## Workspace Rust Crates (`Cargo.toml`)

| Crate | License | Purpose |
| --- | --- | --- |
| `serde` / `serde_json` | MIT OR Apache-2.0 | Configuration, IPC, and catalog serialization |
| `flate2` | MIT OR Apache-2.0 | Pure-Rust gzip compression/decompression for embedded locale catalogs |
| `toml` | MIT OR Apache-2.0 | Configuration file parsing and serialization |
| `dirs` | MIT OR Apache-2.0 | Standard OS config and local data directory discovery |
| `notify` | CC0-1.0 | Filesystem watcher for live reload |
| `getrandom` | MIT OR Apache-2.0 | OS CSPRNG for CSP nonces and temp file names |
| `base64` | MIT OR Apache-2.0 | CSP nonce encoding |
| `percent-encoding` | MIT OR Apache-2.0 | Safe URL path encoding on Unix |
| `regex` *(optional, `redactor`)* | MIT OR Apache-2.0 | Linear-time secret and PII redaction |
| `zeroize` *(optional, `secrets`)* | MIT OR Apache-2.0 | Memory zeroization for sensitive keys and buffers |
| `subtle` *(optional, `secrets`)* | BSD-3-Clause | Constant-time clipboard digest comparison |
| `sha2` *(optional, `secrets`)* | MIT OR Apache-2.0 | SHA-256 hashing for clipboard ownership checks |
| `chacha20poly1305` *(optional, `secrets`)* | MIT OR Apache-2.0 | XChaCha20-Poly1305 AEAD encryption for `EncryptedBlobStore` |
| `hex` *(optional, `secrets`)* | MIT OR Apache-2.0 | Keyring master-key hex encoding |
| `keyring` *(optional, `secrets`)* | MIT OR Apache-2.0 | OS keychain integration (fail-closed) |
| `tao` | Apache-2.0 | Native windowing and event loop |
| `wry` | Apache-2.0 OR MIT | WebView embedding and custom protocols |
| `webview2-com` | MIT | Windows Edge WebView2 COM runtime tuning |
| `windows` | MIT OR Apache-2.0 | Win32 DirectWrite, Globalization, Registry, DWM, Named Pipes, Shell APIs |
