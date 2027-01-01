//! Side Door's lock core.
//!
//! Everything else in the project locks and opens messages through this small
//! interface. The encryption library behind it is only ever named in `mls.rs`,
//! so it can be replaced without touching the rest.
//!
//! Not finished, and not safe to rely on yet.

mod chat;
mod inside;
mod link;
mod mls;
mod save;
mod text;
mod timer;
mod words;

use std::fmt;

pub use chat::{Chat, Message, Opened};
use inside::Between;
use link::{Door, Fingerprint};
pub use save::{new_save_key, SaveKey, Saved};
use save::{In, Kind, Out};
pub use timer::Countdown;
pub use words::Words;

/// The rules a chat follows: which encryption, which settings, which layout.
/// Any change that an older copy couldn't read needs a new number.
pub const CHAT_VERSION: u8 = 1;

/// The longest name a guest can knock with, in bytes.
pub const MAX_NAME: usize = 100;
/// The longest message a guest can knock with, in bytes. Roughly 330 words. It
/// shares its box with the start of the chat, so it's shorter than the rest.
pub const MAX_FIRST: usize = 2000;
/// The longest message in an open chat, in bytes. Roughly 500 words.
pub const MAX_TEXT: usize = 3000;
/// Everything either side sends is exactly this many bytes.
pub const BOX: usize = 8192;
/// A side whose turn it is changes keys after this many messages, or a day.
pub const MESSAGES_PER_KEYS: u32 = 20;
pub const DAY: u64 = 24 * 60 * 60;
/// The shortest and longest timer for disappearing messages, in seconds: one
/// minute and 30 days.
pub const MIN_TIMER: u32 = 60;
pub const MAX_TIMER: u32 = 30 * DAY as u32;

/// Proves to the relay which side of a door is asking. Each side makes its own,
/// new for every link. Send it only to the relay, inside the request, and never
/// in a web address. It opens no messages.
pub type PassKey = [u8; 32];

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
    /// Locked with keys from a change that hasn't arrived. Keep the box and try
    /// again after the ones before it. If nothing is left to wait for, the
    /// change is lost, and the chat needs a new link.
    KeysMissing,
    /// The name or message is over its limit.
    TooLong,
    /// The name is empty, or has characters that could fool whoever reads it.
    BadName,
    /// The timer is shorter or longer than allowed.
    BadTimer,
    /// Something went wrong on this device.
    Failed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::WrongVersion => "wrong version",
            Error::Broken => "broken",
            Error::Refused => "refused",
            Error::KeysMissing => "keys missing",
            Error::TooLong => "too long",
            Error::BadName => "bad name",
            Error::BadTimer => "bad timer",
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
    pass: PassKey,
    keys: Vec<u8>,
    print: Fingerprint,
}

impl Invite {
    /// Makes a door and new keys.
    pub fn new() -> Result<Self, Error> {
        let device = mls::Device::new()?;
        let door = mls::random()?;
        let keys = stamp(device.public_keys()?);
        let print = link::fingerprint(&door, &keys)?;
        Ok(Invite { device: Some(device), door, pass: mls::random()?, keys, print })
    }

    /// The mailbox on the relay.
    pub fn door(&self) -> Door {
        self.door
    }

    /// Shows the relay that this door is the owner's. Anyone who has it can let
    /// people in or shut the link off. Only the relay gets it.
    pub fn pass(&self) -> PassKey {
        self.pass
    }

    /// Public keys for the relay to hold until someone knocks. They can't open
    /// anything, and the link gives away any change to them.
    pub fn keys(&self) -> &[u8] {
        &self.keys
    }

    /// Save this before giving the link to anyone. Once a knock opens, save
    /// the knock in its place, in one step.
    pub fn save(&self, key: &SaveKey) -> Result<Vec<u8>, Error> {
        let mut out = Out::default();
        self.device.as_ref().ok_or(Error::Refused)?.write(&mut out)?;
        out.bytes(&self.door);
        out.bytes(&self.pass);
        out.bytes(&self.keys);
        out.bytes(&self.print);
        save::lock(Kind::Invite, key, &out)
    }

