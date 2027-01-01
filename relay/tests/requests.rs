//! The relay over a real connection: every request, and what goes wrong.
mod common;
#[path = "common/net.rs"]
mod net;

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpStream},
    process::{Child, Command, Stdio},
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};

use common::*;
use net::*;
use side_door_relay::{today, Store, BOX, MAX_KEYS, MAX_WAITING};

/// A door where the guest was let in, and nothing is waiting.
fn chatting(folder: &Folder) -> Relay {
    let mut store = folder.now();
    open_chat(&mut store, &DOOR);
    Relay::start(store)
}

#[test]
fn a_whole_chat_from_link_to_shut_off() {
    let folder = Folder::new();
    let relay = Relay::start(folder.now());
    assert_eq!(relay.say("make", &[&DOOR, &OWNER, KEYS]), OK);
    assert_eq!(relay.ask("keys", &[&DOOR]), (OK, KEYS.to_vec()));
    assert_eq!(relay.say("knock", &[&DOOR, &GUEST, &a_box(1)]), OK);
    assert_eq!(relay.say("keys", &[&DOOR]), GONE);
    assert_eq!(relay.say("send", &[&DOOR, &GUEST, &a_box(2)]), NOT_YET);
    assert_eq!(relay.look(&DOOR, &OWNER), [a_box(1)]);
    assert_eq!(relay.say("approve", &[&DOOR, &OWNER, &a_box(3)]), OK);
    assert_eq!(relay.look(&DOOR, &GUEST), [a_box(3)]);
    assert_eq!(relay.say("send", &[&DOOR, &GUEST, &a_box(4)]), OK);

    let (expired, waiting) = relay.collect(&DOOR, &OWNER);
    assert!(!expired);
    assert_eq!(waiting[1].1, a_box(4));
    assert_eq!(relay.say("confirm", &[&DOOR, &OWNER, &[0], &waiting[0].0]), OK);
    assert_eq!(relay.look(&DOOR, &OWNER), [a_box(4)]);
    assert_eq!(relay.say("confirm", &[&DOOR, &OWNER, &[0], &waiting[0].0, &waiting[1].0]), OK);
    assert!(relay.look(&DOOR, &OWNER).is_empty());

    assert_eq!(relay.say("close", &[&DOOR, &GUEST]), GONE);
    assert_eq!(relay.say("close", &[&DOOR, &OWNER]), OK);
    assert_eq!(relay.say("collect", &[&DOOR, &GUEST]), GONE);
}

#[test]
fn ten_knocks_at_once_give_one_winner() {
    let folder = Folder::new();
    let relay = Relay::start(folder.now());
    for round in 0..20 {
        let door = [100 + round; 16];
        assert_eq!(relay.say("make", &[&door, &OWNER, KEYS]), OK);
        let together = Barrier::new(10);
        let answers: Vec<u8> = thread::scope(|scope| {
            let knocks: Vec<_> = (0..10u8)
                .map(|i| {
                    let (relay, together) = (&relay, &together);
                    scope.spawn(move || {
                        let knock = a_box(u32::from(i));
                        together.wait();
                        relay.say("knock", &[&door, &[200 + i; 32], &knock])
                    })
                })
                .collect();
            knocks.into_iter().map(|knock| knock.join().unwrap()).collect()
        });
        let winner = answers.iter().position(|how| *how == OK).unwrap();
        assert!(answers.iter().enumerate().all(|(i, how)| i == winner || *how == GONE));
        // The box waiting is the winner's, and only the winner can look.
        assert_eq!(relay.look(&door, &OWNER), [a_box(winner as u32)]);
        for i in 0..10u8 {
            let how = relay.ask("collect", &[&door, &[200 + i; 32]]).0;
            assert_eq!(how, if usize::from(i) == winner { OK } else { GONE });
        }
    }
}

#[test]
fn a_real_guest_gets_in_after_junk() {
    let folder = Folder::new();
    let relay = Relay::start(folder.now());
    assert_eq!(relay.say("make", &[&DOOR, &OWNER, KEYS]), OK);
    for i in 0..3u8 {
        assert_eq!(relay.say("knock", &[&DOOR, &[50 + i; 32], &a_box(u32::from(i))]), OK);
        assert_eq!(relay.say("knock", &[&DOOR, &GUEST, &a_box(9)]), GONE);
        let junk = relay.collect(&DOOR, &OWNER).1[0].0;
        assert_eq!(relay.say("reopen", &[&DOOR, &OWNER, &junk, KEYS]), OK);
    }
    assert_eq!(relay.ask("keys", &[&DOOR]), (OK, KEYS.to_vec()));
    assert_eq!(relay.say("knock", &[&DOOR, &GUEST, &a_box(9)]), OK);
    assert_eq!(relay.look(&DOOR, &OWNER), [a_box(9)]);
}

