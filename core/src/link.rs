//! What a link says: `https://site/#1.<door>.<fingerprint>`.
//!
//! Browsers don't send the part after the `#` to any server. The fingerprint
//! covers the owner's public keys, which are too big for a link. The relay
//! holds those, and the guest checks them against the fingerprint.

use std::net::Ipv4Addr;

use crate::{mls, text, Error, CHAT_VERSION};

pub type Door = [u8; 16];
pub type Fingerprint = [u8; 32];

/// Covers the version, the door and every byte of the keys.
pub fn fingerprint(door: &Door, keys: &[u8]) -> Result<Fingerprint, Error> {
    let covered = [b"Side Door link keys".as_slice(), &[CHAT_VERSION], door, keys].concat();
    mls::sha256(&covered)
}

pub fn write(site: &str, door: &Door, print: &Fingerprint) -> Result<String, Error> {
    let site = site.strip_suffix('/').unwrap_or(site);
    if !good_site(site) {
        return Err(Error::Broken);
    }
    let (door, print) = (text::write(door), text::write(print));
    Ok(format!("{site}/#{CHAT_VERSION}.{door}.{print}"))
}

pub fn read(link: &str) -> Result<(Door, Fingerprint), Error> {
    let (_, secret) = link.split_once('#').ok_or(Error::Broken)?;
    let (version, rest) = secret.split_once('.').ok_or(Error::Broken)?;
    if version.is_empty() || !version.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Error::Broken);
    }
    if version != CHAT_VERSION.to_string() {
        return Err(Error::WrongVersion);
    }
    let (door, print) = rest.split_once('.').ok_or(Error::Broken)?;
    Ok((
        text::read(door).ok_or(Error::Broken)?,
        text::read(print).ok_or(Error::Broken)?,
    ))
}

/// The site must use https, except on this computer or the home network,
/// where the guest page gets tested.
fn good_site(site: &str) -> bool {
    let (home_only, host) = match (site.strip_prefix("https://"), site.strip_prefix("http://")) {
        (Some(host), _) => (false, host),
        (_, Some(host)) => (true, host),
        _ => return false,
    };
    let name = host.split_once(':').map_or(host, |(name, _)| name);
    let at_home = || name.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback() || ip.is_private());
    !name.is_empty()
        && host.bytes().all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c))
        && (!home_only || at_home())
}
