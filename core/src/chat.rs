//! A chat once both people are in: numbered messages and changing keys.
//!
//! Sending the same keys' worth twice is the worst thing that could happen
//! here, and a crash at the wrong moment could cause it. So locked boxes wait
//! in the chat, and only come out once the app says they're saved.

use std::fmt;

use crate::{
    inside,
    link::{Door, Fingerprint},
    mls,
    save::{self, In, Kind, Out, SaveKey, Saved},
    stamp,
    timer::Setting,
    unstamp, words, Error, PassKey, BOX, DAY, MAX_TEXT, MESSAGES_PER_KEYS,
};

/// Something from the other side.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Opened {
    Text(Message),
    /// The other side changed keys. Nothing to show.
    NewKeys,
}

/// A message from the other side.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// Counts up from 1, separately for each side.
    pub number: u64,
    /// Seconds since 1970, by the sender's clock. It may be wrong.
    pub time: u64,
    /// If set, delete the message this many seconds after it's first shown
    /// here. See `Countdown`.
    pub timer: Option<u32>,
    /// Show it as plain text only.
    pub text: String,
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Message {}", self.number)
    }
}

/// A chat between two people.
pub struct Chat {
    chat: mls::Chat,
    pass: PassKey,
    words: words::Words,
    timer: Setting,
    sent: u64,
    seen: Seen,
    /// Messages either way since keys last changed, and when that was.
    since_keys: u32,
    keys_from: Option<u64>,
    /// Locked and not yet confirmed by the relay, oldest first.
    outbox: Vec<Vec<u8>>,
    /// How many of those are safely on disk, and how many came before them.
    ready: usize,
    gone: u64,
}

impl Chat {
    pub(crate) fn new(chat: mls::Chat, link: &Fingerprint, pass: PassKey) -> Result<Self, Error> {
        let (me, them) = chat.sides()?;
        let guest = if chat.is_owner() { them } else { me };
        let guest = guest.try_into().or(Err(Error::Failed))?;
        let words = words::words(link, &guest, &chat.start_value()?)?;
        Ok(Chat {
            chat,
            pass,
            words,
            timer: Setting::default(),
            sent: 0,
            seen: Seen::default(),
            since_keys: 0,
            keys_from: None,
            outbox: Vec::new(),
            ready: 0,
            gone: 0,
        })
    }

    /// Puts the answer that lets the guest in first in the outbox.
    pub(crate) fn answer(mut self, answer: &[u8]) -> Result<Self, Error> {
        self.seal(answer)?;
        Ok(self)
    }

    /// Everything about the chat, locked with the device's key. Save it after
    /// every call to `lock`, `open`, `set_timer` and `delivered`, in one step
    /// with the message's text, in place of the save before it. Then call
    /// `written`. After opening a box, save before telling the relay you have
    /// it. Never go back to an older save, and never open one save twice.
    pub fn save(&self, key: &SaveKey) -> Result<Saved, Error> {
        let mut out = Out::default();
        self.chat.write(&mut out)?;
        out.bytes(&self.pass);
        out.bytes(self.words.join(" ").as_bytes());
        out.bytes(&self.timer.write());
        out.number(self.sent);
        out.number(self.seen.highest);
        out.number(self.seen.gaps.len() as u64);
        for (first, last) in &self.seen.gaps {
            out.number(*first);
            out.number(*last);
        }
        out.number(self.since_keys.into());
        out.number(self.keys_from.is_some().into());
        out.number(self.keys_from.unwrap_or(0));
        out.number(self.outbox.len() as u64);
        for locked in &self.outbox {
            out.bytes(locked);
        }
        let bytes = save::lock(Kind::Chat, key, &out)?;
        Ok(Saved { bytes, mark: self.gone + self.outbox.len() as u64 })
    }

