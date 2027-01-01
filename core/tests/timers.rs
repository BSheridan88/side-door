//! Disappearing messages: one timer for the chat, sent inside the lock, and a
//! countdown that starts when a message is read.
mod common;

use common::*;
use side_door_core::{
    Chat, Countdown, Error, Invite, Link, Message, Opened, BOX, DAY, MAX_TEXT, MAX_TIMER, MIN_TIMER,
};

const HOUR: u32 = 60 * 60;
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

#[test]
fn there_is_no_timer_until_someone_sets_one() {
    let (owner, mut guest) = pair();
    assert_eq!((owner.timer(), guest.timer()), (None, None));
    let mut owner = owner;
    assert_eq!(message(owner.open(&one(&mut guest, "hi"))).timer, None);
}

#[test]
fn the_timer_travels_with_each_message_and_sets_it_for_both() {
    let (mut owner, mut guest) = pair();
    owner.set_timer(Some(HOUR)).unwrap();
    assert_eq!(message(guest.open(&one(&mut owner, "hi"))).timer, Some(HOUR));
    assert_eq!(guest.timer(), Some(HOUR));
    assert_eq!(message(owner.open(&one(&mut guest, "hi"))).timer, Some(HOUR));

    // The guest can change it too, and turn it off.
    for timer in [Some(MIN_TIMER), Some(MAX_TIMER), None] {
        guest.set_timer(timer).unwrap();
        assert_eq!(message(owner.open(&one(&mut guest, "hi"))).timer, timer);
        assert_eq!(owner.timer(), timer);
    }
}

#[test]
fn a_message_keeps_the_timer_it_was_sent_with() {
    let (mut owner, mut guest) = pair();
    owner.set_timer(Some(HOUR)).unwrap();
    let early = one(&mut owner, "one hour");
    owner.set_timer(None).unwrap();
    let late = one(&mut owner, "no timer");
    // Even when they arrive the wrong way round, and the older one doesn't
    // bring the old setting back.
    assert_eq!(message(guest.open(&late)).timer, None);
    assert_eq!(message(guest.open(&early)).timer, Some(HOUR));
    assert_eq!(guest.timer(), None);
}

#[test]
fn both_changing_it_at_once_ends_the_same_on_both_sides() {
    let (mut owner, mut guest) = pair();
    owner.set_timer(Some(HOUR)).unwrap();
    guest.set_timer(Some(2 * HOUR)).unwrap();
    let (from_owner, from_guest) = (one(&mut owner, "a"), one(&mut guest, "b"));
    message(owner.open(&from_guest));
    message(guest.open(&from_owner));
    // The owner's choice wins a tie.
    assert_eq!((owner.timer(), guest.timer()), (Some(HOUR), Some(HOUR)));
    // And the guest can still change it afterwards.
    guest.set_timer(Some(3 * HOUR)).unwrap();
    message(owner.open(&one(&mut guest, "c")));
    assert_eq!(owner.timer(), Some(3 * HOUR));
}

#[test]
fn timers_outside_the_limits_are_refused() {
    let (mut owner, _) = pair();
    owner.set_timer(Some(HOUR)).unwrap();
    for bad in [0, 1, MIN_TIMER - 1, MAX_TIMER + 1, u32::MAX] {
        assert_eq!(owner.set_timer(Some(bad)), Err(Error::BadTimer));
    }
    assert_eq!(owner.timer(), Some(HOUR));
    assert_eq!((MIN_TIMER, MAX_TIMER as u64), (60, 30 * DAY));
}

#[test]
fn the_size_does_not_show_a_timer() {
    let (mut owner, _) = pair();
    let without = one(&mut owner, "");
    owner.set_timer(Some(HOUR)).unwrap();
    let with = one(&mut owner, &"z".repeat(MAX_TEXT));
    assert_eq!((without.len(), with.len()), (BOX, BOX));
}

#[test]
fn the_countdown_runs_out_on_time() {
    let mut left = Countdown::start(HOUR, NOW);
    assert!(!left.is_over(NOW));
    assert!(!left.is_over(NOW + HOUR as u64 - 1));
    assert!(left.is_over(NOW + HOUR as u64));
    // Once over, always over.
    assert!(left.is_over(NOW));
}

#[test]
fn the_countdown_runs_while_the_app_is_closed() {
    assert!(Countdown::start(HOUR, NOW).is_over(NOW + 5 * DAY));
}

#[test]
fn turning_the_clock_back_does_not_keep_a_message() {
    let mut left = Countdown::start(HOUR, NOW);
    assert!(!left.is_over(NOW + 1800));
    // Back a whole year. Half an hour had gone, so half an hour is left.
    let back = NOW - 365 * DAY;
    assert!(!left.is_over(back));
    assert!(!left.is_over(back + 1799));
    assert!(left.is_over(back + 1800));
}

#[test]
fn a_small_clock_correction_does_not_delete_anything_early() {
    let mut left = Countdown::start(HOUR, NOW);
    assert!(!left.is_over(NOW - 2));
    assert!(!left.is_over(NOW + 1800));
}