    pub fn restore(saved: &[u8], key: &SaveKey) -> Result<Self, Error> {
        let bytes = save::open(Kind::Invite, key, saved)?;
        let mut from = In(&bytes);
        let device = Some(mls::Device::read(&mut from)?);
        let (door, pass) = (from.array()?, from.array()?);
        let (keys, print) = (from.bytes()?.to_vec(), from.array()?);
        from.end()?;
        Ok(Invite { device, door, pass, keys, print })
    }

    /// The link to give to one person. `site` is the guest page's address.
    pub fn link(&self, site: &str) -> Result<String, Error> {
        link::write(site, &self.door, &self.print)
    }

    /// Opens a knock. A bad one changes nothing. A good one uses the link up,
    /// whether or not the guest is then let in.
    pub fn open(&mut self, knock: &[u8]) -> Result<Knock, Error> {
        let (start, first) = split(unstamp(knock)?)?;
        let (door, pass, print) = (self.door, self.pass, self.print);
        let device = self.device.take().ok_or(Error::Refused)?;
        let opened = device.join(&chat_id(&door), start, |chat| {
            let bytes = chat.open(first)?;
            inside::read_knock(&between(chat, door)?.1, inside::unpad(&bytes)?)
        });
        match opened {
            Ok((chat, (name, text))) => Ok(Knock { chat, door, pass, print, name, text }),
            Err((device, error)) => {
                self.device = Some(device);
                Err(error)
            }
        }
    }
}

/// Someone at the door. Drop this to turn them away.
pub struct Knock {
    chat: mls::Chat,
    door: Door,
    pass: PassKey,
    print: Fingerprint,
    name: String,
    text: String,
}

impl Knock {
    /// The mailbox on the relay.
    pub fn door(&self) -> Door {
        self.door
    }

    /// Shows the relay that this is the door's owner. Only the relay gets it.
    pub fn pass(&self) -> PassKey {
        self.pass
    }

    /// What the guest calls themselves. Nobody has checked it. Show it as
    /// plain text only.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Their first message. Show it as plain text only.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Lets the guest in. The answer waits in the chat's outbox. Save the chat
    /// in place of the knock, in one step.
    pub fn approve(self) -> Result<Chat, Error> {
        let (sent, _) = between(&self.chat, self.door)?;
        Chat::new(self.chat, &self.print, self.pass)?.answer(&inside::come_in(&sent))
    }

    pub fn save(&self, key: &SaveKey) -> Result<Vec<u8>, Error> {
        let mut out = Out::default();
        self.chat.write(&mut out)?;
        out.bytes(&self.door);
        out.bytes(&self.pass);
        out.bytes(&self.print);
        out.bytes(self.name.as_bytes());
        out.bytes(self.text.as_bytes());
        save::lock(Kind::Knock, key, &out)
    }

