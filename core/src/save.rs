//! What a save looks like: a version, random salt, then everything locked.
//! The app gives the key and keeps it somewhere safer than the save.

use crate::{mls, Error};

/// Locks saves on one device. Keep it in the phone's keychain.
pub type SaveKey = [u8; 32];

/// A chat ready to write to disk.
pub struct Saved {
    pub bytes: Vec<u8>,
    /// Hand this to `Chat::written` once the bytes are safely on disk.
    pub mark: u64,
}

/// A new random key for locking saves.
pub fn new_save_key() -> Result<SaveKey, Error> {
    mls::random()
}

/// The layout of a save. Separate from the chat version, because saves never
/// leave the device.
const SAVE_VERSION: u8 = 2;

/// Part of the lock, so one kind of save can't pass for another.
#[derive(Clone, Copy)]
pub enum Kind {
    Invite = 1,
    Waiting = 2,
    Knock = 3,
    Chat = 4,
}

pub fn lock(kind: Kind, key: &SaveKey, inside: &Out) -> Result<Vec<u8>, Error> {
    let salt: [u8; 32] = mls::random()?;
    let locked = mls::lock_save(key, &salt, &label(kind), &inside.0)?;
    Ok([&[SAVE_VERSION], &salt[..], &locked].concat())
}

pub fn open(kind: Kind, key: &SaveKey, saved: &[u8]) -> Result<Vec<u8>, Error> {
    let (version, rest) = saved.split_first().ok_or(Error::Broken)?;
    if *version != SAVE_VERSION {
        return Err(Error::WrongVersion);
    }
    let (salt, locked) = rest.split_first_chunk::<32>().ok_or(Error::Broken)?;
    mls::open_save(key, salt, &label(kind), locked)
}

fn label(kind: Kind) -> Vec<u8> {
    [b"Side Door save".as_slice(), &[SAVE_VERSION, kind as u8]].concat()
}

/// Writes one piece after another, each with its length in front.
#[derive(Default)]
pub struct Out(Vec<u8>);

impl Out {
    pub fn bytes(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
    }

    pub fn number(&mut self, number: u64) {
        self.0.extend_from_slice(&number.to_be_bytes());
    }
}

/// Reads the pieces back in the same order.
pub struct In<'a>(pub &'a [u8]);

impl<'a> In<'a> {
    pub fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let length = usize::try_from(self.number()?).or(Err(Error::Broken))?;
        let (bytes, rest) = self.0.split_at_checked(length).ok_or(Error::Broken)?;
        self.0 = rest;
        Ok(bytes)
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.bytes()?.try_into().or(Err(Error::Broken))
    }

    pub fn text(&mut self) -> Result<&'a str, Error> {
        std::str::from_utf8(self.bytes()?).or(Err(Error::Broken))
    }

    pub fn number(&mut self) -> Result<u64, Error> {
        let (number, rest) = self.0.split_first_chunk().ok_or(Error::Broken)?;
        self.0 = rest;
        Ok(u64::from_be_bytes(*number))
    }

    pub fn end(self) -> Result<(), Error> {
        if self.0.is_empty() { Ok(()) } else { Err(Error::Broken) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::pair, Chat};

    const KEY: SaveKey = [7; 32];

    #[test]
    fn a_save_cut_short_inside_the_lock_is_refused() {
        // Can't happen without the key, but it must never crash the app.
        let (mut owner, _) = pair();
        owner.lock("hi", 0).unwrap();
        let inside = open(Kind::Chat, &KEY, &owner.save(&KEY).unwrap().bytes).unwrap();
        for cut in (0..inside.len()).step_by(211).chain(inside.len() - 40..inside.len()) {
            let saved = lock(Kind::Chat, &KEY, &Out(inside[..cut].to_vec())).unwrap();
            assert!(Chat::restore(&saved, &KEY).is_err(), "cut at {cut}");
        }
        let longer = Out([&inside[..], &[0]].concat());
        let saved = lock(Kind::Chat, &KEY, &longer).unwrap();
        assert_eq!(Chat::restore(&saved, &KEY).err(), Some(Error::Broken));
    }

    #[test]
    fn a_key_change_nobody_took_up_does_not_block_restoring() {
        let (mut owner, mut guest) = pair();
        for _ in 0..crate::MESSAGES_PER_KEYS {
            guest.open(&owner.send("x", 0).unwrap()[0]).unwrap();
        }
        owner.lock("new keys", 0).unwrap();
        let saved = owner.save(&KEY).unwrap();
        let mut owner = Chat::restore(&saved.bytes, &KEY).unwrap();
        let boxes = owner.unsent().to_vec();
        assert_eq!(boxes.len(), 2);
        for locked in &boxes {
            guest.open(locked).unwrap();
            owner.delivered(locked);
        }
        owner.open(&guest.send("back", 0).unwrap()[0]).unwrap();
    }
}
