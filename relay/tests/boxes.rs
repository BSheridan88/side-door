//! Leaving boxes, collecting them, and the limits.
mod common;
use common::*;
use side_door_relay::{Error, Store, BOX, MAX_WAITING};

#[test]
fn boxes_come_out_in_the_order_they_went_in() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    for i in 0..5 {
        store.send(&DOOR, &GUEST, &a_box(i), TODAY).unwrap();
        store.send(&DOOR, &OWNER, &a_box(100 + i), TODAY).unwrap();
    }
    let to_owner: Vec<_> = (0..5).map(a_box).collect();
    let to_guest: Vec<_> = (100..105).map(a_box).collect();
    // Looking doesn't take them away.
    assert_eq!(look(&mut store, &DOOR, &OWNER), to_owner);
    assert_eq!(look(&mut store, &DOOR, &OWNER), to_owner);
    assert_eq!(look(&mut store, &DOOR, &GUEST), to_guest);
}

#[test]
fn only_confirmed_boxes_go() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    for i in 0..3 {
        store.send(&DOOR, &GUEST, &a_box(i), TODAY).unwrap();
    }
    store.send(&DOOR, &OWNER, &a_box(9), TODAY).unwrap();
    let waiting = store.collect(&DOOR, &OWNER).unwrap().boxes;
    let (first, last) = (waiting[0].print, waiting[2].print);
    // The guest can't clear the owner's list.
    store.confirm(&DOOR, &GUEST, &[first, last], false).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER).len(), 3);

    store.confirm(&DOOR, &OWNER, &[first, last], false).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(1)]);
    store.send(&DOOR, &GUEST, &a_box(4), TODAY).unwrap();
    // The same confirmation again, after a lost reply, takes nothing new.
    store.confirm(&DOOR, &OWNER, &[first, last], false).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(1), a_box(4)]);
    assert_eq!(look(&mut store, &DOOR, &GUEST), [a_box(9)]);
}

#[test]
fn a_box_sent_twice_is_kept_once() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    for i in [1, 1, 2, 1, 2] {
        store.send(&DOOR, &GUEST, &a_box(i), TODAY).unwrap();
    }
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(1), a_box(2)]);
}

#[test]
fn a_box_has_one_size() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    store.make(&[5; 16], &OWNER, KEYS, TODAY).unwrap();
    for size in [0, 1, BOX - 1, BOX + 1, 9 * 1024] {
        let wrong = vec![1; size];
        assert_eq!(store.send(&DOOR, &GUEST, &wrong, TODAY), Err(Error::BadSize));
        assert_eq!(store.approve(&DOOR, &OWNER, &wrong, TODAY), Err(Error::BadSize));
        assert_eq!(store.knock(&[5; 16], &GUEST, &wrong, TODAY), Err(Error::BadSize));
    }
    assert_eq!(store.keys(&[5; 16]).unwrap(), KEYS);
}

#[test]
fn a_full_list_turns_new_boxes_away_and_keeps_the_old() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    for i in 0..MAX_WAITING {
        store.send(&DOOR, &GUEST, &a_box(i), TODAY).unwrap();
    }
    assert_eq!(store.send(&DOOR, &GUEST, &a_box(999), TODAY), Err(Error::Full));
    // One that's already there is still a yes, and the other side has its own list.
    store.send(&DOOR, &GUEST, &a_box(0), TODAY).unwrap();
    store.send(&DOOR, &OWNER, &a_box(999), TODAY).unwrap();
    let waiting = store.collect(&DOOR, &OWNER).unwrap().boxes;
    assert_eq!(waiting.len(), 200);
    store.confirm(&DOOR, &OWNER, &[waiting[0].print], false).unwrap();
    store.send(&DOOR, &GUEST, &a_box(999), TODAY).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER).last(), Some(&a_box(999)));
}

#[test]
fn a_full_file_refuses_new_doors_but_open_chats_go_on() {
    let folder = Folder::new();
    let mut store = Store::open(&folder.file(), 300_000, TODAY).unwrap();
    open_chat(&mut store, &DOOR);
    let mut sent = 0;
    while store.make(&[5; 16], &OWNER, KEYS, TODAY).is_ok() {
        store.close(&[5; 16], &OWNER).unwrap();
        store.send(&DOOR, &GUEST, &a_box(sent), TODAY).unwrap();
        sent += 1;
        assert!(sent < 100, "the limit never came");
    }
    assert!(sent > 10);
    assert_eq!(store.make(&[5; 16], &OWNER, KEYS, TODAY), Err(Error::NoRoom));
    store.send(&DOOR, &GUEST, &a_box(500), TODAY).unwrap();
    store.send(&DOOR, &OWNER, &a_box(501), TODAY).unwrap();
    // Room comes back once boxes are delivered.
    empty(&mut store, &DOOR, &OWNER);
    store.make(&[5; 16], &OWNER, KEYS, TODAY).unwrap();
}
