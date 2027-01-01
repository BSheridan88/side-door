//! Side Door's lock core.
//!
//! Everything else in the project locks and opens messages through this small
//! interface. The encryption library behind it is only ever named in `mls.rs`,
//! so it can be replaced without touching the rest.
//!
//! Not finished, and not safe to rely on yet. Still to come: links, what goes
//! inside a knock, message numbers, one size for everything, matching words,
//! timers and safe saving.

mod mls;

use std::fmt;

/// The rules a chat follows: which encryption, which settings, which layout.
/// Any change that an older copy couldn't read needs a new number.
pub const CHAT_VERSION: u8 = 1;

/// Why something didn't work. Says nothing about keys or text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// Made by a version this copy doesn't know.
    WrongVersion,
    /// Not something Side Door made, or cut short.
    Broken,
    /// Changed, repeated, or meant for another chat.
    Refused,
    /// Something went wrong on this device.
    Failed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::WrongVersion => "wrong version",
            Error::Broken => "broken",
            Error::Refused => "refused",
            Error::Failed => "failed",
        })
    }
}

impl std::error::Error for Error {}

/// One side's fresh keys, for one chat only. Starting or joining uses them up.
pub struct Device(mls::Device);

impl Device {
    /// Makes new keys.
    pub fn new() -> Result<Self, Error> {
        mls::Device::new().map(Device)
    }

    /// The public half, for the other side to start a chat with.
    /// Each call makes a new one-time key.
    pub fn public_keys(&self) -> Result<Vec<u8>, Error> {
        self.0.public_keys().map(stamp)
    }

    /// Guest: start a chat at `door` using the owner's public keys.
    /// Returns the chat and the knock to send.
    pub fn start(self, door: &[u8; 16], owner_keys: &[u8]) -> Result<(Chat, Vec<u8>), Error> {
        let (chat, knock) = self.0.start(&chat_id(door), unstamp(owner_keys)?)?;
        Ok((Chat(chat), stamp(knock)))
    }

    /// Owner: open a knock that was left at `door`.
    pub fn join(self, door: &[u8; 16], knock: &[u8]) -> Result<Chat, Error> {
        self.0.join(&chat_id(door), unstamp(knock)?).map(Chat)
    }
}

/// A chat between two people.
pub struct Chat(mls::Chat);

impl Chat {
    /// The version this chat was started with.
    pub fn version(&self) -> u8 {
        self.0.id().first().copied().unwrap_or(0)
    }

    /// Locks a message for the other side.
    pub fn lock(&mut self, text: &[u8]) -> Result<Vec<u8>, Error> {
        self.0.lock(text).map(stamp)
    }

    /// Opens a message from the other side. Each one opens once.
    pub fn open(&mut self, locked: &[u8]) -> Result<Vec<u8>, Error> {
        self.0.open(unstamp(locked)?)
    }
}

// Never print what's inside.
impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Device")
    }
}
impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Chat")
    }
}

/// The version is part of the chat's ID, which both sides' keys depend on.
/// The byte `stamp` adds is only there to give a clear error early.
fn chat_id(door: &[u8; 16]) -> [u8; 17] {
    let mut id = [CHAT_VERSION; 17];
    id[1..].copy_from_slice(door);
    id
}

fn stamp(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.insert(0, CHAT_VERSION);
    bytes
}

fn unstamp(bytes: &[u8]) -> Result<&[u8], Error> {
    match bytes.split_first() {
        None => Err(Error::Broken),
        Some((&CHAT_VERSION, rest)) => Ok(rest),
        Some(_) => Err(Error::WrongVersion),
    }
}
