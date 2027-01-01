# Package rule

No package gets added to Side Door without the owner's yes. This covers Rust
crates, npm packages, GitHub Actions and anything else written by someone else.

Before adding one, say:

1. its name and exact version
2. who makes it
3. why it's needed

Once it's approved, pin that exact version and list it below.

## Approved packages

| Package | Version | Who makes it | Why |
| --- | --- | --- | --- |
| [openmls](https://github.com/openmls/openmls) | 0.10.0 | Phoenix R&D and CE Labs | All locking and opening |
| openmls_rust_crypto | 0.7.0 | Same | The math OpenMLS runs on |
| openmls_traits | 0.7.0 | Same | Joins OpenMLS's parts |
| openmls_basic_credential | 0.7.0 | Same | Signing keys |
| [wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen) | 0.2.131 | The wasm-bindgen project | The web version |
| wasm-bindgen-cli | 0.2.131 | Same | A tool, not part of the app. Joins the web version to a page |
| [axum](https://github.com/tokio-rs/axum) | 0.8.9 | The Tokio project | The relay: takes web requests |
| [tokio](https://github.com/tokio-rs/tokio) | 1.55.0 | The Tokio project | The relay: many connections at once |
| [rusqlite](https://github.com/rusqlite/rusqlite) | 0.44.0 | The rusqlite project | The relay: its database, SQLite included |
| [sha2](https://github.com/RustCrypto/hashes) | 0.11.3 | RustCrypto | The relay: fingerprints |

The relay's four were approved on 2027-01-01, and axum and tokio aren't in use yet. The
rest were approved on 2026-12-31. These bring in others, and `core/Cargo.lock` and
`relay/Cargo.lock` fix the exact version of every one. New versions wait a week before they're used here, unless they
fix a security problem.