    pub fn restore(saved: &[u8], key: &SaveKey) -> Result<Self, Error> {
        let bytes = save::open(Kind::Knock, key, saved)?;
        let mut from = In(&bytes);
        let chat = mls::Chat::read(&mut from)?;
        let (door, pass, print) = (from.array()?, from.array()?, from.array()?);
        let (name, text) = (from.text()?.into(), from.text()?.into());
        from.end()?;
        Ok(Knock { chat, door, pass, print, name, text })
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

    /// Knocks, using the keys the relay handed over, if they're the ones the
    /// link promised. Returns the guest's side and the knock to send. Save the
    /// guest's side first.
    pub fn knock(&self, keys: &[u8], name: &str, text: &str) -> Result<(Waiting, Vec<u8>), Error> {
        let owner = unstamp(keys)?;
        if link::fingerprint(&self.door, keys)? != self.print {
            return Err(Error::Refused);
        }
        let (mut chat, start) = mls::Device::new()?.start(&chat_id(&self.door), owner)?;
        let (sent, _) = between(&chat, self.door)?;
        let first = inside::knock(&sent, name, text)?;
        let first = chat::seal(&mut chat, &first, room_after(&start)?)?;
        let knock = stamp(join(&start, &first));
        let waiting = Waiting {
            chat: Some(chat),
            door: self.door,
            pass: mls::random()?,
            print: self.print,
            knock: knock.clone(),
        };
        Ok((waiting, knock))
    }
}

/// A guest who has knocked. They can't write more until they're let in.
pub struct Waiting {
    chat: Option<mls::Chat>,
    door: Door,
    pass: PassKey,
    print: Fingerprint,
    knock: Vec<u8>,
}

impl Waiting {
    /// The mailbox on the relay.
    pub fn door(&self) -> Door {
        self.door
    }

    /// Shows the relay that this is the guest who knocked. Only the relay gets it.
    pub fn pass(&self) -> PassKey {
        self.pass
    }

    /// The same knock again, in case the first try didn't get through.
    pub fn knock(&self) -> &[u8] {
        &self.knock
    }

    pub fn save(&self, key: &SaveKey) -> Result<Vec<u8>, Error> {
        let mut out = Out::default();
        self.chat.as_ref().ok_or(Error::Refused)?.write(&mut out)?;
        out.bytes(&self.door);
        out.bytes(&self.pass);
        out.bytes(&self.print);
        out.bytes(&self.knock);
        save::lock(Kind::Waiting, key, &out)
    }

    pub fn restore(saved: &[u8], key: &SaveKey) -> Result<Self, Error> {
        let bytes = save::open(Kind::Waiting, key, saved)?;
        let mut from = In(&bytes);
        let chat = Some(mls::Chat::read(&mut from)?);
        let (door, pass, print) = (from.array()?, from.array()?, from.array()?);
        let knock = from.bytes()?.to_vec();
        from.end()?;
        Ok(Waiting { chat, door, pass, print, knock })
    }

    /// Opens the owner's answer. Anything that isn't a yes changes nothing.
    pub fn open(&mut self, answer: &[u8]) -> Result<Chat, Error> {
        let answer = unstamp(answer)?;
        let chat = self.chat.as_mut().ok_or(Error::Refused)?;
        let bytes = chat.open(answer)?;
        inside::read_come_in(&between(chat, self.door)?.1, inside::unpad(&bytes)?)?;
        Chat::new(self.chat.take().ok_or(Error::Failed)?, &self.print, self.pass)
    }
}

// Never print what's inside.
impl fmt::Debug for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invite")
    }
}
impl fmt::Debug for Knock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Knock")
    }
}
impl fmt::Debug for Waiting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Waiting")
    }
}
impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Link")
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

/// Who's who: first for what this side sends, then for what it gets.
fn between(chat: &mls::Chat, door: Door) -> Result<(Between, Between), Error> {
    let (me, them) = chat.sides()?;
    let sent = Between { door, from: me.clone(), to: them.clone() };
    Ok((sent, Between { door, from: them, to: me }))
}

/// A knock is two pieces: the start of the chat, and the first message.
fn join(start: &[u8], first: &[u8]) -> Vec<u8> {
    [&(start.len() as u32).to_be_bytes(), start, first].concat()
}

/// What's left of a box for the first message: all but the version, the length
/// and the start.
fn room_after(start: &[u8]) -> Result<usize, Error> {
    (BOX - 1 - 4).checked_sub(start.len()).ok_or(Error::Failed)
}

