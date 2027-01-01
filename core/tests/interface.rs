//! What the rest of Side Door may rely on. Nothing here names the library.
use side_door_core::{Chat, Error, Invite, Link, CHAT_VERSION};

const SITE: &str = "https://example.test";

/// What the guest gets by opening the owner's link.
fn link(owner: &Invite) -> Link {
    Link::read(&owner.link(SITE).unwrap()).unwrap()
}

fn pair() -> (Chat, Chat) {
    let mut owner = Invite::new().unwrap();
    let (mut guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let (owner, answer) = owner.open(&knock).unwrap().approve().unwrap();
    (owner, guest.open(&answer).unwrap())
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
    let mut owner = Invite::new().unwrap();
    let (mut guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let (_, answer) = owner.open(&knock).unwrap().approve().unwrap();
    let message = guest.open(&answer).unwrap().lock(b"hi").unwrap();
    for sent in [owner.keys(), &knock, &answer, &message] {
        assert_eq!(sent[0], CHAT_VERSION);
    }
}

#[test]
fn other_versions_are_refused() {
    let (mut owner, mut guest) = pair();
    let good = guest.lock(b"hi").unwrap();
    let mut stranger = Invite::new().unwrap();
    let (_, knock) = link(&stranger).knock(stranger.keys(), "Sam", "hello").unwrap();
    for version in (0..=255u8).filter(|v| *v != CHAT_VERSION) {
        let mut bad = good.clone();
        bad[0] = version;
        assert_eq!(owner.open(&bad), Err(Error::WrongVersion));
    }
    let mut bad = stranger.keys().to_vec();
    bad[0] = CHAT_VERSION + 1;
    assert_eq!(link(&stranger).knock(&bad, "Sam", "hello").err(), Some(Error::WrongVersion));
    let mut bad = knock.clone();
    bad[0] = CHAT_VERSION + 1;
    assert_eq!(stranger.open(&bad).err(), Some(Error::WrongVersion));
    // The chat still works afterwards.
    assert_eq!(owner.open(&good).unwrap(), b"hi");
}

#[test]
fn a_knock_for_someone_else_is_refused() {
    let owner = Invite::new().unwrap();
    let (_, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    assert_eq!(Invite::new().unwrap().open(&knock).err(), Some(Error::Refused));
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
    let mut other = Invite::new().unwrap();
    assert!(link(&other).knock(&junk, "Sam", "hello").is_err());
    assert!(other.open(&junk).is_err());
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
fn chats_links_and_errors_never_print_secrets() {
    let (owner, _) = pair();
    assert_eq!(format!("{owner:?}"), "Chat");
    let invite = Invite::new().unwrap();
    assert_eq!(format!("{invite:?}"), "Invite");
    assert_eq!(format!("{:?}", link(&invite)), "Link");
    assert_eq!(Error::Refused.to_string(), "refused");
}
