//! A relay on this computer, and the plainest possible way to talk to it.
#![allow(dead_code)]
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

use side_door_relay::{serve, Door, Pass, Print, Store, BOX};
use tokio::{net::TcpListener, runtime::Runtime};

pub const OK: u8 = 0;
pub const GONE: u8 = 1;
pub const NOT_YET: u8 = 2;
pub const FULL: u8 = 3;
pub const NO_ROOM: u8 = 4;
pub const BAD_SIZE: u8 = 5;

/// Stops when it's dropped.
pub struct Relay {
    pub at: SocketAddr,
    _running: Runtime,
}

impl Relay {
    pub fn start(store: Store) -> Self {
        Relay::tidying(store, Duration::from_secs(3600))
    }

    pub fn tidying(store: Store, every: Duration) -> Self {
        let running = Runtime::new().unwrap();
        let listener = running.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let at = listener.local_addr().unwrap();
        running.spawn(serve(listener, store, every));
        Relay { at, _running: running }
    }

    /// The first byte of the answer says how it went. The rest is what came back.
    pub fn ask(&self, request: &str, parts: &[&[u8]]) -> (u8, Vec<u8>) {
        ask(self.at, request, parts)
    }

    pub fn say(&self, request: &str, parts: &[&[u8]]) -> u8 {
        let (how, rest) = self.ask(request, parts);
        assert!(rest.is_empty());
        how
    }

    pub fn collect(&self, door: &Door, pass: &Pass) -> (bool, Vec<(Print, Vec<u8>)>) {
        let (how, rest) = self.ask("collect", &[door, pass]);
        assert_eq!(how, OK);
        let (expired, boxes) = rest.split_first().unwrap();
        assert_eq!(boxes.len() % (32 + BOX), 0);
        let boxes = boxes
            .chunks_exact(32 + BOX)
            .map(|one| (one[..32].try_into().unwrap(), one[32..].to_vec()))
            .collect();
        (*expired == 1, boxes)
    }

    /// Just the boxes.
    pub fn look(&self, door: &Door, pass: &Pass) -> Vec<Vec<u8>> {
        self.collect(door, pass).1.into_iter().map(|one| one.1).collect()
    }
}

pub fn ask(at: SocketAddr, request: &str, parts: &[&[u8]]) -> (u8, Vec<u8>) {
    let reply = raw(at, &post(request, &parts.concat()));
    let (head, body) = split(&reply);
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    let (how, rest) = body.split_first().unwrap();
    (*how, rest.to_vec())
}

pub fn post(request: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "POST /v1/{request} HTTP/1.1\r\nHost: relay\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

/// Sends these bytes and reads until the relay hangs up.
pub fn raw(at: SocketAddr, bytes: &[u8]) -> Vec<u8> {
    let mut line = TcpStream::connect(at).unwrap();
    line.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    line.write_all(bytes).unwrap();
    let mut reply = Vec::new();
    line.read_to_end(&mut reply).unwrap();
    reply
}

pub fn split(reply: &[u8]) -> (String, &[u8]) {
    let end = reply.windows(4).position(|window| window == b"\r\n\r\n").unwrap();
    (String::from_utf8(reply[..end].to_vec()).unwrap(), &reply[end + 4..])
}
