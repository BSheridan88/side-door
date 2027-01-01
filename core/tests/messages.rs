//! Messages: numbers, times, one size for everything, and changing keys.
mod common;

use common::*;
use side_door_core::{
    Chat, Error, Invite, Link, Message, Opened, BOX, DAY, MAX_FIRST, MAX_NAME, MAX_TEXT,
    MESSAGES_PER_KEYS,
};

const NOW: u64 = 1_800_000_000;

fn pair() -> (Chat, Chat) {
    let mut owner = Invite::new().unwrap();
    let link = Link::read(&owner.link("https://example.test").unwrap()).unwrap();
    let (mut guest, knock) = link.knock(owner.keys(), "Sam", "hello").unwrap();
    let (owner, answer) = owner.open(&knock).unwrap().let_in().unwrap();
    (owner, guest.open(&answer).unwrap())
}

fn one(chat: &mut Chat, text: &str) -> Vec<u8> {
    let mut boxes = chat.send(text, NOW).unwrap();
    assert_eq!(boxes.len(), 1);
    boxes.remove(0)
}

fn message(opened: Result<Opened, Error>) -> Message {
    match opened.unwrap() {
        Opened::Text(message) => message,
        other => panic!("not a message: {other:?}"),
    }
}

/// Sends until the sender changes keys. Returns the key change, then the message.
fn until_new_keys(from: &mut Chat, to: &mut Chat) -> (Vec<u8>, Vec<u8>) {
    for _ in 0..=MESSAGES_PER_KEYS {
        let mut boxes = from.send("x", NOW).unwrap();
        if boxes.len() == 2 {
            return (boxes.remove(0), boxes.remove(0));
        }
        message(to.open(&boxes[0]));
    }
    panic!("keys never changed");
}

#[test]
fn messages_carry_a_number_a_time_and_text() {
    let (mut owner, mut guest) = pair();
    for n in 1..=5u64 {
        let boxes = guest.send(&format!("number {n} 🚪"), NOW + n).unwrap();
        let got = message(owner.open(&boxes[0]));
        assert_eq!((got.number, got.time, got.text), (n, NOW + n, format!("number {n} 🚪")));
    }
    // Each side counts its own.
    assert_eq!(message(guest.open(&one(&mut owner, "hi"))).number, 1);
}

#[test]
fn everything_sent_is_one_size() {
    for (name, first) in [("S".into(), String::new()), ("n".repeat(MAX_NAME), "t".repeat(MAX_FIRST))] {
        let mut owner = Invite::new().unwrap();
        let link = Link::read(&owner.link("https://example.test").unwrap()).unwrap();
        let (mut guest, knock) = link.knock(owner.keys(), &name, &first).unwrap();
        let (mut owner, answer) = owner.open(&knock).unwrap().let_in().unwrap();
        let mut guest = guest.open(&answer).unwrap();
        let mut sizes = vec![knock.len(), answer.len()];
        for length in [0, 1, 63, 64, 300, MAX_TEXT - 1, MAX_TEXT] {
            let text = "z".repeat(length);
            for owner_sends in [true, false] {
                let (from, to) = if owner_sends { (&mut owner, &mut guest) } else { (&mut guest, &mut owner) };
                let locked = one(from, &text);
                sizes.push(locked.len());
                assert_eq!(message(to.open(&locked)).text, text);
            }
        }
        let (keys, after) = until_new_keys(&mut owner, &mut guest);
        sizes.extend([keys.len(), after.len()]);
        guest.open(&keys).unwrap();
        guest.open(&after).unwrap();
        let (keys, after) = until_new_keys(&mut guest, &mut owner);
        sizes.extend([keys.len(), after.len()]);
        assert!(sizes.iter().all(|size| *size == BOX), "{sizes:?}");
    }
    assert_eq!(BOX, 8192);
}

#[test]
fn long_messages_are_refused_before_sending() {
    let (mut owner, mut guest) = pair();
    assert_eq!(guest.send(&"z".repeat(MAX_TEXT + 1), NOW).err(), Some(Error::TooLong));
    // It didn't use up a number.
    assert_eq!(message(owner.open(&one(&mut guest, "hi"))).number, 1);
}

#[test]
fn a_missing_message_shows() {
    let (mut owner, mut guest) = pair();
    let boxes: Vec<_> = (1..=10).map(|n| one(&mut guest, &format!("{n}"))).collect();
    assert_eq!(owner.missing(), 0);
    for (i, locked) in boxes.iter().enumerate() {
        if i != 4 {
            message(owner.open(locked));
        }
        assert_eq!(owner.missing(), (i > 4) as u64);
    }
    // It turns up late after all.
    assert_eq!(message(owner.open(&boxes[4])).number, 5);
    assert_eq!(owner.missing(), 0);
    assert_eq!(owner.open(&boxes[4]).err(), Some(Error::Refused));
}