#[test]
fn every_dead_door_gives_the_same_answer_down_to_the_byte() {
    let folder = Folder::new();
    let (used, shut, expired, never) = ([1; 16], [2; 16], [3; 16], [4; 16]);
    let mut store = Store::open(&folder.file(), ROOMY, today() - 90).unwrap();
    store.make(&expired, &OWNER, KEYS, today() - 90).unwrap();
    store.tidy(today()).unwrap();
    open_chat(&mut store, &used);
    open_chat(&mut store, &shut);
    store.close(&shut, &OWNER).unwrap();
    let relay = Relay::start(store);

    let (stranger, print, locked) = ([9; 32], [0; 32], a_box(1));
    let requests: [(&str, &[&[u8]]); 8] = [
        ("keys", &[]),
        ("knock", &[&stranger, &locked]),
        ("approve", &[&stranger, &locked]),
        ("reopen", &[&stranger, &print, KEYS]),
        ("send", &[&stranger, &locked]),
        ("collect", &[&stranger]),
        ("confirm", &[&stranger, &[0], &print]),
        ("close", &[&stranger]),
    ];
    let mut all = Vec::new();
    for (request, rest) in requests {
        for door in [used, shut, expired, never] {
            let reply = raw(relay.at, &post(request, &[&door, &rest.concat()[..]].concat()));
            let (head, body) = split(&reply);
            assert_eq!(body, [GONE], "{request}");
            // The time of day is the only thing that may differ.
            let head: Vec<_> = head.lines().filter(|line| !line.starts_with("date:")).collect();
            all.push(head.join("\n"));
        }
    }
    assert!(all.iter().all(|head| *head == all[0]), "{all:#?}");
}

#[test]
fn a_lost_reply_or_a_cut_line_loses_and_repeats_nothing() {
    let folder = Folder::new();
    let relay = chatting(&folder);
    let whole = post("send", &[&DOOR[..], &GUEST, &a_box(1)].concat());

    // Cut off partway: nothing is kept.
    let mut line = TcpStream::connect(relay.at).unwrap();
    line.write_all(&whole[..whole.len() - 100]).unwrap();
    line.shutdown(Shutdown::Write).unwrap();
    let _ = line.read_to_end(&mut Vec::new());
    drop(line);
    assert!(relay.look(&DOOR, &OWNER).is_empty());

    // Sent in full, but the sender never hears back, and tries again.
    for _ in 0..3 {
        let mut line = TcpStream::connect(relay.at).unwrap();
        line.write_all(&whole).unwrap();
        drop(line);
    }
    assert_eq!(relay.say("send", &[&DOOR, &GUEST, &a_box(1)]), OK);
    assert_eq!(relay.look(&DOOR, &OWNER), [a_box(1)]);
}

#[test]
fn the_wrong_size_is_refused_whether_or_not_the_door_is_real() {
    let folder = Folder::new();
    let relay = chatting(&folder);
    let keys = vec![1; MAX_KEYS + 1];
    let (short, print) = (vec![1; BOX - 1], [0; 32]);
    for door in [DOOR, [77; 16]] {
        let wrong: [(&str, &[&[u8]]); 14] = [
            ("make", &[&door, &OWNER]),
            ("make", &[&door, &OWNER, &keys]),
            ("keys", &[]),
            ("keys", &[&door, &[0]]),
            ("keys", &[&door[1..]]),
            ("knock", &[&door, &GUEST, &short]),
            ("approve", &[&door, &OWNER, &short]),
            ("send", &[&door, &GUEST]),
            ("send", &[&door, &GUEST, &short]),
            ("collect", &[&door, &GUEST[1..]]),
            ("collect", &[&door, &GUEST, &[0]]),
            ("confirm", &[&door, &GUEST]),
            ("confirm", &[&door, &GUEST, &[0], &print[1..]]),
            ("close", &[&door, &OWNER, &[0]]),
        ];
        for (i, (request, parts)) in wrong.iter().enumerate() {
            assert_eq!(relay.say(request, parts), BAD_SIZE, "case {i}");
        }
        assert_eq!(relay.say("reopen", &[&door, &OWNER, &print]), BAD_SIZE);
        // Neither yes nor no.
        assert_eq!(relay.say("confirm", &[&door, &GUEST, &[2]]), BAD_SIZE);
    }
    // Bigger than any request can be, so it's turned away unread.
    let reply = raw(relay.at, &post("send", &[&DOOR[..], &GUEST, &a_box(1), &[0]].concat()));
    assert!(split(&reply).0.starts_with("HTTP/1.1 413 "));
    assert!(relay.look(&DOOR, &OWNER).is_empty());
}

