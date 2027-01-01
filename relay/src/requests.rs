//! How the app and the guest page reach the storage.
//!
//! Every request is a POST to `/v1/<name>` with everything in the body, because
//! web addresses end up in logs. A body is its pieces one after another, with no
//! gaps. Every piece but the last has a fixed size.
//!
//! | Request | Body | Comes back |
//! |---|---|---|
//! | make | door, owner's pass key, public keys | |
//! | keys | door | the public keys |
//! | knock | door, guest's pass key, box | |
//! | reopen | door, owner's pass key, print of the junk knock, public keys | |
//! | approve | door, owner's pass key, box | |
//! | send | door, pass key, box | |
//! | collect | door, pass key | 1 if some expired, or 0. Then each box's print and the box |
//! | confirm | door, pass key, 1 if told that some expired, or 0. Then prints | |
//! | close | door, owner's pass key | |
//!
//! The first byte that comes back says how it went, from `outcome`. It isn't left
//! to the web status, so that an error page from something in between can never
//! look like a closed door.

use std::{
    io,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::header::CACHE_CONTROL,
    response::IntoResponse,
    routing::post,
    Router,
};
use tokio::{net::TcpListener, task::spawn_blocking, time};

use crate::{Door, Error, Pass, Store, BOX};

/// The biggest body any request needs: a door, a pass key and a box.
const MAX_BODY: usize = 16 + 32 + BOX;

type Shared = Arc<Mutex<Store>>;
type Work = fn(&mut Store, &[u8], u32) -> Result<Vec<u8>, Error>;

const REQUESTS: [(&str, Work); 9] = [
    ("/v1/make", make),
    ("/v1/keys", keys),
    ("/v1/knock", knock),
    ("/v1/reopen", reopen),
    ("/v1/approve", approve),
    ("/v1/send", send),
    ("/v1/collect", collect),
    ("/v1/confirm", confirm),
    ("/v1/close", close),
];

/// Answers requests until something breaks. Also tidies the storage this often,
/// which must be at least once a minute.
pub async fn serve(listener: TcpListener, store: Store, tidy_every: Duration) -> io::Result<()> {
    let store = Arc::new(Mutex::new(store));
    tokio::spawn(keep_tidy(store.clone(), tidy_every));
    let mut router = Router::new();
    for (path, work) in REQUESTS {
        let answer = move |State(store): State<Shared>, body: Bytes| answer(store, work, body);
        router = router.route(path, post(answer));
    }
    axum::serve(listener, router.layer(DefaultBodyLimit::max(MAX_BODY)).with_state(store)).await
}

/// Whole days since 1970.
pub fn today() -> u32 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (since.as_secs() / (24 * 60 * 60)) as u32
}

async fn answer(store: Shared, work: Work, body: Bytes) -> impl IntoResponse {
    let done = with(store, move |store| work(store, &body, today())).await;
    let reply = match done {
        Ok(rest) => [&[0], &rest[..]].concat(),
        Err(error) => vec![outcome(error)],
    };
    ([(CACHE_CONTROL, "no-store")], reply)
}

/// The first byte of an answer. 0 means it worked.
fn outcome(error: Error) -> u8 {
    match error {
        Error::Gone => 1,
        Error::NotYet => 2,
        Error::Full => 3,
        Error::NoRoom => 4,
        Error::BadSize => 5,
        Error::Failed => 6,
    }
}

async fn keep_tidy(store: Shared, every: Duration) {
    let mut clock = time::interval(every);
    loop {
        clock.tick().await;
        if with(store.clone(), |store| store.tidy(today())).await.is_err() {
            eprintln!("Tidying the storage failed. Trying again soon.");
        }
    }
}

/// Uses the storage, one request at a time. Saving waits for the disk, so it
/// stays off the threads that handle connections. Once started, it finishes even
/// if the one who asked is gone.
async fn with<T: Send + 'static>(
    store: Shared,
    work: impl FnOnce(&mut Store) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    // A crash halfway through a change undoes it, so the storage is still good.
    spawn_blocking(move || work(&mut store.lock().unwrap_or_else(PoisonError::into_inner)))
        .await
        .unwrap_or(Err(Error::Failed))
}

fn make(store: &mut Store, body: &[u8], today: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, keys) = who(body)?;
    store.make(door, pass, keys, today).map(nothing)
}

fn keys(store: &mut Store, body: &[u8], _: u32) -> Result<Vec<u8>, Error> {
    let (door, rest) = take(body)?;
    end(rest)?;
    store.keys(door)
}

fn knock(store: &mut Store, body: &[u8], today: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, knock) = who(body)?;
    store.knock(door, pass, knock, today).map(nothing)
}

fn reopen(store: &mut Store, body: &[u8], today: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, rest) = who(body)?;
    let (junk, keys) = take(rest)?;
    store.reopen(door, pass, keys, junk, today).map(nothing)
}

fn approve(store: &mut Store, body: &[u8], today: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, answer) = who(body)?;
    store.approve(door, pass, answer, today).map(nothing)
}

fn send(store: &mut Store, body: &[u8], today: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, locked) = who(body)?;
    store.send(door, pass, locked, today).map(nothing)
}

fn collect(store: &mut Store, body: &[u8], _: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, rest) = who(body)?;
    end(rest)?;
    let waiting = store.collect(door, pass)?;
    let mut reply = Vec::with_capacity(1 + waiting.boxes.len() * (32 + BOX));
    reply.push(waiting.expired.into());
    for one in &waiting.boxes {
        reply.extend_from_slice(&one.print);
        reply.extend_from_slice(&one.bytes);
    }
    Ok(reply)
}

fn confirm(store: &mut Store, body: &[u8], _: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, rest) = who(body)?;
    let (told, rest) = match rest.split_first() {
        Some((told @ 0..=1, rest)) => (*told == 1, rest),
        _ => return Err(Error::BadSize),
    };
    let (prints, rest) = rest.as_chunks();
    end(rest)?;
    store.confirm(door, pass, prints, told).map(nothing)
}

fn close(store: &mut Store, body: &[u8], _: u32) -> Result<Vec<u8>, Error> {
    let (door, pass, rest) = who(body)?;
    end(rest)?;
    store.close(door, pass).map(nothing)
}

/// The door, the pass key, and the rest.
fn who(body: &[u8]) -> Result<(&Door, &Pass, &[u8]), Error> {
    let (door, rest) = take(body)?;
    let (pass, rest) = take(rest)?;
    Ok((door, pass, rest))
}

fn take<const N: usize>(body: &[u8]) -> Result<(&[u8; N], &[u8]), Error> {
    body.split_first_chunk().ok_or(Error::BadSize)
}

fn end(rest: &[u8]) -> Result<(), Error> {
    if rest.is_empty() { Ok(()) } else { Err(Error::BadSize) }
}

fn nothing(_: ()) -> Vec<u8> {
    Vec::new()
}