#[test]
fn a_long_gap_is_counted() {
    let (mut owner, mut guest) = pair();
    let boxes: Vec<_> = (0..200).map(|_| one(&mut guest, "x")).collect();
    message(owner.open(&boxes[0]));
    message(owner.open(&boxes[199]));
    assert_eq!(owner.missing(), 198);
    message(owner.open(&boxes[198]));
    assert_eq!(owner.missing(), 197);
}

#[test]
fn a_thousand_messages_each_way_some_out_of_order() {
    let (mut owner, mut guest) = pair();
    let (mut heard, mut new_keys) = (0, 0);
    for round in 0..100 {
        let (from, to) = if round % 2 == 0 { (&mut guest, &mut owner) } else { (&mut owner, &mut guest) };
        for _ in 0..2 {
            let mut boxes: Vec<_> =
                (0..10).flat_map(|n| from.send(&format!("{round} {n}"), NOW).unwrap()).collect();
            boxes.reverse();
            // Anything waiting on a key change is tried again once it's here.
            while !boxes.is_empty() {
                let before = boxes.len();
                boxes.retain(|locked| match to.open(locked) {
                    Ok(Opened::Text(_)) => { heard += 1; false }
                    Ok(_) => { new_keys += 1; false }
                    Err(Error::KeysMissing) => true,
                    Err(other) => panic!("{other}"),
                });
                assert!(boxes.len() < before, "stuck");
            }
        }
        assert_eq!(to.missing(), 0);
    }
    assert_eq!(heard, 2000);
    assert!(new_keys >= 40, "only {new_keys} key changes");
}

#[test]
fn keys_change_after_enough_messages_and_sides_take_turns() {
    let (mut owner, mut guest) = pair();
    // The owner goes first, so the guest never changes keys here.
    for _ in 0..MESSAGES_PER_KEYS * 3 {
        message(owner.open(&one(&mut guest, "x")));
    }
    let boxes = owner.send("x", NOW).unwrap();
    assert_eq!(boxes.len(), 2);
    assert_eq!(guest.open(&boxes[0]).unwrap(), Opened::NewKeys);
    message(guest.open(&boxes[1]));
    // Now it's the guest's turn, and the owner waits.
    for _ in 0..MESSAGES_PER_KEYS * 3 {
        message(guest.open(&one(&mut owner, "x")));
    }
    assert_eq!(guest.send("x", NOW).unwrap().len(), 2);
}

#[test]
fn keys_change_after_a_day() {
    let (mut owner, mut guest) = pair();
    let first = owner.send("x", NOW).unwrap();
    message(guest.open(&first[0]));
    assert_eq!(owner.send("x", NOW + DAY - 1).unwrap().len(), 1);
    assert_eq!(owner.send("x", NOW + DAY).unwrap().len(), 2);
    // A clock that jumps back doesn't break anything.
    assert_eq!(owner.send("x", 0).unwrap().len(), 1);
}

#[test]
fn a_missing_key_change_has_its_own_error_and_can_still_arrive() {
    let (mut owner, mut guest) = pair();
    let (keys, after) = until_new_keys(&mut owner, &mut guest);
    for _ in 0..3 {
        assert_eq!(guest.open(&after).err(), Some(Error::KeysMissing));
    }
    // The other direction keeps working meanwhile.
    message(owner.open(&one(&mut guest, "still here")));
    assert_eq!(guest.open(&keys).unwrap(), Opened::NewKeys);
    message(guest.open(&after));
    assert_eq!(guest.open(&keys).err(), Some(Error::Refused));
}

#[test]
fn messages_on_their_way_survive_a_key_change() {
    let (mut owner, mut guest) = pair();
    let on_its_way = one(&mut guest, "sent before");
    let early = one(&mut owner, "also before");
    let (keys, after) = until_new_keys(&mut owner, &mut guest);
    assert_eq!(message(owner.open(&on_its_way)).text, "sent before");
    guest.open(&keys).unwrap();
    message(guest.open(&after));
    assert_eq!(message(guest.open(&early)).text, "also before");
}

#[test]
fn nothing_sent_shows_what_kind_it_is() {
    // Past the chat's ID, the relay may only see the key count and the
    // library's own label, and that label must always be the same.
    let (mut owner, mut guest) = pair();
    let plain = one(&mut owner, "hi");
    message(guest.open(&plain));
    let (keys, _) = until_new_keys(&mut owner, &mut guest);
    // Version, library header (4), ID with its length (18), key count (8), label (1).
    assert_eq!(plain[..32], keys[..32]);
}

#[test]
fn messages_never_print_their_text() {
    let (mut owner, mut guest) = pair();
    let got = owner.open(&one(&mut guest, "PINEAPPLE")).unwrap();
    assert!(!format!("{got:?}").contains("PINEAPPLE"));
}