    /// Carries on from a save. Whatever was waiting to be sent still is.
    pub fn restore(saved: &[u8], key: &SaveKey) -> Result<Self, Error> {
        let bytes = save::open(Kind::Chat, key, saved)?;
        let mut from = In(&bytes);
        let chat = mls::Chat::read(&mut from)?;
        let pass = from.array()?;
        let words = words::read(from.text()?)?;
        let timer = Setting::read(&from.array()?)?;
        let sent = from.number()?;
        let mut seen = Seen { highest: from.number()?, gaps: Vec::new() };
        for _ in 0..from.number()? {
            seen.gaps.push((from.number()?, from.number()?));
        }
        let since_keys = from.number()?.try_into().or(Err(Error::Broken))?;
        let keys_from = (from.number()? == 1, from.number()?);
        let keys_from = keys_from.0.then_some(keys_from.1);
        let mut outbox = Vec::new();
        for _ in 0..from.number()? {
            outbox.push(from.bytes()?.to_vec());
        }
        from.end()?;
        let ready = outbox.len();
        Ok(Chat {
            chat,
            pass,
            words,
            timer,
            sent,
            seen,
            since_keys,
            keys_from,
            outbox,
            ready,
            gone: 0,
        })
    }

    /// Say that a save is safely on disk, with its `mark`. Boxes in it may now
    /// be sent.
    pub fn written(&mut self, mark: u64) {
        let covered = mark.saturating_sub(self.gone).min(self.outbox.len() as u64) as usize;
        self.ready = self.ready.max(covered);
    }

    /// Boxes to send, oldest first. Sending one again is always safe: it's the
    /// same box, and the relay and the other side ignore repeats. Anything
    /// that isn't saved yet is left out.
    pub fn unsent(&self) -> &[Vec<u8>] {
        &self.outbox[..self.ready]
    }

    /// Say that the relay has this box.
    pub fn delivered(&mut self, locked: &[u8]) {
        if let Some(at) = self.unsent().iter().position(|unsent| unsent == locked) {
            self.outbox.remove(at);
            self.ready -= 1;
            self.gone += 1;
        }
    }

    /// The mailbox on the relay.
    pub fn door(&self) -> Door {
        // The version comes first in the ID.
        self.chat.id().get(1..).and_then(|door| door.try_into().ok()).unwrap_or_default()
    }

    /// Shows the relay which side of the door this is. Only the relay gets it.
    pub fn pass(&self) -> PassKey {
        self.pass
    }

    /// Both people see the same six, in the same order, unless someone is
    /// sitting between them. They say nothing about who the other person is.
    /// They never change during a chat.
    pub fn words(&self) -> words::Words {
        self.words
    }

    /// The version this chat was started with.
    pub fn version(&self) -> u8 {
        self.chat.id().first().copied().unwrap_or(0)
    }

    /// How many of the other side's messages never arrived, as far as this
    /// side can tell. One that's lost shows once a later one is opened.
    pub fn missing(&self) -> u64 {
        self.seen.missing()
    }

    /// How long messages last once read, in seconds, if the chat has a timer.
    /// Opening a message can change this. Tell the user when it does.
    pub fn timer(&self) -> Option<u32> {
        self.timer.timer()
    }

    /// Sets the chat's timer, or turns it off. The other side learns of it
    /// with the next message. Messages already sent keep the one they had.
    pub fn set_timer(&mut self, timer: Option<u32>) -> Result<(), Error> {
        self.timer.set(timer)
    }

    /// Locks a message and puts it in the outbox. `now` is seconds since 1970.
    /// Returns its number. Next: `save`, `written`, then send what's `unsent`.
    pub fn lock(&mut self, text: &str, now: u64) -> Result<u64, Error> {
        if text.len() > MAX_TEXT {
            return Err(Error::TooLong);
        }
        if self.keys_are_due(now) {
            let change = self.chat.make_new_keys()?;
            self.seal(&inside::new_keys(&change))?;
            self.chat.use_new_keys()?;
            self.since_keys = 0;
            self.keys_from = Some(now);
        }
        let number = self.sent + 1;
        self.seal(&inside::text(number, now, self.timer, text))?;
        self.sent = number;
        self.since_keys = self.since_keys.saturating_add(1);
        Ok(number)
    }

    /// Opens one box from the other side. Each one opens once. Open the oldest
    /// first. A changed, repeated or early box does no harm to the chat.
    pub fn open(&mut self, locked: &[u8]) -> Result<Opened, Error> {
        let bytes = self.chat.open(unstamp(locked)?)?;
        match inside::read(inside::unpad(&bytes)?)? {
            inside::Inside::NewKeys(change) => {
                if self.my_turn() {
                    return Err(Error::Refused);
                }
                self.chat.take_new_keys(change)?;
                self.since_keys = 0;
                self.keys_from = None;
                Ok(Opened::NewKeys)
            }
            inside::Inside::Text { number, time, timer, text } => {
                if !self.seen.add(number) {
                    return Err(Error::Refused);
                }
                self.since_keys = self.since_keys.saturating_add(1);
                self.timer.hear(timer, !self.chat.is_owner());
                let timer = timer.timer();
                Ok(Opened::Text(Message { number, time, timer, text: text.into() }))
            }
        }
    }

