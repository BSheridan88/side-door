//! Runs the relay: `side-door-relay <file> [port]`.
//!
//! It only answers this computer. It never prints who asks, or for what.

use std::{env, error::Error, net::Ipv4Addr, path::Path, time::Duration};

use side_door_relay::{serve, today, Store};
use tokio::{net::TcpListener, runtime::Runtime};

const PORT: u16 = 4417;
/// No new doors once the file holds 2 GB. Open chats go on past it.
const LIMIT: u64 = 2 << 30;
const TIDY_EVERY: Duration = Duration::from_secs(30);

fn main() -> Result<(), Box<dyn Error>> {
    let mut given = env::args_os().skip(1);
    let file = given.next().ok_or("Say which file to keep the boxes in.")?;
    let port = match given.next() {
        Some(port) => port.to_str().and_then(|port| port.parse().ok()).ok_or("That's not a port.")?,
        None => PORT,
    };
    let store = Store::open(Path::new(&file), LIMIT, today())?;
    Runtime::new()?.block_on(async {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        println!("Listening on {}", listener.local_addr()?);
        serve(listener, store, TIDY_EVERY).await?;
        Ok(())
    })
}
