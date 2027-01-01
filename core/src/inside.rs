//! What goes inside a locked message. The first byte says what kind it is, so
//! one kind can never pass for another.

use crate::{link::Door, Error, MAX_NAME, MAX_TEXT};

const KNOCK: u8 = 1;
const COME_IN: u8 = 2;
const TEXT: u8 = 3;

/// Who a message is from and to, and at which door. The library ties these
/// together as well. Saying it inside and checking it is a second lock against
/// passing off someone else's keys.
#[derive(Clone, PartialEq, Eq)]
pub struct Between {
    pub door: Door,
    pub from: Vec<u8>,
    pub to: Vec<u8>,
}

impl Between {
    fn write(&self) -> Vec<u8> {
        [&self.door[..], &self.from, &self.to].concat()
    }

    fn strip<'a>(&self, kind: u8, bytes: &'a [u8]) -> Result<&'a [u8], Error> {
        let rest = bytes.strip_prefix(&[kind]).ok_or(Error::Refused)?;
        rest.strip_prefix(&self.write()[..]).ok_or(Error::Refused)
    }
}

pub fn knock(between: &Between, name: &str, text: &str) -> Result<Vec<u8>, Error> {
    check(name, text)?;
    let length = [name.len() as u8];
    Ok([&[KNOCK], &between.write()[..], &length, name.as_bytes(), text.as_bytes()].concat())
}

/// Gives back the name and the message. A changed app could send anything, so
/// the same limits are checked again here.
pub fn read_knock(between: &Between, bytes: &[u8]) -> Result<(String, String), Error> {
    let rest = between.strip(KNOCK, bytes)?;
    let (length, rest) = rest.split_first().ok_or(Error::Refused)?;
    let (name, text) = rest.split_at_checked(*length as usize).ok_or(Error::Refused)?;
    let name = std::str::from_utf8(name).or(Err(Error::Refused))?;
    let text = std::str::from_utf8(text).or(Err(Error::Refused))?;
    check(name, text).or(Err(Error::Refused))?;
    Ok((name.into(), text.into()))
}

pub fn come_in(between: &Between) -> Vec<u8> {
    [&[COME_IN], &between.write()[..]].concat()
}

pub fn read_come_in(between: &Between, bytes: &[u8]) -> Result<(), Error> {
    match between.strip(COME_IN, bytes)? {
        [] => Ok(()),
        _ => Err(Error::Refused),
    }
}

pub fn text(text: &[u8]) -> Vec<u8> {
    [&[TEXT], text].concat()
}

pub fn read_text(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    bytes.strip_prefix(&[TEXT]).map(<[u8]>::to_vec).ok_or(Error::Refused)
}

fn check(name: &str, text: &str) -> Result<(), Error> {
    if name.len() > MAX_NAME || text.len() > MAX_TEXT {
        return Err(Error::TooLong);
    }
    if name.chars().any(tricky) || name.chars().all(|c| c.is_whitespace() || joins(c)) {
        return Err(Error::BadName);
    }
    Ok(())
}

/// Characters that start a new line, hide, or flip the order of letters.
fn tricky(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{200b}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Invisible on their own, but some languages and emoji need them.
fn joins(c: char) -> bool {
    matches!(c, '\u{200c}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}')
}