    /// The two sides take turns changing keys, the owner first. So they can
    /// never both change at once, and the relay doesn't have to settle it.
    fn my_turn(&self) -> bool {
        (self.chat.period() % 2 == 1) == self.chat.is_owner()
    }

    fn keys_are_due(&mut self, now: u64) -> bool {
        let from = *self.keys_from.get_or_insert(now);
        self.my_turn() && (self.since_keys >= MESSAGES_PER_KEYS || now.saturating_sub(from) >= DAY)
    }

    fn seal(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let locked = seal(&mut self.chat, bytes, BOX - 1)?;
        self.outbox.push(stamp(locked));
        Ok(())
    }
}

// Never print what's inside.
impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Chat")
    }
}

/// Pads, then locks, so that the result is exactly `size` bytes.
pub(crate) fn seal(chat: &mut mls::Chat, bytes: &[u8], size: usize) -> Result<Vec<u8>, Error> {
    let room = size.checked_sub(mls::OVERHEAD).ok_or(Error::Failed)?;
    let locked = chat.lock(&inside::pad(bytes, room)?)?;
    if locked.len() != size {
        return Err(Error::Failed);
    }
    Ok(locked)
}

/// Which of the other side's numbers have arrived.
#[derive(Default)]
struct Seen {
    highest: u64,
    /// Numbers below `highest` that haven't: first and last of each run.
    gaps: Vec<(u64, u64)>,
}

impl Seen {
    /// False if the number can't be right or was here before.
    fn add(&mut self, number: u64) -> bool {
        if number > self.highest {
            if number > self.highest + 1 {
                self.gaps.push((self.highest + 1, number - 1));
            }
            self.highest = number;
            return true;
        }
        let Some(at) = self.gaps.iter().position(|(a, b)| (*a..=*b).contains(&number)) else {
            return false;
        };
        let (first, last) = self.gaps.remove(at);
        for gap in [(first, number - 1), (number + 1, last)] {
            if gap.0 <= gap.1 {
                self.gaps.push(gap);
            }
        }
        true
    }

    fn missing(&self) -> u64 {
        self.gaps.iter().map(|(first, last)| last - first + 1).sum()
    }
}

#[cfg(test)]
impl Chat {
    /// Takes boxes straight out, without saving.
    pub fn send(&mut self, text: &str, now: u64) -> Result<Vec<Vec<u8>>, Error> {
        self.lock(text, now)?;
        Ok(self.take_all())
    }

    pub fn take_all(&mut self) -> Vec<Vec<u8>> {
        self.ready = 0;
        std::mem::take(&mut self.outbox)
    }

