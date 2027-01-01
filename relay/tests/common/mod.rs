//! A relay's storage in a folder of its own, and shorthand for the tests.
#![allow(dead_code)]
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use side_door_relay::{today, Door, Pass, Store, BOX};

pub const DOOR: Door = [1; 16];
pub const OWNER: Pass = [2; 32];
pub const GUEST: Pass = [3; 32];
pub const KEYS: &[u8] = &[4; 2639];
pub const TODAY: u32 = 20_000;
pub const ROOMY: u64 = 1 << 30;

/// A folder that's removed when the test ends.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("side-door-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Folder(path)
    }

    pub fn file(&self) -> PathBuf {
        self.0.join("relay.db")
    }

    pub fn open(&self) -> Store {
        Store::open(&self.file(), ROOMY, TODAY).unwrap()
    }

    /// Open on the real date, which is what the running relay goes by.
    pub fn now(&self) -> Store {
        Store::open(&self.file(), ROOMY, today()).unwrap()
    }

    /// Everything in every file here.
    pub fn bytes(&self) -> Vec<u8> {
        files(&self.0).iter().flat_map(|file| fs::read(file).unwrap()).collect()
    }

    /// What a crash right now would leave behind.
    pub fn crash(&self) -> Folder {
        let copy = Folder::new();
        for file in files(&self.0) {
            fs::copy(&file, copy.0.join(file.file_name().unwrap())).unwrap();
        }
        copy
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn files(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect()
}

pub fn has(bytes: &[u8], piece: &[u8]) -> bool {
    bytes.windows(piece.len()).any(|window| window == piece)
}

/// A box that no other number gives, and with no repeats inside.
pub fn a_box(number: u32) -> Vec<u8> {
    let mut state = u64::from(number) + 1;
    (0..BOX)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

/// A door with a guest who was let in, and nothing waiting.
pub fn open_chat(store: &mut Store, door: &Door) {
    store.make(door, &OWNER, KEYS, TODAY).unwrap();
    store.knock(door, &GUEST, &a_box(900_000), TODAY).unwrap();
    store.approve(door, &OWNER, &a_box(900_001), TODAY).unwrap();
    empty(store, door, &OWNER);
    empty(store, door, &GUEST);
}

/// Collects and confirms everything, and gives back the boxes.
pub fn empty(store: &mut Store, door: &Door, pass: &Pass) -> Vec<Vec<u8>> {
    let waiting = store.collect(door, pass).unwrap();
    let prints: Vec<_> = waiting.boxes.iter().map(|one| one.print).collect();
    store.confirm(door, pass, &prints, waiting.expired).unwrap();
    waiting.boxes.into_iter().map(|one| one.bytes).collect()
}

/// What's waiting, without confirming it.
pub fn look(store: &mut Store, door: &Door, pass: &Pass) -> Vec<Vec<u8>> {
    store.collect(door, pass).unwrap().boxes.into_iter().map(|one| one.bytes).collect()
}
