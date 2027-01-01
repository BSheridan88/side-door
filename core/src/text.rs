//! Turns bytes into text that is safe in a web address, and back (base64url
//! without padding, RFC 4648). This is spelling, not locking.

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn write(bytes: &[u8]) -> String {
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - three.len()));
        for i in 0..=three.len() {
            out.push(LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

/// Only accepts exactly `N` bytes, spelled the one way `write` spells them.
pub fn read<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut bytes = Vec::with_capacity(N + 2);
    let (mut n, mut bits) = (0u32, 0);
    for letter in text.bytes() {
        let value = LETTERS.iter().position(|l| *l == letter)? as u32;
        n = (n << 6 | value) & 0xffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((n >> bits) as u8);
        }
    }
    let bytes: [u8; N] = bytes.try_into().ok()?;
    (write(&bytes) == text).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_standard() {
        // From RFC 4648, with the padding left off.
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(write(bytes.as_bytes()), text);
        }
        assert_eq!(write(&[0xfb, 0xff, 0xfe]), "-__-");
        assert_eq!(read::<6>("Zm9vYmFy").unwrap(), *b"foobar");
        assert_eq!(read::<3>("-__-").unwrap(), [0xfb, 0xff, 0xfe]);
    }

    #[test]
    fn every_byte_survives() {
        for b in 0..=255u8 {
            let bytes = [b, !b, b ^ 0x5a, b.wrapping_mul(7)];
            assert_eq!(read::<4>(&write(&bytes)), Some(bytes));
        }
    }

    #[test]
    fn only_one_spelling_is_accepted() {
        assert_eq!(read::<1>("Zg"), Some(*b"f"));
        for bad in ["Zh", "Zg==", "Zg ", " Zg", "Z", "Zg\n", "ZgA", "+/", ""] {
            assert_eq!(read::<1>(bad), None, "{bad:?}");
        }
    }
}
