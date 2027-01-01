# core

The lock core, in Rust: keys, links, locking and opening messages. Used by both the app and the guest page.

**Not finished, and not safe to rely on yet.**

Done so far: a small interface for making keys, starting a chat, and locking and opening
messages. Every chat carries a version number, and other versions are refused. Keys are
only kept in memory for now.

- `src/lib.rs` is the interface. Everything else uses only this.
- `src/mls.rs` is the only file that touches the encryption library.
- `tests/interface.rs` says what the rest of the project may rely on.

Run the tests with `cargo test --locked`.
