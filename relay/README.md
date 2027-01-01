# relay

The server, in Rust. It holds locked messages until they are delivered, for 7 days at most.

**Not finished.** So far this is only the storage. Nothing can reach it over a network yet.

Done so far:

- doors: made, knocked on once, approved, reopened after a junk knock, and shut off
- boxes: left, collected in order, and deleted once the reader confirms them
- limits: one box size, 200 waiting boxes for each side, and a cap on the whole file
- sweeping: boxes after 7 days, and doors nothing has been sent through for 90 days
- erasing: deleted boxes are wiped from the database, and its log is emptied

What it keeps on disk:

- **For a door:** fingerprints of the door and the two pass keys, the public keys until
  someone knocks, whether the guest is in, the day it was last used, and whether either
  side has boxes that expired unread.
- **For a box:** the door's fingerprint, which side it's for, its place in that list, its
  own fingerprint, the day it arrived, and the 8,192 locked bytes.

Erasing covers the relay's own files. A disk or a hosting company can still keep old
copies that no program can reach.

- `src/lib.rs` has the limits and the errors.
- `src/store.rs` is the storage.
- `tests/` says what the rest of the project may rely on.

Run the tests with `cargo test --locked`.