fn split(knock: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    let (length, rest) = knock.split_first_chunk().ok_or(Error::Broken)?;
    rest.split_at_checked(u32::from_be_bytes(*length) as usize).ok_or(Error::Broken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::Setting;

    pub fn pair() -> (Chat, Chat) {
        let mut owner = Invite::new().unwrap();
        let link = Link { door: owner.door, print: owner.print };
        let (mut guest, knock) = link.knock(owner.keys(), "Sam", "hi").unwrap();
        let mut owner = owner.open(&knock).unwrap().approve().unwrap();
        let answer = owner.take_all().remove(0);
        (owner, guest.open(&answer).unwrap())
    }

    /// A knock from a changed app: properly locked, with anything inside.
    fn forged(owner: &Invite, inside: impl FnOnce(Between) -> Vec<u8>) -> Vec<u8> {
        let keys = unstamp(owner.keys()).unwrap();
        let (mut chat, start) =
            mls::Device::new().unwrap().start(&chat_id(&owner.door), keys).unwrap();
        let sent = between(&chat, owner.door).unwrap().0;
        let first = chat::seal(&mut chat, &inside(sent), room_after(&start).unwrap()).unwrap();
        stamp(join(&start, &first))
    }

    #[test]
    fn a_knock_with_the_wrong_door_or_keys_inside_is_refused() {
        let mut owner = Invite::new().unwrap();
        let good = |b: &Between| inside::knock(b, "Sam", "hi").unwrap();
        let swap = |b: Between| Between { from: b.to, to: b.from, door: b.door };
        let bad = [
            forged(&owner, |b| good(&Between { door: [7; 16], ..b })),
            forged(&owner, |b| good(&Between { from: vec![7; 32], ..b })),
            forged(&owner, |b| good(&Between { to: vec![7; 32], ..b })),
            forged(&owner, |b| good(&swap(b))),
            forged(&owner, |b| inside::come_in(&b)),
            forged(&owner, |_| inside::text(1, 0, Setting::default(), "hi")),
            forged(&owner, |_| Vec::new()),
            forged(&owner, |b| good(&b)[..81].to_vec()),
            // The name claims to be longer than what's there.
            forged(&owner, |b| good(&b)[..83].to_vec()),
            // Not text at all.
            forged(&owner, |b| [&good(&b)[..], &[0xff]].concat()),
            // A name the guest's own app would have refused.
            forged(&owner, |b| {
                let mut bytes = good(&b);
                bytes[82] = b'\n';
                bytes
            }),
            forged(&owner, |b| [good(&b), vec![b'x'; MAX_FIRST]].concat()),
        ];
        for (i, knock) in bad.iter().enumerate() {
            assert_eq!(owner.open(knock).err(), Some(Error::Refused), "case {i}");
        }
        // None of that used the link up.
        let real = forged(&owner, |b| good(&b));
        assert_eq!(owner.open(&real).unwrap().name(), "Sam");
    }

    #[test]
    fn a_yes_with_the_wrong_door_or_keys_inside_is_refused() {
        let mut owner = Invite::new().unwrap();
        let link = Link { door: owner.door, print: owner.print };
        let (mut guest, knock) = link.knock(owner.keys(), "Sam", "hi").unwrap();
        let mut chat = owner.open(&knock).unwrap().chat;
        let sent = between(&chat, owner.door).unwrap().0;
        for wrong in [
            inside::come_in(&Between { door: [7; 16], ..sent.clone() }),
            inside::come_in(&Between { from: sent.to.clone(), to: sent.from.clone(), door: sent.door }),
            [inside::come_in(&sent), vec![0]].concat(),
            inside::knock(&sent, "Sam", "hi").unwrap(),
        ] {
            let answer = stamp(chat::seal(&mut chat, &wrong, BOX - 1).unwrap());
            assert_eq!(guest.open(&answer).err(), Some(Error::Refused));
        }
        let answer = stamp(chat::seal(&mut chat, &inside::come_in(&sent), BOX - 1).unwrap());
        assert!(guest.open(&answer).is_ok());
    }
}
