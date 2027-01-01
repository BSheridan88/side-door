//! The only file that talks to the encryption library (OpenMLS).
//! Nothing from the library may appear in what this file hands out.

use openmls::prelude::{tls_codec::*, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::{OpenMlsRustCrypto, RustCrypto};
use openmls_traits::{
    random::OpenMlsRand,
    types::{AeadType, HashType},
};

use crate::{
    save::{In, Out},
    Error, DAY,
};

/// X25519 and ML-KEM-768 together, so a chat stays shut if either one holds.
const SUITE: Ciphersuite = Ciphersuite::MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519;

/// Keys kept for messages that arrive late. The library's default of 5 loses
/// messages. Keeping more means old keys live a little longer.
const LATE_MESSAGES: u32 = 40;
/// The furthest one message may skip ahead.
const LONGEST_JUMP: u32 = 2000;
/// Past key periods kept, for messages already on their way at a key change.
const PAST_PERIODS: usize = 2;

/// How long a link's public keys are good for. The relay drops unused links
/// after 7 days. This is a second limit that doesn't depend on the relay.
const LINK_DAYS: u64 = 7;

/// What locking adds to anything from 64 to 16,383 bytes long.
pub const OVERHEAD: usize = 147;

pub struct Device {
    // The library's working memory. It never reaches the disk by itself: the
    // app saves a locked copy of it through `write`.
    library: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
}

impl Device {
    pub fn new() -> Result<Self, Error> {
        let library = OpenMlsRustCrypto::default();
        let signer = SignatureKeyPair::new(SUITE.signature_algorithm()).or(Err(Error::Failed))?;
        signer.store(library.storage()).or(Err(Error::Failed))?;
        Ok(Device { library, signer })
    }

    /// The library wants a name here. It's visible to the relay, so leave it empty.
    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(Vec::new()).into(),
            signature_key: self.signer.public().into(),
        }
    }

    /// Everything needed to carry on later, unlocked. Only for a locked save.
    pub fn write(&self, out: &mut Out) -> Result<(), Error> {
        out.bytes(self.signer.public());
        let values = self.library.storage().values.read().or(Err(Error::Failed))?;
        out.number(values.len() as u64);
        for (name, value) in values.iter() {
            out.bytes(name);
            out.bytes(value);
        }
        Ok(())
    }

    pub fn read(from: &mut In) -> Result<Self, Error> {
        let public = from.bytes()?;
        let library = OpenMlsRustCrypto::default();
        for _ in 0..from.number()? {
            let (name, value) = (from.bytes()?.to_vec(), from.bytes()?.to_vec());
            library.storage().values.write().or(Err(Error::Failed))?.insert(name, value);
        }
        let scheme = SUITE.signature_algorithm();
        let signer = SignatureKeyPair::read(library.storage(), public, scheme);
        Ok(Device { library, signer: signer.ok_or(Error::Broken)? })
    }

    pub fn public_keys(&self) -> Result<Vec<u8>, Error> {
        self.public_keys_for(link_dates(Lifetime::new(0).not_after()))
    }

    fn public_keys_for(&self, dates: Lifetime) -> Result<Vec<u8>, Error> {
        KeyPackage::builder()
            .key_package_lifetime(dates)
            .build(SUITE, &self.library, &self.signer, self.credential())
            .or(Err(Error::Failed))?
            .key_package()
            .tls_serialize_detached()
            .or(Err(Error::Failed))
    }

    pub fn start(self, id: &[u8], owner_keys: &[u8]) -> Result<(Chat, Vec<u8>), Error> {
        let owner = KeyPackageIn::tls_deserialize_exact(owner_keys)
            .or(Err(Error::Broken))?
            .validate(self.library.crypto(), ProtocolVersion::Mls10)
            .or(Err(Error::Refused))?;
        if owner.ciphersuite() != SUITE {
            return Err(Error::Refused);
        }
        let mut group = MlsGroup::builder()
            .ciphersuite(SUITE)
            .with_group_id(GroupId::from_slice(id))
            .lifetime(link_dates(Lifetime::new(0).not_after()))
            .use_ratchet_tree_extension(true)
            .max_past_epochs(PAST_PERIODS)
            .sender_ratchet_configuration(ratchet())
            .build(&self.library, &self.signer, self.credential())
            .or(Err(Error::Failed))?;
        let (_, knock, _) = group
            .add_members(&self.library, &self.signer, &[owner])
            .or(Err(Error::Refused))?;
        group.merge_pending_commit(&self.library).or(Err(Error::Failed))?;
        let knock = knock.tls_serialize_detached().or(Err(Error::Failed))?;
        Ok((Chat { device: self, group }, knock))
    }

    /// Opens a knock, then lets `check` look at the chat before the one-time
    /// key is used up. Gives the keys back when either says no.
    pub fn join<T>(
        self,
        id: &[u8],
        knock: &[u8],
        check: impl FnOnce(&mut Chat) -> Result<T, Error>,
    ) -> Result<(Chat, T), (Self, Error)> {
        // The library throws the one-time key away before it knows whether the
        // knock is good, so junk could use up a link. Keep a copy to put back.
        let keys = self.library.storage().values.read().map(|values| values.clone()).ok();
        let Some(keys) = keys else {
            return Err((self, Error::Failed));
        };
        let (device, error) = match self.open_knock(id, knock) {
            Ok(group) => {
                let mut chat = Chat { device: self, group };
                match check(&mut chat) {
                    Ok(found) => return Ok((chat, found)),
                    Err(error) => (chat.device, error),
                }
            }
            Err(error) => (self, error),
        };
        if let Ok(mut values) = device.library.storage().values.write() {
            *values = keys;
        }
        Err((device, error))
    }

    fn open_knock(&self, id: &[u8], knock: &[u8]) -> Result<MlsGroup, Error> {
        let message = MlsMessageIn::tls_deserialize_exact(knock).or(Err(Error::Broken))?;
        let MlsMessageBodyIn::Welcome(welcome) = message.extract() else {
            return Err(Error::Refused);
        };
        let settings = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .max_past_epochs(PAST_PERIODS)
            .sender_ratchet_configuration(ratchet())
            .build();
        // The dates were for the guest. A knock may wait longer than the link
        // lasted, and the owner already knows their own keys.
        let group = StagedWelcome::build_from_welcome(&self.library, &settings, welcome)
            .or(Err(Error::Refused))?
            .skip_lifetime_validation()
            .build()
            .or(Err(Error::Refused))?
            .into_group(&self.library)
            .or(Err(Error::Refused))?;
        // Right door, right encryption, and exactly two people.
        if group.group_id().as_slice() != id
            || group.ciphersuite() != SUITE
            || group.members().count() != 2
        {
            return Err(Error::Refused);
        }
        Ok(group)
    }
}

