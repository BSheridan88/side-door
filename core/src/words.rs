//! Six words both people can read out to check nobody is between them.
//!
//! They come from the whole start of the chat: the version, the door, the
//! owner's public keys, the guest's signing key, and a value from the library
//! that depends on everything both sides put in.

use crate::{link::Fingerprint, mls, Error};

pub type Words = [&'static str; 6];

/// 2,048 everyday words, so each one is worth 11 bits and six are worth 66.
/// No two are one letter apart. Any change to the list needs a new chat
/// version, or two people could see different words in a good chat.
const LIST: &str = include_str!("words.txt");

/// `link` covers the version, the door and the owner's keys.
pub fn words(link: &Fingerprint, guest: &[u8; 32], start: &[u8; 48]) -> Result<Words, Error> {
    let covered = [b"Side Door matching words".as_slice(), link, guest, start].concat();
    let hash = mls::sha256(&covered)?;
    let bit = |at: usize| (hash[at / 8] >> (7 - at % 8)) as usize & 1;
    let mut words = [""; 6];
    for (i, word) in words.iter_mut().enumerate() {
        let number = (i * 11..i * 11 + 11).fold(0, |number, at| number * 2 + bit(at));
        *word = LIST.lines().nth(number).ok_or(Error::Failed)?;
    }
    Ok(words)
}

/// Finds saved words in the list again.
pub fn read(saved: &str) -> Result<Words, Error> {
    let mut words = [""; 6];
    let mut from = saved.split(' ');
    for word in &mut words {
        let saved = from.next().ok_or(Error::Broken)?;
        *word = LIST.lines().find(|word| *word == saved).ok_or(Error::Broken)?;
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::fingerprint;

    #[test]
    fn changing_anything_changes_the_words() {
        let (door, keys, guest, start) = ([1; 16], [1, 2, 3, 4], [5; 32], [6; 48]);
        let print = fingerprint(&door, &keys).unwrap();
        let good = words(&print, &guest, &start).unwrap();
        assert_eq!(words(&print, &guest, &start).unwrap(), good);

        for i in 0..16 {
            let mut door = door;
            door[i] ^= 1;
            assert_ne!(words(&fingerprint(&door, &keys).unwrap(), &guest, &start).unwrap(), good);
        }
        // The first byte of the keys is the version.
        for i in 0..4 {
            let mut keys = keys;
            keys[i] ^= 1;
            assert_ne!(words(&fingerprint(&door, &keys).unwrap(), &guest, &start).unwrap(), good);
        }
        for i in 0..32 {
            let mut guest = guest;
            guest[i] ^= 1;
            assert_ne!(words(&print, &guest, &start).unwrap(), good);
        }
        for i in 0..48 {
            let mut start = start;
            start[i] ^= 1;
            assert_ne!(words(&print, &guest, &start).unwrap(), good);
        }
    }

    #[test]
    fn the_words_match_a_separate_calculation() {
        // Worked out with Python, not with this code.
        let expected = ["rubber", "nomad", "proper", "overcoat", "cousin", "derby"];
        assert_eq!(words(&[1; 32], &[2; 32], &[3; 48]).unwrap(), expected);
    }

    #[test]
    fn the_list_never_changes() {
        let hash = mls::sha256(LIST.as_bytes()).unwrap();
        let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hex, "d460b73d511f92569341714a869c8550e236e821b1549413be8e60c95d29e51a");
    }

    #[test]
    fn the_list_is_easy_to_read_out() {
        let list: Vec<&str> = LIST.lines().collect();
        assert_eq!(list.len(), 2048);
        assert!(list.is_sorted_by(|a, b| a < b), "sorted, with no repeats");
        for word in &list {
            assert!((4..=9).contains(&word.len()), "{word}");
            assert!(word.bytes().all(|c| c.is_ascii_lowercase()), "{word}");
        }
        for (i, a) in list.iter().enumerate() {
            for b in &list[i + 1..] {
                assert!(!one_letter_apart(a, b), "{a} and {b}");
            }
        }
    }

    /// One letter changed, added or left out.
    fn one_letter_apart(a: &str, b: &str) -> bool {
        let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        if b.len() - a.len() > 1 {
            return false;
        }
        let same = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
        let skip = (a.len() == b.len()) as usize;
        a.get(same + skip..).unwrap_or("") == &b[same + 1..]
    }
}
