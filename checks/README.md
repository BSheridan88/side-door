# checks

Scripts that test and attack the other parts.

- `empty-test.sh` checks nothing about the app. It proves that tests run on GitHub
  after every push.
- `one-locking-file.sh` fails if anything but `core/src/mls.rs` uses an encryption
  library.
- `web-tests.py` runs every one of the core's tests in its web version, inside Firefox
  or Chrome. It fails if a test fails or goes missing.