    pub fn take(&mut self, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        self.seal(bytes)?;
        self.outbox.pop().ok_or(Error::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::pair, MAX_TIMER, MIN_TIMER};

    /// A message that claims any timer at all.
    fn with_timer(seconds: u32) -> Vec<u8> {
        let mut bytes = inside::text(1, 0, Setting::default(), "hi");
        bytes[17..21].copy_from_slice(&seconds.to_be_bytes());
        bytes[21..25].copy_from_slice(&9u32.to_be_bytes());
        bytes
    }

    #[test]
    fn a_changed_app_cannot_take_the_timer_away_from_the_owner() {
        let (mut owner, mut guest) = pair();
        // The guest claims to have changed it as often as can be counted.
        let mut bytes = with_timer(MAX_TIMER);
        bytes[21..25].copy_from_slice(&u32::MAX.to_be_bytes());
        let locked = guest.take(&bytes).unwrap();
        owner.open(&locked).unwrap();
        guest.sent = 1;
        owner.set_timer(Some(MIN_TIMER)).unwrap();
        guest.timer = Setting::read(bytes[17..25].try_into().unwrap()).unwrap();
        owner.open(&guest.send("hi", 0).unwrap()[0]).unwrap();
        assert_eq!(owner.timer(), Some(MIN_TIMER));
        guest.open(&owner.send("hi", 0).unwrap()[0]).unwrap();
        assert_eq!(guest.timer(), Some(MIN_TIMER));
    }

    #[test]
    fn numbers_are_tracked_in_any_order() {
        let mut seen = Seen::default();
        assert!(!seen.add(0));
        for (number, missing) in [(1, 0), (10, 8), (5, 7), (2, 6), (9, 5), (11, 5), (4, 4), (3, 3)] {
            assert!(seen.add(number));
            assert!(!seen.add(number));
            assert_eq!(seen.missing(), missing, "after {number}");
        }
        for number in 6..=8 {
            assert!(seen.add(number));
        }
        assert_eq!((seen.missing(), seen.gaps.len()), (0, 0));
        // A lying sender can't make this crash or eat memory.
        assert!(seen.add(u64::MAX));
        assert!(!seen.add(u64::MAX));
        assert_eq!(seen.gaps.len(), 1);
    }

    #[test]
    fn a_changed_app_cannot_break_the_rules() {
        let (mut owner, mut guest) = pair();
        // Properly locked, with the wrong things inside.
        let mut bad = vec![
            inside::text(0, 0, Setting::default(), "number zero"),
            inside::text(1, 0, Setting::default(), &"z".repeat(MAX_TEXT + 1)),
            inside::text(1, 0, Setting::default(), "hi")[..10].to_vec(),
            [&inside::text(1, 0, Setting::default(), "")[..], &[0xff]].concat(),
            inside::text(1, 0, Setting::default(), "")[..24].to_vec(),
            // Timers the other side's own app would have refused.
            with_timer(1),
            with_timer(MIN_TIMER - 1),
            with_timer(MAX_TIMER + 1),
            with_timer(u32::MAX),
            inside::new_keys(b"junk"),
            vec![],
            vec![99, 1, 2, 3],
        ];
        // Changing keys out of turn.
        bad.push(inside::new_keys(&guest.chat.make_new_keys().unwrap()));
        for (i, bytes) in bad.iter().enumerate() {
            let locked = guest.take(bytes).unwrap();
            assert_eq!(owner.open(&locked).err(), Some(Error::Refused), "case {i}");
        }
        // Padding that isn't empty.
        let mut bytes = inside::pad(&inside::text(1, 0, Setting::default(), "hi"), BOX - 1 - mls::OVERHEAD).unwrap();
        *bytes.last_mut().unwrap() = 1;
        let locked = stamp(guest.chat.lock(&bytes).unwrap());
        assert_eq!(owner.open(&locked).err(), Some(Error::Refused));
        // The chat still works, and nothing was counted.
        assert!(owner.open(&guest.send("hi", 0).unwrap()[0]).is_ok());
        assert_eq!((owner.missing(), owner.timer()), (0, None));
    }

    #[test]
    fn a_bare_key_change_is_refused() {
        // The library would take one. We only take them locked inside a box.
        let (mut owner, mut guest) = pair();
        let bare = owner.chat.make_new_keys().unwrap();
        assert_eq!(guest.open(&stamp(bare.clone())).err(), Some(Error::Refused));
        // And refusing it does no harm to the real one.
        let locked = owner.take(&inside::new_keys(&bare)).unwrap();
        assert_eq!(guest.open(&locked), Ok(Opened::NewKeys));
    }

    #[test]
    fn nobody_can_be_added_to_a_chat() {
        let (mut owner, mut guest) = pair();
        let change = owner.chat.add_someone().unwrap();
        let locked = owner.take(&inside::new_keys(&change)).unwrap();
        assert_eq!(guest.open(&locked).err(), Some(Error::Refused));
        assert_eq!(guest.chat.people(), 2);
    }

    #[test]
    fn both_sides_really_get_new_keys() {
        let (mut owner, mut guest) = pair();
        for turn in 1..=6 {
            assert_eq!((owner.chat.period(), guest.chat.period()), (turn, turn));
            let (from, to) = if turn % 2 == 1 { (&mut owner, &mut guest) } else { (&mut guest, &mut owner) };
            let before = from.chat.lock_keys();
            from.since_keys = MESSAGES_PER_KEYS;
            for locked in from.send("hi", 0).unwrap() {
                to.open(&locked).unwrap();
            }
            assert_ne!(from.chat.lock_keys(), before);
            assert_eq!(from.chat.lock_keys(), to.chat.lock_keys());
        }
    }
}
