//! What the rest of Side Door may rely on. Nothing here names the library.
use side_door_core::{Chat, Device, Error, CHAT_VERSION};

const DOOR: [u8; 16] = *b"made-up-door-016";

fn pair() -> (Chat, Chat) {
    let owner = Device::new().unwrap();
    let keys = owner.public_keys().unwrap();
    let (guest, knock) = Device::new().unwrap().start(&DOOR, &keys).unwrap();
    (owner.join(&DOOR, &knock).unwrap(), guest)
}

#[test]
fn two_sides_can_chat() {
    let (mut owner, mut guest) = pair();
    for i in 0..50u8 {
        let locked = guest.lock(&[i]).unwrap();
        assert_eq!(owner.open(&locked).unwrap(), [i]);
        let locked = owner.lock(&[i, i]).unwrap();
        assert_eq!(guest.open(&locked).unwrap(), [i, i]);
    }
}

#[test]
fn every_chat_has_a_version() {
    let (owner, guest) = pair();
    assert_eq!(CHAT_VERSION, 1);
    assert_eq!(owner.version(), CHAT_VERSION);
    assert_eq!(guest.version(), CHAT_VERSION);
}

#[test]
fn everything_sent_starts_with_the_version() {
    let owner = Device::new().unwrap();
    let keys = owner.public_keys().unwrap();
    let (mut guest, knock) = Device::new().unwrap().start(&DOOR, &keys).unwrap();
    let message = guest.lock(b"hi").unwrap();
    for sent in [&keys, &knock, &message] {
        assert_eq!(sent[0], CHAT_VERSION);
    }
}

#[test]
fn other_versions_are_refused() {
    let (mut owner, mut guest) = pair();
    let good = guest.lock(b"hi").unwrap();
    let stranger = Device::new().unwrap();
    let keys = stranger.public_keys().unwrap();
    let (_, knock) = Device::new().unwrap().start(&DOOR, &keys).unwrap();
    for version in (0..=255u8).filter(|v| *v != CHAT_VERSION) {
        let mut bad = good.clone();
        bad[0] = version;
        assert_eq!(owner.open(&bad), Err(Error::WrongVersion));
    }
    let mut bad = keys.clone();
    bad[0] = CHAT_VERSION + 1;
    assert_eq!(Device::new().unwrap().start(&DOOR, &bad).err(), Some(Error::WrongVersion));
    let mut bad = knock.clone();
    bad[0] = CHAT_VERSION + 1;
    assert_eq!(stranger.join(&DOOR, &bad).err(), Some(Error::WrongVersion));
    // The chat still works afterwards.
    assert_eq!(owner.open(&good).unwrap(), b"hi");
}

#[test]
fn a_knock_for_another_door_is_refused() {
    let owner = Device::new().unwrap();
    let keys = owner.public_keys().unwrap();
    let (_, knock) = Device::new().unwrap().start(&DOOR, &keys).unwrap();
    assert_eq!(owner.join(b"another-door-016", &knock).err(), Some(Error::Refused));
}

#[test]
fn a_knock_for_someone_else_is_refused() {
    let owner = Device::new().unwrap();
    let keys = owner.public_keys().unwrap();
    let (_, knock) = Device::new().unwrap().start(&DOOR, &keys).unwrap();
    assert_eq!(Device::new().unwrap().join(&DOOR, &knock).err(), Some(Error::Refused));
}

#[test]
fn changed_and_repeated_messages_are_refused() {
    let (mut owner, mut guest) = pair();
    let good = guest.lock(b"hi").unwrap();
    for i in 1..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1;
        assert!(owner.open(&bad).is_err(), "changed byte {i} was accepted");
    }
    assert_eq!(owner.open(&good).unwrap(), b"hi");
    assert_eq!(owner.open(&good), Err(Error::Refused));
    assert_eq!(guest.open(&good), Err(Error::Refused));
}

#[test]
fn broken_input_gives_an_error_not_a_crash() {
    let (mut owner, mut guest) = pair();
    let good = guest.lock(b"hi").unwrap();
    assert_eq!(owner.open(&[]), Err(Error::Broken));
    assert_eq!(owner.open(&[CHAT_VERSION]), Err(Error::Broken));
    for cut in 1..good.len() {
        assert!(owner.open(&good[..cut]).is_err());
    }
    let mut long = good.clone();
    long.push(0);
    assert!(owner.open(&long).is_err());
    let junk = [&[CHAT_VERSION][..], &[0xff; 4000]].concat();
    assert!(owner.open(&junk).is_err());
    assert!(Device::new().unwrap().start(&DOOR, &junk).is_err());
    assert!(Device::new().unwrap().join(&DOOR, &junk).is_err());
    assert_eq!(owner.open(&good).unwrap(), b"hi");
}

#[test]
fn shuffled_messages_still_open() {
    // The library's own default loses most of these.
    let (mut owner, mut guest) = pair();
    let mut sent: Vec<_> = (0..40u8).map(|i| (i, guest.lock(&[i]).unwrap())).collect();
    sent.reverse();
    for (i, locked) in sent {
        assert_eq!(owner.open(&locked).unwrap(), [i]);
    }
}

#[test]
fn devices_and_errors_never_print_secrets() {
    let (owner, _) = pair();
    assert_eq!(format!("{owner:?}"), "Chat");
    assert_eq!(format!("{:?}", Device::new().unwrap()), "Device");
    assert_eq!(Error::Refused.to_string(), "refused");
}

#[test]
fn public_keys_are_new_for_every_device() {
    let a = Device::new().unwrap().public_keys().unwrap();
    let b = Device::new().unwrap().public_keys().unwrap();
    // Long runs in common would let someone link two doors to one person.
    let shared = a.windows(16).skip(8).filter(|w| w.iter().any(|x| *x != 0)).filter(|w| b.windows(16).any(|v| v == *w)).count();
    assert!(shared < 64, "{shared} shared stretches");
}
