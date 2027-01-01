//! Making a door, knocking, being let in, and shutting it off.
mod common;
use common::*;
use side_door_relay::{Error, Store, MAX_KEYS};

#[test]
fn a_door_hands_out_its_keys_until_someone_knocks() {
    let folder = Folder::new();
    let mut store = folder.open();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    assert_eq!(store.keys(&DOOR).unwrap(), KEYS);
    assert_eq!(store.keys(&DOOR).unwrap(), KEYS);
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    assert_eq!(store.keys(&DOOR), Err(Error::Gone));
    store.tidy(TODAY).unwrap();
    assert!(!has(&folder.bytes(), &KEYS[..64]), "the public keys are still on disk");
}

#[test]
fn making_the_same_door_again_changes_nothing() {
    let folder = Folder::new();
    let mut store = folder.open();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    assert_eq!(store.make(&DOOR, &GUEST, KEYS, TODAY), Err(Error::Gone));
    assert_eq!(store.make(&DOOR, &OWNER, &[9; 2639], TODAY), Err(Error::Gone));
    assert_eq!(store.keys(&DOOR).unwrap(), KEYS);
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    assert_eq!(store.make(&DOOR, &OWNER, KEYS, TODAY), Err(Error::Gone));
}

#[test]
fn keys_must_be_a_sensible_size() {
    let folder = Folder::new();
    let mut store = folder.open();
    assert_eq!(store.make(&DOOR, &OWNER, &[], TODAY), Err(Error::BadSize));
    assert_eq!(store.make(&DOOR, &OWNER, &vec![1; MAX_KEYS + 1], TODAY), Err(Error::BadSize));
    store.make(&DOOR, &OWNER, &vec![1; MAX_KEYS], TODAY).unwrap();
}

#[test]
fn only_the_first_knock_counts() {
    let folder = Folder::new();
    let mut store = folder.open();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    // The same knock again, after a lost reply.
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    assert_eq!(store.knock(&DOOR, &[8; 32], &a_box(2), TODAY), Err(Error::Gone));
    assert_eq!(store.knock(&DOOR, &[8; 32], &a_box(1), TODAY), Err(Error::Gone));
    assert_eq!(store.knock(&DOOR, &GUEST, &a_box(2), TODAY), Err(Error::Gone));
    assert_eq!(empty(&mut store, &DOOR, &OWNER), [a_box(1)]);
    // Still the same knock, and the owner already has it.
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    assert!(look(&mut store, &DOOR, &OWNER).is_empty());
}

#[test]
fn the_owner_cannot_knock_on_their_own_door() {
    // One pass key for both sides would mix the two lists up.
    let folder = Folder::new();
    let mut store = folder.open();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    assert_eq!(store.knock(&DOOR, &OWNER, &a_box(1), TODAY), Err(Error::Gone));
    assert_eq!(store.keys(&DOOR).unwrap(), KEYS);
}

#[test]
fn nobody_sends_until_the_owner_says_yes() {
    let folder = Folder::new();
    let mut store = folder.open();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    assert_eq!(store.approve(&DOOR, &OWNER, &a_box(2), TODAY), Err(Error::NotYet));
    assert_eq!(store.send(&DOOR, &OWNER, &a_box(2), TODAY), Err(Error::NotYet));
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    assert_eq!(store.send(&DOOR, &GUEST, &a_box(3), TODAY), Err(Error::NotYet));
    assert_eq!(store.send(&DOOR, &OWNER, &a_box(3), TODAY), Err(Error::NotYet));
    // A guest can't let themselves in.
    assert_eq!(store.approve(&DOOR, &GUEST, &a_box(2), TODAY), Err(Error::Gone));
    assert!(look(&mut store, &DOOR, &GUEST).is_empty());

    store.approve(&DOOR, &OWNER, &a_box(2), TODAY).unwrap();
    store.approve(&DOOR, &OWNER, &a_box(2), TODAY).unwrap();
    assert_eq!(look(&mut store, &DOOR, &GUEST), [a_box(2)]);
    store.send(&DOOR, &GUEST, &a_box(3), TODAY).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(1), a_box(3)]);
}

#[test]
fn a_junk_knock_can_be_thrown_out() {
    let folder = Folder::new();
    let mut store = folder.open();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    store.knock(&DOOR, &[8; 32], &a_box(66), TODAY).unwrap();
    let junk = store.collect(&DOOR, &OWNER).unwrap().boxes[0].print;
    assert_eq!(store.reopen(&DOOR, &[8; 32], KEYS, &junk, TODAY), Err(Error::Gone));
    store.reopen(&DOOR, &OWNER, KEYS, &junk, TODAY).unwrap();
    store.reopen(&DOOR, &OWNER, KEYS, &junk, TODAY).unwrap();

    assert_eq!(store.keys(&DOOR).unwrap(), KEYS);
    assert_eq!(store.collect(&DOOR, &[8; 32]).err(), Some(Error::Gone));
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    // A late repeat of the reopening must not throw out the real guest.
    store.reopen(&DOOR, &OWNER, KEYS, &junk, TODAY).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(1)]);
    store.approve(&DOOR, &OWNER, &a_box(2), TODAY).unwrap();
    // Nobody who was let in can be thrown out this way.
    let real = store.collect(&DOOR, &OWNER).unwrap().boxes[0].print;
    assert_eq!(store.reopen(&DOOR, &OWNER, KEYS, &real, TODAY), Err(Error::Gone));
}

#[test]
fn shutting_off_removes_everything() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    open_chat(&mut store, &[5; 16]);
    store.send(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    store.send(&DOOR, &OWNER, &a_box(2), TODAY).unwrap();
    store.send(&[5; 16], &GUEST, &a_box(3), TODAY).unwrap();
    assert_eq!(store.close(&DOOR, &GUEST), Err(Error::Gone));
    store.close(&DOOR, &OWNER).unwrap();
    store.tidy(TODAY).unwrap();

    let left = folder.bytes();
    assert!(!has(&left, &a_box(1)[..64]) && !has(&left, &a_box(2)[..64]));
    assert_eq!(look(&mut store, &[5; 16], &OWNER), [a_box(3)]);
}

#[test]
fn every_dead_door_gives_the_same_answer() {
    let folder = Folder::new();
    let mut store = Store::open(&folder.file(), ROOMY, TODAY - 90).unwrap();
    let (used, shut, expired, never) = ([1; 16], [2; 16], [3; 16], [4; 16]);
    store.make(&expired, &OWNER, KEYS, TODAY - 90).unwrap();
    store.tidy(TODAY).unwrap();
    open_chat(&mut store, &used);
    open_chat(&mut store, &shut);
    store.close(&shut, &OWNER).unwrap();

    let (stranger, print) = ([9; 32], [0; 32]);
    for door in [used, shut, expired, never] {
        assert_eq!(store.keys(&door).err(), Some(Error::Gone));
        assert_eq!(store.knock(&door, &stranger, &a_box(1), TODAY), Err(Error::Gone));
        assert_eq!(store.approve(&door, &stranger, &a_box(1), TODAY), Err(Error::Gone));
        assert_eq!(store.reopen(&door, &stranger, KEYS, &print, TODAY), Err(Error::Gone));
        assert_eq!(store.send(&door, &stranger, &a_box(1), TODAY), Err(Error::Gone));
        assert_eq!(store.collect(&door, &stranger).err(), Some(Error::Gone));
        assert_eq!(store.confirm(&door, &stranger, &[print], false), Err(Error::Gone));
        assert_eq!(store.close(&door, &stranger), Err(Error::Gone));
    }
}
