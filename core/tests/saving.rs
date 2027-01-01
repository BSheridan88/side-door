//! Saving: a chat survives closing the app, nothing goes out before its keys
//! are saved, and a retry sends the very same box.
mod common;

use std::collections::VecDeque;

use common::*;
use side_door_core::{new_save_key, Chat, Error, Invite, Knock, Link, Opened, SaveKey, Waiting};

const KEY: SaveKey = [7; 32];
const HOUR: u32 = 60 * 60;

fn link(owner: &Invite) -> Link {
    Link::read(&owner.link("https://example.test").unwrap()).unwrap()
}

fn pair() -> (Chat, Chat) {
    let mut owner = Invite::new().unwrap();
    let (mut guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let (owner, answer) = owner.open(&knock).unwrap().let_in().unwrap();
    (owner, guest.open(&answer).unwrap())
}

/// Closes the app and opens it again.
fn restart(chat: &mut Chat) {
    let saved = chat.save(&KEY).unwrap();
    *chat = Chat::restore(&saved.bytes, &KEY).unwrap();
}

fn text(opened: Result<Opened, Error>) -> String {
    match opened.unwrap() {
        Opened::Text(message) => message.text,
        other => panic!("not a message: {other:?}"),
    }
}

#[test]
fn every_stage_survives_a_restart() {
    let owner = Invite::new().unwrap();
    let address = owner.link("https://example.test").unwrap();
    let mut owner = Invite::restore(&owner.save(&KEY).unwrap(), &KEY).unwrap();
    assert_eq!(owner.link("https://example.test").unwrap(), address);

    let (guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let mut guest = Waiting::restore(&guest.save(&KEY).unwrap(), &KEY).unwrap();
    assert_eq!(guest.knock(), knock);

    let door = owner.door();
    let opened = owner.open(&knock).unwrap();
    let opened = Knock::restore(&opened.save(&KEY).unwrap(), &KEY).unwrap();
    assert_eq!((opened.name(), opened.text()), ("Sam", "hello"));

    let (mut owner, answer) = opened.let_in().unwrap();
    restart(&mut owner);
    let mut guest = guest.open(&answer).unwrap();
    restart(&mut guest);
    assert_eq!((owner.door(), guest.door()), (door, door));
    assert_eq!(owner.words(), guest.words());
    assert_eq!(text(guest.open(&owner.send("hi", 0).unwrap()[0])), "hi");
}

#[test]
fn a_chat_remembers_everything() {
    let (mut owner, mut guest) = pair();
    guest.set_timer(Some(HOUR)).unwrap();
    let boxes: Vec<_> = (0..5).map(|n| guest.send(&format!("{n}"), 0).unwrap().remove(0)).collect();
    text(owner.open(&boxes[0]));
    text(owner.open(&boxes[4]));
    let words = owner.words();
    restart(&mut owner);
    assert_eq!((owner.words(), owner.missing(), owner.timer()), (words, 3, Some(HOUR)));
    // Repeats are still refused, and late ones still open.
    assert_eq!(owner.open(&boxes[0]).err(), Some(Error::Refused));
    assert_eq!(text(owner.open(&boxes[2])), "2");
    assert_eq!(owner.missing(), 2);
}

#[test]
fn nothing_goes_out_before_it_is_saved() {
    let (mut owner, _) = pair();
    owner.lock("one", 0).unwrap();
    assert!(owner.unsent().is_empty());
    let first = owner.save(&KEY).unwrap();
    assert!(owner.unsent().is_empty(), "the save isn't on disk yet");

    // Another message is locked while the first save is still being written.
    owner.lock("two", 0).unwrap();
    let second = owner.save(&KEY).unwrap();
    owner.written(first.mark);
    assert_eq!(owner.unsent().len(), 1);
    owner.written(second.mark);
    assert_eq!(owner.unsent().len(), 2);
    // An older save finishing late changes nothing.
    owner.written(first.mark);
    assert_eq!(owner.unsent().len(), 2);
}

#[test]
fn letting_someone_in_waits_for_the_save_too() {
    let mut owner = Invite::new().unwrap();
    let (_, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let mut chat = owner.open(&knock).unwrap().approve().unwrap();
    assert!(chat.unsent().is_empty());
    let saved = chat.save(&KEY).unwrap();
    chat.written(saved.mark);
    assert_eq!(chat.unsent().len(), 1);
}

#[test]
fn a_retry_sends_the_same_box() {
    let (mut owner, mut guest) = pair();
    owner.lock("one", 0).unwrap();
    owner.lock("two", 0).unwrap();
    let saved = owner.save(&KEY).unwrap();
    owner.written(saved.mark);
    let boxes = owner.unsent().to_vec();
    assert_eq!(owner.unsent(), boxes);

    let mut owner = Chat::restore(&saved.bytes, &KEY).unwrap();
    assert_eq!(owner.unsent(), boxes);
    owner.delivered(&boxes[0]);
    owner.delivered(&boxes[0]);
    owner.delivered(b"never sent");
    assert_eq!(owner.unsent(), &boxes[1..]);
    restart(&mut owner);
    assert_eq!(owner.unsent(), &boxes[1..]);
    assert_eq!(text(guest.open(&boxes[0])), "one");
    assert_eq!(text(guest.open(&boxes[1])), "two");
}

/// A device: what's in memory, and what's on its disk.
struct Phone {
    chat: Chat,
    disk: Vec<u8>,
}

impl Phone {
    fn new(chat: Chat) -> Self {
        let disk = chat.save(&KEY).unwrap().bytes;
        Phone { chat, disk }
    }

    /// The power goes. Only the disk is left.
    fn crash(&mut self) {
        self.chat = Chat::restore(&self.disk, &KEY).unwrap();
    }
}

#[test]
fn a_crash_at_any_moment_loses_and_repeats_nothing() {
    // 0 is no crash at all.
    for crash_at in 0..=7 {
        let (owner, guest) = pair();
        let mut phones = [Phone::new(owner), Phone::new(guest)];
        // The relay ignores a box it already has.
        let mut ever_sent: Vec<Vec<u8>> = Vec::new();
        let mut heard = Vec::new();
        let mut new_keys = 0;
        let said: Vec<String> = (0..60).map(|n| format!("message {n}")).collect();

        for (n, said) in said.iter().enumerate() {
            let sender = (n / 3) % 2;
            let mut relay = VecDeque::new();

            // Sending. Try again until it's on the disk, as a person would.
            let phone = &mut phones[sender];
            let mut crashed = false;
            loop {
                phone.chat.lock(said, n as u64).unwrap();
                if crash_at == 1 && !crashed {
                    phone.crash();
                    crashed = true;
                    continue;
                }
                let saved = phone.chat.save(&KEY).unwrap();
                if crash_at == 2 && !crashed {
                    phone.crash();
                    crashed = true;
                    continue;
                }
                phone.disk = saved.bytes;
                if crash_at == 3 {
                    phone.crash();
                }
                phone.chat.written(saved.mark);
                break;
            }
            for round in 0..2 {
                for locked in phone.chat.unsent().to_vec() {
                    if !ever_sent.contains(&locked) {
                        ever_sent.push(locked.clone());
                        relay.push_back(locked.clone());
                    }
                    if crash_at == 4 && round == 0 {
                        // Sent, but the relay's "got it" never arrived.
                        continue;
                    }
                    phone.chat.delivered(&locked);
                    if crash_at == 5 && round == 0 {
                        phone.crash();
                    }
                }
                if crash_at == 4 && round == 0 {
                    phone.crash();
                }
            }
            phone.disk = phone.chat.save(&KEY).unwrap().bytes;

            // Receiving. The relay keeps a box until it's confirmed.
            let phone = &mut phones[1 - sender];
            let mut crashes = 0;
            while let Some(locked) = relay.front() {
                let opened = phone.chat.open(locked);
                if crash_at == 6 && crashes == 0 {
                    phone.crash();
                    crashes += 1;
                    continue;
                }
                match opened {
                    Ok(Opened::Text(message)) => heard.push(message.text),
                    Ok(_) => new_keys += 1,
                    // Saved last time, but not confirmed.
                    Err(Error::Refused) if crash_at == 7 && crashes % 2 == 1 => {}
                    Err(other) => panic!("crash {crash_at}, message {n}: {other}"),
                }
                phone.disk = phone.chat.save(&KEY).unwrap().bytes;
                if crash_at == 7 {
                    phone.crash();
                    crashes += 1;
                    if crashes % 2 == 1 {
                        continue;
                    }
                }
                relay.pop_front();
                crashes = 0;
            }
        }
        assert_eq!(heard, said, "crash {crash_at}");
        assert!(new_keys >= 2, "crash {crash_at}: only {new_keys} key changes");
        assert_eq!((phones[0].chat.missing(), phones[1].chat.missing()), (0, 0));
        // Never two different boxes for one message.
        assert_eq!(ever_sent.len(), said.len() + new_keys, "crash {crash_at}");
    }
}

#[test]
fn saving_twice_looks_different_each_time() {
    let (owner, _) = pair();
    let (a, b) = (owner.save(&KEY).unwrap().bytes, owner.save(&KEY).unwrap().bytes);
    // All but the version byte. Two random bytes match now and then.
    let same = a.iter().zip(&b).skip(1).filter(|(a, b)| a == b).count();
    assert!(same < a.len() / 50, "{same} of {}", a.len());
}

#[test]
fn a_save_gives_nothing_away() {
    let mut owner = Invite::new().unwrap();
    let (guest, knock) = link(&owner).knock(owner.keys(), "PINEAPPLE", "PINEAPPLE").unwrap();
    let (door, keys) = (owner.door(), owner.keys()[200..232].to_vec());
    let invite = owner.save(&KEY).unwrap();
    let opened = owner.open(&knock).unwrap();
    let knocked = opened.save(&KEY).unwrap();
    let mut chat = opened.approve().unwrap();
    chat.lock("PINEAPPLE", 0).unwrap();
    for saved in [invite, guest.save(&KEY).unwrap(), knocked, chat.save(&KEY).unwrap().bytes] {
        for secret in [&b"PINEAPPLE"[..], &door, &keys, &knock[100..132]] {
            assert!(!saved.windows(secret.len()).any(|w| w == secret));
        }
    }
}

#[test]
fn a_changed_save_or_the_wrong_key_is_refused() {
    let (owner, _) = pair();
    let saved = owner.save(&KEY).unwrap().bytes;
    assert_eq!(Chat::restore(&saved, &[8; 32]).err(), Some(Error::Refused));
    for i in (1..saved.len()).step_by(101).chain(1..64) {
        let mut bad = saved.clone();
        bad[i] ^= 1;
        assert_eq!(Chat::restore(&bad, &KEY).err(), Some(Error::Refused), "byte {i}");
    }
    let mut newer = saved.clone();
    newer[0] += 1;
    assert_eq!(Chat::restore(&newer, &KEY).err(), Some(Error::WrongVersion));
    for cut in [0, 1, 20, 33, 40, saved.len() - 1] {
        assert!(Chat::restore(&saved[..cut], &KEY).is_err(), "cut at {cut}");
    }
    assert!(Chat::restore(&saved, &KEY).is_ok());
}

#[test]
fn one_kind_of_save_is_not_taken_for_another() {
    let owner = Invite::new().unwrap();
    let invite = owner.save(&KEY).unwrap();
    assert_eq!(Chat::restore(&invite, &KEY).err(), Some(Error::Refused));
    assert_eq!(Knock::restore(&invite, &KEY).err(), Some(Error::Refused));
    assert_eq!(Waiting::restore(&invite, &KEY).err(), Some(Error::Refused));
    let chat = pair().0.save(&KEY).unwrap().bytes;
    assert_eq!(Invite::restore(&chat, &KEY).err(), Some(Error::Refused));
}

#[test]
fn a_used_link_or_finished_wait_cannot_be_saved() {
    let mut owner = Invite::new().unwrap();
    let (mut guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let (_, answer) = owner.open(&knock).unwrap().let_in().unwrap();
    guest.open(&answer).unwrap();
    assert_eq!(owner.save(&KEY).err(), Some(Error::Refused));
    assert_eq!(guest.save(&KEY).err(), Some(Error::Refused));
}

#[test]
fn save_keys_are_random() {
    assert_ne!(new_save_key().unwrap(), new_save_key().unwrap());
}