#[test]
fn full_lists_and_expired_boxes_are_said_out_loud() {
    let folder = Folder::new();
    let mut store = Store::open(&folder.file(), ROOMY, today() - 7).unwrap();
    open_chat(&mut store, &DOOR);
    store.send(&DOOR, &GUEST, &a_box(500), today() - 7).unwrap();
    store.tidy(today()).unwrap();
    for i in 0..MAX_WAITING {
        store.send(&DOOR, &GUEST, &a_box(i), today()).unwrap();
    }
    let relay = Relay::start(store);
    assert_eq!(relay.say("send", &[&DOOR, &GUEST, &a_box(999)]), FULL);
    let (expired, waiting) = relay.collect(&DOOR, &OWNER);
    assert_eq!((expired, waiting.len()), (true, 200));
    // All 200 fit in one confirmation.
    let prints: Vec<u8> = waiting.iter().flat_map(|one| one.0).collect();
    assert_eq!(relay.say("confirm", &[&DOOR, &OWNER, &[1], &prints]), OK);
    assert_eq!(relay.collect(&DOOR, &OWNER), (false, Vec::new()));
}

#[test]
fn a_full_relay_says_so() {
    let folder = Folder::new();
    let relay = Relay::start(Store::open(&folder.file(), 1, today()).unwrap());
    assert_eq!(relay.say("make", &[&DOOR, &OWNER, KEYS]), NO_ROOM);
}

#[test]
fn only_the_listed_requests_work() {
    let folder = Folder::new();
    let relay = chatting(&folder);
    let status = |bytes: &[u8]| split(&raw(relay.at, bytes)).0[9..12].to_string();
    for (method, path, expected) in [
        ("GET", "/", "404"),
        ("GET", "/v1/collect", "405"),
        // Lets no other website ask on a visitor's behalf.
        ("OPTIONS", "/v1/collect", "405"),
        ("POST", "/v1/list", "404"),
        ("POST", "/v2/collect", "404"),
    ] {
        let ask = format!("{method} {path} HTTP/1.1\r\nHost: relay\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        assert_eq!(status(ask.as_bytes()), expected, "{method} {path}");
    }
}

#[test]
fn answers_are_never_kept_by_a_browser() {
    let folder = Folder::new();
    let relay = chatting(&folder);
    let reply = raw(relay.at, &post("collect", &[&DOOR[..], &OWNER].concat()));
    assert!(split(&reply).0.contains("cache-control: no-store"));
}

#[test]
fn the_log_is_emptied_without_anyone_asking() {
    let folder = Folder::new();
    let mut store = folder.now();
    open_chat(&mut store, &DOOR);
    let relay = Relay::tidying(store, Duration::from_millis(100));
    assert_eq!(relay.say("send", &[&DOOR, &GUEST, &a_box(1)]), OK);
    let print = relay.collect(&DOOR, &OWNER).1[0].0;
    assert_eq!(relay.say("confirm", &[&DOOR, &OWNER, &[0], &print]), OK);

    let started = Instant::now();
    while fs::metadata(folder.file().with_extension("db-wal")).unwrap().len() > 0 {
        assert!(started.elapsed() < Duration::from_secs(5), "the log was never emptied");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!a_box(1).chunks_exact(64).any(|piece| has(&folder.bytes(), piece)));
}

/// The real program, killed when the test ends.
struct Program(Child, BufReader<std::process::ChildStdout>);

impl Program {
    fn start(folder: &Folder) -> (Self, std::net::SocketAddr) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_side-door-relay"))
            .args([folder.file().as_os_str(), "0".as_ref()])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        said.read_line(&mut line).unwrap();
        let at = line.trim().strip_prefix("Listening on ").unwrap().parse().unwrap();
        (Program(child, said), at)
    }

    /// Stops it dead, and gives back whatever else it printed.
    fn kill(mut self) -> Vec<u8> {
        self.0.kill().unwrap();
        let mut rest = Vec::new();
        self.1.read_to_end(&mut rest).unwrap();
        rest
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_real_program_keeps_boxes_through_a_kill_and_prints_nothing() {
    let folder = Folder::new();
    let (program, at) = Program::start(&folder);
    assert!(at.ip().is_loopback());
    assert_eq!(ask(at, "make", &[&DOOR, &OWNER, KEYS]).0, OK);
    assert_eq!(ask(at, "knock", &[&DOOR, &GUEST, &a_box(1)]).0, OK);
    assert!(program.kill().is_empty());

    let (program, at) = Program::start(&folder);
    let (how, rest) = ask(at, "collect", &[&DOOR, &OWNER]);
    assert_eq!((how, &rest[33..]), (OK, &a_box(1)[..]));
    assert!(program.kill().is_empty());
}
