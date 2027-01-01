# core

The lock core, in Rust: keys, links, locking and opening messages. Used by both the app and the guest page.

**Not finished, and not safe to rely on yet.**

Done so far:

- a small interface for starting a chat, and locking and opening messages
- a version number in every chat, with other versions refused
- links that work once, with fresh keys and a fingerprint the guest checks
- knocking with a name and first message, and being let in or turned away
- numbered messages with a time, so a missing one shows
- one size for everything sent: 8,192 bytes
- keys that change after 20 messages or a day, with the two sides taking turns
- six matching words, to check that nobody is sitting between two people
- pass keys, which show the relay which side of a door is asking
- a timer for disappearing messages, sent inside the lock
- saving, so a chat survives a restart or a crash, and nothing is sent before it's saved

The core makes locked saves. Writing them to disk, and keeping the key that opens them, is
the app's job.

- `src/lib.rs` is the interface. Everything else uses only this.
- `src/chat.rs` is a chat once both people are in.
- `src/save.rs` is what a save looks like.
- `src/inside.rs` is what goes inside a locked message.
- `src/link.rs` is what a link says, and `src/text.rs` is how it's spelled.
- `src/timer.rs` is disappearing messages. The app does the deleting.
- `src/words.rs` makes the matching words. We made the list in `src/words.txt` ourselves.
- `src/mls.rs` is the only file that touches the encryption library.
- `tests/` says what the rest of the project may rely on.

Run the tests with `cargo test --locked`, and the same ones in a real browser with
`../checks/web-tests.py firefox`.
