//! What's on the disk: what stays, what goes, and what was never there.
mod common;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
};

use common::*;
use side_door_relay::{Error, Store};

/// Which of these boxes still have any piece in the files.
fn traces(files: &[u8], numbers: std::ops::Range<u32>) -> Vec<u32> {
    let boxes: Vec<_> = numbers.map(|number| (number, a_box(number))).collect();
    let pieces: HashMap<&[u8], u32> = boxes
        .iter()
        .flat_map(|(number, locked)| locked.chunks_exact(16).map(|piece| (piece, *number)))
        .collect();
    let found: BTreeSet<_> = files.windows(16).filter_map(|window| pieces.get(window)).collect();
    found.into_iter().copied().collect()
}

#[test]
fn boxes_older_than_seven_days_are_swept_and_the_reader_is_told() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    store.send(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    store.send(&DOOR, &GUEST, &a_box(2), TODAY + 1).unwrap();
    store.tidy(TODAY + 6).unwrap();
    let waiting = store.collect(&DOOR, &OWNER).unwrap();
    assert_eq!((waiting.boxes.len(), waiting.expired), (2, false));

    store.tidy(TODAY + 7).unwrap();
    assert!(traces(&folder.bytes(), 1..2).is_empty());
    let waiting = store.collect(&DOOR, &OWNER).unwrap();
    assert_eq!((waiting.boxes.len(), waiting.expired), (1, true));
    assert!(!store.collect(&DOOR, &GUEST).unwrap().expired);
    // It's said again until the reader has taken it in.
    store.confirm(&DOOR, &OWNER, &[], false).unwrap();
    assert!(store.collect(&DOOR, &OWNER).unwrap().expired);
    store.confirm(&DOOR, &OWNER, &[], true).unwrap();
    assert!(!store.collect(&DOOR, &OWNER).unwrap().expired);
}

#[test]
fn a_knock_nobody_saw_for_seven_days_can_be_reopened() {
    let folder = Folder::new();
    let mut store = folder.open();
    store.make(&DOOR, &OWNER, KEYS, TODAY).unwrap();
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    store.tidy(TODAY + 7).unwrap();
    assert!(store.collect(&DOOR, &OWNER).unwrap().expired);
    store.reopen(&DOOR, &OWNER, KEYS, &[0; 32], TODAY + 7).unwrap();
    assert!(!store.collect(&DOOR, &OWNER).unwrap().expired);
    store.knock(&DOOR, &GUEST, &a_box(1), TODAY + 7).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(1)]);
}

#[test]
fn a_chat_nobody_writes_in_closes_after_ninety_days() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    store.make(&[5; 16], &OWNER, KEYS, TODAY).unwrap();
    store.send(&DOOR, &OWNER, &a_box(1), TODAY + 10).unwrap();
    store.tidy(TODAY + 89).unwrap();
    store.keys(&[5; 16]).unwrap();
    store.tidy(TODAY + 90).unwrap();
    assert_eq!(store.keys(&[5; 16]), Err(Error::Gone));
    store.collect(&DOOR, &OWNER).unwrap();
    store.tidy(TODAY + 100).unwrap();
    assert_eq!(store.collect(&DOOR, &OWNER).err(), Some(Error::Gone));
}

#[test]
fn delivered_boxes_leave_no_trace_on_disk() {
    let folder = Folder::new();
    let mut store = folder.open();
    let doors: Vec<_> = (10..16).map(|i| [i; 16]).collect();
    doors.iter().for_each(|door| open_chat(&mut store, door));
    // Busy enough for the database to move things around between pages.
    for i in 0..60 {
        store.send(&doors[i as usize % 6], &GUEST, &a_box(i), TODAY).unwrap();
    }
    for (i, door) in doors.iter().enumerate() {
        let waiting = store.collect(door, &OWNER).unwrap().boxes;
        // Leave one box behind in every door, each time in a different spot.
        let gone: Vec<_> =
            waiting.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, one)| one.print).collect();
        store.confirm(door, &OWNER, &gone, false).unwrap();
    }
    assert_eq!(traces(&folder.bytes(), 0..60).len(), 60, "the search misses boxes");
    store.tidy(TODAY).unwrap();
    let kept: Vec<_> = (0..60).filter(|i| i / 6 == i % 6).collect();
    assert_eq!(traces(&folder.bytes(), 0..60), kept);
}

#[test]
fn the_log_is_empty_after_tidying() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    let log = folder.file().with_extension("db-wal");
    assert!(fs::metadata(&log).unwrap().len() > 0);
    store.tidy(TODAY).unwrap();
    assert_eq!(fs::metadata(&log).unwrap().len(), 0);
}

#[test]
fn a_crash_loses_nothing_that_was_accepted() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    store.send(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    store.tidy(TODAY).unwrap();
    store.send(&DOOR, &GUEST, &a_box(2), TODAY).unwrap();
    let first = store.collect(&DOOR, &OWNER).unwrap().boxes[0].print;
    store.confirm(&DOOR, &OWNER, &[first], false).unwrap();

    let after = folder.crash();
    let mut store = after.open();
    // Starting up also clears what the crash left in the log.
    assert!(traces(&after.bytes(), 1..2).is_empty());
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(2)]);
    store.send(&DOOR, &GUEST, &a_box(3), TODAY).unwrap();
    assert_eq!(look(&mut store, &DOOR, &OWNER), [a_box(2), a_box(3)]);
}

#[test]
fn starting_up_sweeps_what_expired_while_it_was_off() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    store.send(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    drop(store);
    let mut store = Store::open(&folder.file(), ROOMY, TODAY + 7).unwrap();
    assert!(traces(&folder.bytes(), 1..2).is_empty());
    assert!(look(&mut store, &DOOR, &OWNER).is_empty());
}

#[test]
fn no_door_or_pass_key_is_ever_on_disk() {
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    store.send(&DOOR, &GUEST, &a_box(1), TODAY).unwrap();
    let before = folder.bytes();
    store.tidy(TODAY).unwrap();
    for bytes in [before, folder.bytes()] {
        for secret in [&DOOR[..], &OWNER, &GUEST] {
            assert!(!has(&bytes, secret));
        }
    }
}

#[test]
fn only_one_relay_can_use_the_file() {
    let folder = Folder::new();
    let store = folder.open();
    assert!(Store::open(&folder.file(), ROOMY, TODAY).is_err());
    drop(store);
    folder.open();
}

#[cfg(unix)]
#[test]
fn nobody_else_on_the_computer_can_read_the_files() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let mut store = folder.open();
    open_chat(&mut store, &DOOR);
    let all = files(folder.file().parent().unwrap());
    assert!(all.len() >= 2);
    for file in all {
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0, "{file:?}");
    }
}