pub struct Chat {
    device: Device,
    group: MlsGroup,
}

impl Chat {
    pub fn write(&self, out: &mut Out) -> Result<(), Error> {
        self.device.write(out)?;
        out.bytes(self.id());
        Ok(())
    }

    pub fn read(from: &mut In) -> Result<Self, Error> {
        let device = Device::read(from)?;
        let id = GroupId::from_slice(from.bytes()?);
        let group = MlsGroup::load(device.library.storage(), &id)
            .or(Err(Error::Broken))?
            .ok_or(Error::Broken)?;
        Ok(Chat { device, group })
    }

    pub fn id(&self) -> &[u8] {
        self.group.group_id().as_slice()
    }

    /// This side's public signing key, then the other side's.
    pub fn sides(&self) -> Result<(Vec<u8>, Vec<u8>), Error> {
        let me = self.group.own_leaf_index();
        let them = self.group.members().find(|m| m.index != me).ok_or(Error::Failed)?;
        Ok((self.device.signer.public().to_vec(), them.signature_key))
    }

    pub fn lock(&mut self, text: &[u8]) -> Result<Vec<u8>, Error> {
        self.group
            .create_message(&self.device.library, &self.device.signer, text)
            .or(Err(Error::Failed))?
            .tls_serialize_detached()
            .or(Err(Error::Failed))
    }

    pub fn open(&mut self, locked: &[u8]) -> Result<Vec<u8>, Error> {
        let message = MlsMessageIn::tls_deserialize_exact(locked).or(Err(Error::Broken))?;
        let message = message.try_into_protocol_message().or(Err(Error::Refused))?;
        if message.group_id() == self.group.group_id() && message.epoch() > self.group.epoch() {
            return Err(Error::KeysMissing);
        }
        // Everything arrives as an ordinary message, key changes included.
        if message.content_type() != ContentType::Application {
            return Err(Error::Refused);
        }
        let opened = self
            .group
            .process_message(&self.device.library, message)
            .or(Err(Error::Refused))?;
        match opened.into_content() {
            ProcessedMessageContent::ApplicationMessage(text) => Ok(text.into_bytes()),
            _ => Err(Error::Refused),
        }
    }

