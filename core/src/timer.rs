//! Disappearing messages. The core says when a message's time is up. The app
//! does the deleting: on time while it's open, and before showing anything
//! when it opens.

use crate::{Error, MAX_TIMER, MIN_TIMER};

/// The chat's timer, and how many times it has been changed. The count is how
/// both sides end up with the same one, whatever order messages arrive in.
#[derive(Clone, Copy, Default)]
pub struct Setting {
    /// Seconds. 0 means no timer.
    seconds: u32,
    changes: u32,
}

impl Setting {
    pub fn timer(&self) -> Option<u32> {
        (self.seconds != 0).then_some(self.seconds)
    }

    pub fn set(&mut self, timer: Option<u32>) -> Result<(), Error> {
        if timer.is_some_and(|seconds| !allowed(seconds)) {
            return Err(Error::BadTimer);
        }
        self.seconds = timer.unwrap_or(0);
        self.changes = self.changes.saturating_add(1);
        Ok(())
    }

    /// Takes the other side's setting if it's newer. If both changed it at
    /// once, the owner's wins.
    pub fn hear(&mut self, other: Setting, from_owner: bool) {
        if other.changes > self.changes || (other.changes == self.changes && from_owner) {
            *self = other;
        }
    }

    pub fn write(&self) -> [u8; 8] {
        (u64::from(self.seconds) << 32 | u64::from(self.changes)).to_be_bytes()
    }

    pub fn read(bytes: &[u8; 8]) -> Result<Self, Error> {
        let both = u64::from_be_bytes(*bytes);
        let (seconds, changes) = ((both >> 32) as u32, both as u32);
        if seconds != 0 && !allowed(seconds) {
            return Err(Error::Refused);
        }
        Ok(Setting { seconds, changes })
    }
}

fn allowed(seconds: u32) -> bool {
    (MIN_TIMER..=MAX_TIMER).contains(&seconds)
}

/// How long one message has left on this device. Save it with the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Countdown {
    left: u32,
    /// The clock when this was last looked at.
    looked: u64,
}

impl Countdown {
    /// Start it when the message is first shown here, or, for your own
    /// message, when it's sent. `now` is seconds since 1970.
    pub fn start(timer: u32, now: u64) -> Self {
        Countdown { left: timer, looked: now }
    }

    /// True once the message has to go. Only time moving forward counts, so
    /// turning the clock back doesn't win back time already used.
    pub fn is_over(&mut self, now: u64) -> bool {
        let gone = u32::try_from(now.saturating_sub(self.looked)).unwrap_or(u32::MAX);
        self.left = self.left.saturating_sub(gone);
        self.looked = now;
        self.left == 0
    }
}
