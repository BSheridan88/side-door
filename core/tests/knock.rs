//! Knocking, and being let in.
mod common;

use common::*;
use side_door_core::{Chat, Error, Invite, Knock, Link, Opened, Waiting, MAX_FIRST, MAX_NAME};

fn link(owner: &Invite) -> Link {
    Link::read(&owner.link("https://example.test").unwrap()).unwrap()
}

fn knocked(name: &str, text: &str) -> (Knock, Waiting) {
    let mut owner = Invite::new().unwrap();
    let (guest, knock) = link(&owner).knock(owner.keys(), name, text).unwrap();
    (owner.open(&knock).unwrap(), guest)
}

fn let_in() -> (Chat, Chat) {
    let (knock, mut guest) = knocked("Sam", "hello");
    let (owner, answer) = knock.let_in().unwrap();
    (owner, guest.open(&answer).unwrap())
}

#[test]
fn the_owner_sees_the_name_and_first_message() {
    let (knock, _) = knocked("Sam 🚪 Ó Súilleabháin", "It's me.\nFrom the market.");
    assert_eq!(knock.name(), "Sam 🚪 Ó Súilleabháin");
    assert_eq!(knock.text(), "It's me.\nFrom the market.");
    assert_eq!(knocked("Sam", "").0.text(), "");
}

#[test]
fn approving_opens_the_chat_for_both() {
    let (mut owner, mut guest) = let_in();
    for said in ["thanks", "welcome"] {
        let (from, to) = if said == "thanks" { (&mut guest, &mut owner) } else { (&mut owner, &mut guest) };
        let boxes = from.send(said, 0).unwrap();
        let Opened::Text(heard) = to.open(&boxes[0]).unwrap() else { panic!("not a message") };
        assert_eq!(heard.text, said);
    }
}

#[test]
fn the_name_and_message_are_locked() {
    let owner = Invite::new().unwrap();
    let (_, knock) = link(&owner).knock(owner.keys(), "PINEAPPLE", "PINEAPPLE-4417").unwrap();
    assert!(!knock.windows(9).any(|w| w == b"PINEAPPLE"));
}

#[test]
fn a_bad_answer_keeps_the_guest_waiting() {
    let (knock, mut guest) = knocked("Sam", "hello");
    let (_, other) = knocked("Sam", "hello").0.let_in().unwrap();
    let (mut owner, answer) = knock.let_in().unwrap();
    for i in 1..answer.len() {
        let mut bad = answer.clone();
        bad[i] ^= 1;
        assert!(guest.open(&bad).is_err(), "changed byte {i} was accepted");
    }
    assert!(guest.open(&[]).is_err());
    assert!(guest.open(&answer[..50]).is_err());
    // Another door's answer doesn't let anyone in here.
    assert_eq!(guest.open(&other).err(), Some(Error::Refused));
    // An ordinary message isn't a yes.
    let message = owner.send("hi", 0).unwrap();
    assert_eq!(guest.open(&message[0]).err(), Some(Error::Refused));
    assert!(guest.open(&answer).is_ok());
}

#[test]
fn an_answer_works_once() {
    let (knock, mut guest) = knocked("Sam", "hello");
    let (_, answer) = knock.let_in().unwrap();
    let mut chat = guest.open(&answer).unwrap();
    assert_eq!(guest.open(&answer).err(), Some(Error::Refused));
    assert_eq!(chat.open(&answer).err(), Some(Error::Refused));
}

#[test]
fn a_knock_cannot_be_used_as_a_message_or_an_answer() {
    let mut owner = Invite::new().unwrap();
    let (mut guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    assert!(guest.open(&knock).is_err());
    let (mut chat, _) = owner.open(&knock).unwrap().let_in().unwrap();
    assert!(chat.open(&knock).is_err());
}

#[test]
fn declining_uses_up_the_link() {
    let mut owner = Invite::new().unwrap();
    let (_, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    drop(owner.open(&knock).unwrap());
    assert_eq!(owner.open(&knock).err(), Some(Error::Refused));
}

#[test]
fn two_halves_of_different_knocks_are_refused() {
    // Both are for the same link, so only the pairing is wrong.
    let mut owner = Invite::new().unwrap();
    let (_, a) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let (_, b) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    assert_eq!(a.len(), b.len());
    let mut tried = 0;
    for at in (1..a.len()).step_by(97) {
        let mixed = [&a[..at], &b[at..]].concat();
        // The fixed first bytes are the same in both, so this is just `b`.
        if mixed == b {
            continue;
        }
        assert!(owner.open(&mixed).is_err(), "joined at {at}");
        tried += 1;
    }
    assert!(tried > 50, "only {tried} joins were real mixes");
    assert!(owner.open(&a).is_ok());
}

#[test]
fn names_and_messages_have_limits() {
    let owner = Invite::new().unwrap();
    let knock = |name: &str, text: &str| link(&owner).knock(owner.keys(), name, text).err();
    assert_eq!(knock(&"n".repeat(MAX_NAME), &"t".repeat(MAX_FIRST)), None);
    assert_eq!(knock(&"n".repeat(MAX_NAME + 1), "hi"), Some(Error::TooLong));
    assert_eq!(knock("Sam", &"t".repeat(MAX_FIRST + 1)), Some(Error::TooLong));
    // Counted in bytes, so nothing is cut in half.
    assert_eq!(knock(&"é".repeat(MAX_NAME / 2 + 1), "hi"), Some(Error::TooLong));
}

#[test]
fn names_that_could_fool_someone_are_refused() {
    let owner = Invite::new().unwrap();
    let knock = |name: &str| link(&owner).knock(owner.keys(), name, "hi").err();
    // Empty, or able to start a new line or flip the order of letters.
    for bad in ["", "   ", "a\nb", "a\0", "\u{1b}[31m", "a\u{202e}b", "a\u{2066}b", "a\u{2028}b", "\u{200b}"] {
        assert_eq!(knock(bad), Some(Error::BadName), "{bad:?}");
    }
    // Real names that must work, and code that is only ever shown as text.
    for good in ["Zoë", "李小龍", "نور", "O'Brien", "👩‍👧", "<script>alert(1)</script>"] {
        assert_eq!(knock(good), None, "{good:?}");
    }
}

#[test]
fn knocks_never_print_whats_inside() {
    let (knock, guest) = knocked("Sam", "secret");
    assert_eq!(format!("{knock:?} {guest:?}"), "Knock Waiting");
}