    /// Counts key changes, starting from 1.
    pub fn period(&self) -> u64 {
        self.group.epoch().as_u64()
    }

    /// The same on both sides only if everything about how the chat started is
    /// the same. Gone after the first key change.
    pub fn start_value(&self) -> Result<[u8; 48], Error> {
        if self.period() != 1 {
            return Err(Error::Failed);
        }
        self.group.epoch_authenticator().as_slice().try_into().or(Err(Error::Failed))
    }

    /// The guest starts the chat, so the guest is always first in it.
    pub fn is_owner(&self) -> bool {
        self.group.own_leaf_index().u32() != 0
    }

    /// Makes new keys, but keeps using the old ones until `use_new_keys`.
    pub fn make_new_keys(&mut self) -> Result<Vec<u8>, Error> {
        let (library, signer) = (&self.device.library, &self.device.signer);
        self.group
            .self_update(library, signer, LeafNodeParameters::default())
            .or(Err(Error::Failed))?
            .into_commit()
            .tls_serialize_detached()
            .or(Err(Error::Failed))
    }

    pub fn use_new_keys(&mut self) -> Result<(), Error> {
        self.group.merge_pending_commit(&self.device.library).or(Err(Error::Failed))
    }

    /// Takes the other side's new keys. It may change nothing else: not who is
    /// here, and not who they are.
    pub fn take_new_keys(&mut self, change: &[u8]) -> Result<(), Error> {
        let (_, them) = self.sides()?;
        let message = MlsMessageIn::tls_deserialize_exact(change)
            .or(Err(Error::Refused))?
            .try_into_protocol_message()
            .or(Err(Error::Refused))?;
        let opened = self
            .group
            .process_message(&self.device.library, message)
            .or(Err(Error::Refused))?;
        let ProcessedMessageContent::StagedCommitMessage(change) = opened.into_content() else {
            return Err(Error::Refused);
        };
        let same_person = change
            .update_path_leaf_node()
            .is_some_and(|leaf| leaf.signature_key().as_slice() == them);
        if !same_person || change.queued_proposals().next().is_some() {
            return Err(Error::Refused);
        }
        self.group
            .merge_staged_commit(&self.device.library, *change)
            .or(Err(Error::Failed))
    }
}

fn ratchet() -> SenderRatchetConfiguration {
    SenderRatchetConfiguration::new(LATE_MESSAGES, LONGEST_JUMP)
}

/// Whole days only. Exact times would tell the relay when a link was made.
/// One day of slack before, for clocks that are wrong.
fn link_dates(now: u64) -> Lifetime {
    let today = now - now % DAY;
    Lifetime::init(today - DAY, today + (LINK_DAYS + 1) * DAY)
}

/// Random bytes from the system's secure generator.
pub fn random<const N: usize>() -> Result<[u8; N], Error> {
    RustCrypto::default().random_array().or(Err(Error::Failed))
}

/// Locks a save with AES-256-GCM, under a key made for this one save from the
/// device's key and a fresh random salt.
pub fn lock_save(key: &[u8; 32], salt: &[u8; 32], label: &[u8], bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let once = key_for_one_save(key, salt, label)?;
    let (key, nonce) = once.as_slice().split_at(32);
    RustCrypto::default()
        .aead_encrypt(AeadType::Aes256Gcm, key, bytes, nonce, label)
        .or(Err(Error::Failed))
}

pub fn open_save(key: &[u8; 32], salt: &[u8; 32], label: &[u8], locked: &[u8]) -> Result<Vec<u8>, Error> {
    let once = key_for_one_save(key, salt, label)?;
    let (key, nonce) = once.as_slice().split_at(32);
    RustCrypto::default()
        .aead_decrypt(AeadType::Aes256Gcm, key, locked, nonce, label)
        .or(Err(Error::Refused))
}

/// 32 bytes of key, then a 12-byte nonce, by the standard HKDF recipe.
fn key_for_one_save(key: &[u8; 32], salt: &[u8; 32], label: &[u8]) -> Result<SecretVLBytes, Error> {
    let crypto = RustCrypto::default();
    let mixed = crypto.hkdf_extract(HashType::Sha2_256, salt, key).or(Err(Error::Failed))?;
    crypto
        .hkdf_expand(HashType::Sha2_256, mixed.as_slice(), label, 32 + 12)
        .or(Err(Error::Failed))
}

