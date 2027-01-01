//! What an app does around every send, in one call: lock, save, then send.
#![allow(dead_code)]
use side_door_core::{Chat, Error, Knock};

const KEY: [u8; 32] = [7; 32];

pub trait Send {
    /// Everything that goes to the relay, in order.
    fn send(&mut self, text: &str, now: u64) -> Result<Vec<Vec<u8>>, Error>;
}

impl Send for Chat {
    fn send(&mut self, text: &str, now: u64) -> Result<Vec<Vec<u8>>, Error> {
        self.lock(text, now)?;
        take(self)
    }
}

pub trait LetIn {
    /// The chat, and the answer that goes to the relay.
    fn let_in(self) -> Result<(Chat, Vec<u8>), Error>;
}

impl LetIn for Knock {
    fn let_in(self) -> Result<(Chat, Vec<u8>), Error> {
        let mut chat = self.approve()?;
        let mut boxes = take(&mut chat)?;
        assert_eq!(boxes.len(), 1);
        Ok((chat, boxes.remove(0)))
    }
}

fn take(chat: &mut Chat) -> Result<Vec<Vec<u8>>, Error> {
    let saved = chat.save(&KEY)?;
    chat.written(saved.mark);
    let boxes = chat.unsent().to_vec();
    for locked in &boxes {
        chat.delivered(locked);
    }
    Ok(boxes)
}
