//! Pass keys: what each side shows the relay to prove a door is theirs.
mod common;

use common::*;
use side_door_core::{Chat, Invite, Knock, Link, PassKey, SaveKey, Waiting};

const KEY: SaveKey = [7; 32];
const SITE: &str = "https://example.test";

fn link(owner: &Invite) -> Link {
    Link::read(&owner.link(SITE).unwrap()).unwrap()
}

fn has(bytes: &[u8], pass: &PassKey) -> bool {
    // Half of one is already too much.
    bytes.windows(16).any(|window| window == &pass[..16] || window == &pass[16..])
}

#[test]
fn every_pass_key_is_new() {
    let mut all: Vec<PassKey> = Vec::new();
    for _ in 0..5 {
        let owner = Invite::new().unwrap();
        all.push(owner.pass());
        // Two people trying the same link don't share one either.
        for _ in 0..2 {
            all.push(link(&owner).knock(owner.keys(), "Sam", "hi").unwrap().0.pass());
        }
    }
    for (i, pass) in all.iter().enumerate() {
        assert!(!all[..i].contains(pass));
        // Random bytes don't repeat this much.
        assert!((0..=255).all(|byte| pass.iter().filter(|b| **b == byte).count() < 8));
    }
}

#[test]
fn a_pass_key_lasts_from_the_first_moment_to_the_last() {
    let owner = Invite::new().unwrap();
    let (door, owners) = (owner.door(), owner.pass());
    let mut owner = Invite::restore(&owner.save(&KEY).unwrap(), &KEY).unwrap();
    assert_eq!((owner.door(), owner.pass()), (door, owners));

    let (guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hi").unwrap();
    let guests = guest.pass();
    let mut guest = Waiting::restore(&guest.save(&KEY).unwrap(), &KEY).unwrap();
    assert_eq!((guest.door(), guest.pass()), (door, guests));

    // Junk at the door or a bad answer changes nothing.
    assert!(owner.open(b"junk").is_err());
    assert!(guest.open(b"junk").is_err());
    assert_eq!((owner.pass(), guest.pass()), (owners, guests));

    let opened = owner.open(&knock).unwrap();
    assert_eq!((opened.door(), opened.pass()), (door, owners));
    let opened = Knock::restore(&opened.save(&KEY).unwrap(), &KEY).unwrap();
    assert_eq!((opened.door(), opened.pass()), (door, owners));
    // The link is used up, but it can still be shut off.
    assert_eq!((owner.door(), owner.pass()), (door, owners));

    let (mut owner, answer) = opened.let_in().unwrap();
    let mut guest = guest.open(&answer).unwrap();
    // Long enough for both sides to change the chat's keys.
    for now in 0..60 {
        for locked in owner.send("hi", now).unwrap() {
            guest.open(&locked).unwrap();
        }
        for locked in guest.send("hi", now).unwrap() {
            owner.open(&locked).unwrap();
        }
    }
    for (chat, pass) in [(owner, owners), (guest, guests)] {
        assert_eq!(chat.pass(), pass);
        let chat = Chat::restore(&chat.save(&KEY).unwrap().bytes, &KEY).unwrap();
        assert_eq!((chat.door(), chat.pass()), (door, pass));
    }
}

#[test]
fn a_pass_key_is_never_in_anything_that_leaves() {
    let mut owner = Invite::new().unwrap();
    let address = owner.link(SITE).unwrap();
    let (mut guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hi").unwrap();
    let passes = [owner.pass(), guest.pass()];
    let mut seen = vec![owner.keys().to_vec(), knock.clone()];
    seen.push(owner.save(&KEY).unwrap());
    seen.push(guest.save(&KEY).unwrap());
    let opened = owner.open(&knock).unwrap();
    seen.push(opened.save(&KEY).unwrap());
    let (mut owner, answer) = opened.let_in().unwrap();
    let mut guest = guest.open(&answer).unwrap();
    seen.push(answer);
    seen.extend(owner.send("hi", 0).unwrap());
    seen.extend(guest.send("hi", 0).unwrap());
    seen.push(owner.save(&KEY).unwrap().bytes);
    seen.push(guest.save(&KEY).unwrap().bytes);
    for pass in &passes {
        assert!(seen.iter().all(|bytes| !has(bytes, pass)));
    }

    // The link has room for the door and the fingerprint, and nothing else.
    // Someone who only has the link must not pass for the owner.
    let (_, secret) = address.split_once('#').unwrap();
    assert_eq!(secret.len(), 2 + 22 + 1 + 43);
    assert_ne!(passes[0][..16], owner.door());
}
