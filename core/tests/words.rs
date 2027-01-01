//! Matching words: six words both people read out to check that nobody is
//! sitting between them.
mod common;

use common::*;
use std::collections::HashSet;

use side_door_core::{Chat, Invite, Link, Opened, MESSAGES_PER_KEYS};

/// Two chats through one link address: the owner's side, then the guest's.
fn pair() -> (Chat, Chat) {
    let mut owner = Invite::new().unwrap();
    let guest = Link::read(&owner.link("https://example.test").unwrap()).unwrap();
    join(&mut owner, &guest)
}

fn join(owner: &mut Invite, link: &Link) -> (Chat, Chat) {
    let (mut guest, knock) = link.knock(owner.keys(), "Sam", "hello").unwrap();
    let (owner, answer) = owner.open(&knock).unwrap().let_in().unwrap();
    (owner, guest.open(&answer).unwrap())
}

#[test]
fn both_sides_see_the_same_six_words() {
    let (owner, guest) = pair();
    assert_eq!(owner.words(), guest.words());
    assert_eq!(owner.words().len(), 6);
    assert!(owner.words().iter().all(|word| word.len() >= 4));
}

#[test]
fn every_chat_has_its_own_words() {
    let all: HashSet<_> = (0..30).map(|_| pair().0.words()).collect();
    assert_eq!(all.len(), 30);
}

#[test]
fn someone_in_the_middle_makes_the_words_differ() {
    // The guest was given a swapped link, so they knock on the wrong person,
    // who knocks on the real owner and passes everything along.
    let mut owner = Invite::new().unwrap();
    let real = Link::read(&owner.link("https://example.test").unwrap()).unwrap();
    let mut middle = Invite::new().unwrap();
    let swapped = Link::read(&middle.link("https://example.test").unwrap()).unwrap();

    let (middle_as_owner, guest) = join(&mut middle, &swapped);
    let (owner, middle_as_guest) = join(&mut owner, &real);

    // Each half looks fine on its own. Only comparing the ends shows it.
    assert_eq!(middle_as_owner.words(), guest.words());
    assert_eq!(middle_as_guest.words(), owner.words());
    assert_ne!(owner.words(), guest.words());
}

#[test]
fn the_words_stay_the_same_for_the_whole_chat() {
    let (mut owner, mut guest) = pair();
    let words = owner.words();
    let mut changes = 0;
    for round in 0..MESSAGES_PER_KEYS * 4 {
        let (from, to) = if round % 2 == 0 { (&mut owner, &mut guest) } else { (&mut guest, &mut owner) };
        for locked in from.send("x", 0).unwrap() {
            changes += (to.open(&locked).unwrap() == Opened::NewKeys) as u32;
        }
        assert_eq!((owner.words(), guest.words()), (words, words));
    }
    assert!(changes >= 2, "keys changed only {changes} times");
}
