//! Links and the public keys the relay holds for them.
mod common;

use common::*;
use side_door_core::{Error, Invite, Link, Opened};

const SITE: &str = "https://example.test";

fn link(owner: &Invite) -> Link {
    Link::read(&owner.link(SITE).unwrap()).unwrap()
}

#[test]
fn a_link_has_the_expected_shape() {
    let owner = Invite::new().unwrap();
    let text = owner.link(SITE).unwrap();
    let after = text.strip_prefix("https://example.test/#").expect("keys go after the #");
    let parts: Vec<_> = after.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert_eq!((parts[0], parts[1].len(), parts[2].len()), ("1", 22, 43));
    assert!(after.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)));
    // Some apps drop punctuation at the end of a link.
    assert!(text.ends_with(|c: char| c.is_ascii_alphanumeric()));
    assert_eq!(owner.link("https://example.test/").unwrap(), text);
}

#[test]
fn reading_a_link_gives_back_the_door() {
    let owner = Invite::new().unwrap();
    assert_eq!(link(&owner).door(), owner.door());
}

#[test]
fn a_link_only_opens_with_its_own_keys() {
    let owner = Invite::new().unwrap();
    // A lying relay hands out keys it made itself.
    let liar = Invite::new().unwrap();
    assert_eq!(link(&owner).knock(liar.keys(), "Sam", "hello").err(), Some(Error::Refused));
    // Or keeps the real ones but changes them a little.
    for i in 1..owner.keys().len() {
        let mut bad = owner.keys().to_vec();
        bad[i] ^= 1;
        assert_eq!(link(&owner).knock(&bad, "Sam", "hello").err(), Some(Error::Refused), "byte {i}");
    }
    assert!(link(&owner).knock(&[], "Sam", "hello").is_err());
    assert!(link(&owner).knock(&owner.keys()[..100], "Sam", "hello").is_err());
    assert!(link(&owner).knock(&[owner.keys(), &[0]].concat(), "Sam", "hello").is_err());
    assert!(link(&owner).knock(owner.keys(), "Sam", "hello").is_ok());
}

#[test]
fn a_link_with_another_door_is_refused() {
    let (a, b) = (Invite::new().unwrap(), Invite::new().unwrap());
    let (a_text, b_text) = (a.link(SITE).unwrap(), b.link(SITE).unwrap());
    let print = a_text.rsplit('.').next().unwrap();
    let door = b_text.split('.').nth(2).unwrap();
    let mixed = format!("{SITE}/#1.{door}.{print}");
    let mixed = Link::read(&mixed).unwrap();
    assert_eq!(mixed.door(), b.door());
    assert_eq!(mixed.knock(a.keys(), "Sam", "hello").err(), Some(Error::Refused));
    assert_eq!(mixed.knock(b.keys(), "Sam", "hello").err(), Some(Error::Refused));
}

#[test]
fn a_link_works_once() {
    let mut owner = Invite::new().unwrap();
    let (_, first) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    let (_, second) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    assert!(owner.open(&first).is_ok());
    assert_eq!(owner.open(&second).err(), Some(Error::Refused));
    assert_eq!(owner.open(&first).err(), Some(Error::Refused));
}

#[test]
fn a_bad_knock_does_not_use_up_the_link() {
    let mut owner = Invite::new().unwrap();
    let (mut guest, knock) = link(&owner).knock(owner.keys(), "Sam", "hello").unwrap();
    for i in (1..knock.len()).step_by(41) {
        let mut bad = knock.clone();
        bad[i] ^= 1;
        assert!(owner.open(&bad).is_err(), "changed byte {i} was accepted");
    }
    assert!(owner.open(&knock[..200]).is_err());
    let knock = owner.open(&knock).expect("the real knock still works");
    let (mut chat, answer) = knock.let_in().unwrap();
    let hello = guest.open(&answer).unwrap().send("hi", 0).unwrap();
    let Opened::Text(hello) = chat.open(&hello[0]).unwrap() else { panic!("not a message") };
    assert_eq!(hello.text, "hi");
}

#[test]
fn every_link_is_new() {
    let all: Vec<_> = (0..30).map(|_| Invite::new().unwrap()).collect();
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            assert_ne!(a.door(), b.door());
            assert_ne!(a.link(SITE).unwrap(), b.link(SITE).unwrap());
        }
    }
}

#[test]
fn two_links_share_nothing_that_ties_them_together() {
    let (a, b) = (Invite::new().unwrap(), Invite::new().unwrap());
    let (a, b) = (a.keys(), b.keys());
    assert_eq!(a.len(), b.len());
    // Anything they share must be the fixed layout, in the same place. Random
    // keys agree by chance on about 1 byte in 256, never 16 in a row.
    let same: Vec<bool> = a.iter().zip(b).map(|(x, y)| x == y).collect();
    let fixed = same.iter().filter(|s| **s).count();
    assert!(fixed < 130, "{fixed} bytes are the same in both");
}

#[test]
fn broken_links_are_refused() {
    let owner = Invite::new().unwrap();
    let good = owner.link(SITE).unwrap();
    let (start, print) = good.rsplit_once('.').unwrap();
    let (_, door) = start.rsplit_once('.').unwrap();
    for bad in [
        String::new(),
        SITE.into(),
        format!("{SITE}/#"),
        format!("{SITE}/#1"),
        format!("{SITE}/#1.{door}"),
        format!("{SITE}/#1.{door}."),
        format!("{SITE}/#1.{door}.{print}.x"),
        format!("{SITE}/#1.{door}.{print} "),
        format!("{SITE}/#1.{door}.{print}="),
        format!("{SITE}/#1.{door}{print}"),
        format!("{SITE}/#1.{}.{print}", &door[1..]),
        format!("{SITE}/#1.{door}.{}", &print[1..]),
        format!("{SITE}/#x.{door}.{print}"),
        format!("{SITE}/#.{door}.{print}"),
        format!("{SITE}/#1.{}é.{print}", &door[2..]),
        // One link must have one spelling: leftover bits have to be zero.
        format!("{SITE}/#1.{}B.{print}", &door[..21]),
        format!("{SITE}/#1.{door}.{}B", &print[..42]),
    ] {
        assert_eq!(Link::read(&bad).err(), Some(Error::Broken), "{bad}");
    }
    for version in ["0", "2", "10", "01", "99999999999999999999"] {
        let other = format!("{SITE}/#{version}.{door}.{print}");
        assert_eq!(Link::read(&other).err(), Some(Error::WrongVersion), "{other}");
        // A later version may look quite different after its number.
        assert_eq!(Link::read(&format!("{SITE}/#{version}.new")).err(), Some(Error::WrongVersion));
    }
}

#[test]
fn a_bad_site_address_is_refused() {
    let owner = Invite::new().unwrap();
    for bad in ["", "example.test", "https://", "https://a b", "https://a/#x", "https://a/?x", "javascript:x", "http://example.test", "http://8.8.8.8"] {
        assert_eq!(owner.link(bad).err(), Some(Error::Broken), "{bad}");
    }
    // Used while building, on this computer only.
    assert!(owner.link("http://127.0.0.1:8080").is_ok());
}
