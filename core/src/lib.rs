//! Side Door's lock core.
//!
//! Everything else in the project locks and opens messages through this small
//! interface. The encryption library behind it is only ever named in `mls.rs`,
//! so it can be replaced without touching the rest.
//!
//! Not finished, and not safe to rely on yet. Still to come: what goes inside
//! a knock, message numbers, one size for everything, matching words,
//! timers and safe saving.

mod link;
mod mls;
mod text;

use std::fmt;

use link::{Door, Fingerprint};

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

/// The owner's side of a link nobody has used yet. Its keys are fresh, and no
/// other link ever shares them.
pub struct Invite {
    /// Gone once someone has been let in, so a link works once.
    device: Option<mls::Device>,
    door: Door,
    keys: Vec<u8>,
    print: Fingerprint,
}

impl Invite {
    /// Makes a door and new keys.
    pub fn new() -> Result<Self, Error> {
        let device = mls::Device::new()?;
        let door = device.random()?;
        let keys = stamp(device.public_keys()?);
        let print = link::fingerprint(&door, &keys)?;
        Ok(Invite { device: Some(device), door, keys, print })
    }

    /// The mailbox on the relay.
    pub fn door(&self) -> Door {
        self.door
    }

    /// Public keys for the relay to hold until someone knocks. They can't open
    /// anything, and the link gives away any change to them.
    pub fn keys(&self) -> &[u8] {
        &self.keys
    }

    /// The link to give to one person. `site` is the guest page's address.
    pub fn link(&self, site: &str) -> Result<String, Error> {
        link::write(site, &self.door, &self.print)
    }

    /// Opens a knock. A bad one changes nothing. A good one uses the link up.
    pub fn join(&mut self, knock: &[u8]) -> Result<Chat, Error> {
        let knock = unstamp(knock)?;
        let device = self.device.take().ok_or(Error::Refused)?;
        match device.join(&chat_id(&self.door), knock) {
            Ok(chat) => Ok(Chat(chat)),
            Err((device, error)) => {
                self.device = Some(device);
                Err(error)
            }
        }
    }
}

/// A link someone was given.
pub struct Link {
    door: Door,
    print: Fingerprint,
}

impl Link {
    /// Reads a whole link, or just the part from the `#` on.
    pub fn read(link: &str) -> Result<Self, Error> {
        link::read(link).map(|(door, print)| Link { door, print })
    }

    /// The mailbox on the relay.
    pub fn door(&self) -> Door {
        self.door
    }

    /// Starts a chat with the keys the relay handed over, if they're the ones
    /// the link promised. Returns the chat and the knock to send.
    pub fn start(&self, keys: &[u8]) -> Result<(Chat, Vec<u8>), Error> {
        let owner = unstamp(keys)?;
        if link::fingerprint(&self.door, keys)? != self.print {
            return Err(Error::Refused);
        }
        let (chat, knock) = mls::Device::new()?.start(&chat_id(&self.door), owner)?;
        Ok((Chat(chat), stamp(knock)))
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
impl fmt::Debug for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invite")
    }
}
impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Link")
    }
}
impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Chat")
    }
}

/// The version is part of the chat's ID, which both sides' keys depend on.
/// The byte `stamp` adds is only there to give a clear error early.
fn chat_id(door: &Door) -> [u8; 17] {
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