pub fn sha256(bytes: &[u8]) -> Result<[u8; 32], Error> {
    let hash = RustCrypto::default().hash(HashType::Sha2_256, bytes).or(Err(Error::Failed))?;
    hash.try_into().or(Err(Error::Failed))
}

#[cfg(test)]
impl Chat {
    pub fn people(&self) -> usize {
        self.group.members().count()
    }

    /// Differs whenever the keys do.
    pub fn lock_keys(&self) -> Vec<u8> {
        self.group.epoch_authenticator().as_slice().to_vec()
    }

    /// What a changed app might try.
    pub fn add_someone(&mut self) -> Result<Vec<u8>, Error> {
        let other = Device::new()?.public_keys()?;
        let other = KeyPackageIn::tls_deserialize_exact(other)
            .or(Err(Error::Broken))?
            .validate(self.device.library.crypto(), ProtocolVersion::Mls10)
            .or(Err(Error::Refused))?;
        let (library, signer) = (&self.device.library, &self.device.signer);
        let (change, ..) =
            self.group.add_members(library, signer, &[other]).or(Err(Error::Failed))?;
        change.tls_serialize_detached().or(Err(Error::Failed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &[u8] = b"made-up chat";

    fn now() -> u64 {
        Lifetime::new(0).not_after()
    }

    fn dates(keys: &[u8]) -> Lifetime {
        let keys = KeyPackageIn::tls_deserialize_exact(keys).unwrap();
        *keys.validate(&RustCrypto::default(), ProtocolVersion::Mls10).unwrap().life_time()
    }

    #[test]
    fn public_keys_hold_whole_days_only() {
        let dates = dates(&Device::new().unwrap().public_keys().unwrap());
        assert_eq!((dates.not_before() % DAY, dates.not_after() % DAY), (0, 0));
        // Two links made at different times on one day look the same.
        assert_eq!(link_dates(1_800_000_000), link_dates(1_800_000_000 + 60));
    }

    #[test]
    fn a_link_lasts_7_full_days_whatever_the_hour() {
        for hour in 0..24 {
            let made = 20_000 * DAY + hour * 3600;
            let dates = link_dates(made);
            assert!(dates.not_before() <= made - 3600);
            assert!(dates.not_after() >= made + 7 * DAY);
            assert!(dates.not_after() <= made + 8 * DAY);
        }
    }

    #[test]
    fn expired_and_future_keys_are_refused() {
        for (from, to) in [(now() - 9 * DAY, now() - 1), (now() + DAY, now() + 2 * DAY)] {
            let owner = Device::new().unwrap();
            let keys = owner.public_keys_for(Lifetime::init(from, to)).unwrap();
            assert_eq!(Device::new().unwrap().start(ID, &keys).err(), Some(Error::Refused));
        }
    }

    #[test]
    fn a_knock_can_wait_longer_than_the_link_lasted() {
        let owner = Device::new().unwrap();
        let keys = owner.public_keys_for(Lifetime::init(now() - DAY, now() + 2)).unwrap();
        let (_, knock) = Device::new().unwrap().start(ID, &keys).unwrap();
        // Watches the clock, because the web version can't sleep.
        let end = now() + 3;
        while now() < end {
            std::hint::spin_loop();
        }
        assert!(owner.join(ID, &knock, |_| Ok(())).is_ok());
    }

    #[test]
    fn the_library_refuses_changed_keys_by_itself() {
        // The fingerprint catches these first. This is the second lock.
        let keys = Device::new().unwrap().public_keys().unwrap();
        for i in (0..keys.len()).step_by(13) {
            let mut bad = keys.clone();
            bad[i] ^= 1;
            assert!(Device::new().unwrap().start(ID, &bad).is_err(), "byte {i}");
        }
    }

    #[test]
    fn a_knock_for_another_chat_is_refused() {
        let owner = Device::new().unwrap();
        let keys = owner.public_keys().unwrap();
        let (_, knock) = Device::new().unwrap().start(ID, &keys).unwrap();
        let (owner, error) = owner.join(b"another chat", &knock, |_| Ok(())).err().unwrap();
        assert_eq!(error, Error::Refused);
        assert!(owner.join(ID, &knock, |_| Ok(())).is_ok());
    }

    #[test]
    fn sha256_matches_the_standard() {
        let hash = sha256(b"abc").unwrap();
        assert_eq!(hash[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert_eq!(hash[28..], [0xf2, 0x00, 0x15, 0xad]);
    }
}
