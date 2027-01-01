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

Approved on 2026-12-31. These bring in others, and `core/Cargo.lock` fixes the exact
version of every one. New versions wait a week before they're used here, unless they
fix a security problem.
