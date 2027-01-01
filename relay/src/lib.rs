//! Side Door's relay: holds locked boxes until the other side has saved them.
//!
//! It can't open a box. It keeps no addresses, times, names or text, and on disk
//! every door and pass key is only a fingerprint.
//!
//! Not finished. It only answers this computer, and nothing slows a flood yet.

mod requests;
mod store;

use std::fmt;

pub use requests::{serve, today};
pub use store::{Print, Store, Waiting, WaitingBox};

/// A mailbox. The lock core picks it at random.
pub type Door = [u8; 16];
/// Proves who's asking. Each side of a door has its own, picked at random.
pub type Pass = [u8; 32];

/// Every box is exactly this many bytes, the same as in the lock core.
pub const BOX: usize = 8192;
/// The most an owner's public keys can take. Today they're 2,639 bytes.
pub const MAX_KEYS: usize = 4096;
/// How many boxes can wait for each side of a door.
pub const MAX_WAITING: u32 = 200;
/// A box lives for 6 to 7 days, because only the day it arrived is kept.
pub const BOX_DAYS: u32 = 7;
/// A door closes when nothing has been sent through it for this long. Looking
/// for messages doesn't count.
pub const DOOR_DAYS: u32 = 90;

/// Why something didn't work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// Used, expired, shut off, never there, or not yours. The relay never says
    /// which.
    Gone,
    /// The guest hasn't been let in yet.
    NotYet,
    /// The other side's list is full. Keep the box and try later.
    Full,
    /// The relay has no room for new doors.
    NoRoom,
    /// A box or the keys aren't the right size.
    BadSize,
    /// Something went wrong on the relay.
    Failed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Gone => "gone",
            Error::NotYet => "not yet",
            Error::Full => "full",
            Error::NoRoom => "no room",
            Error::BadSize => "bad size",
            Error::Failed => "failed",
        })
    }
}

impl std::error::Error for Error {}
