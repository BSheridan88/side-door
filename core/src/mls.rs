//! The only file that talks to the encryption library (OpenMLS).
//! Nothing from the library may appear in what this file hands out.

use openmls::prelude::{tls_codec::*, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;

use crate::Error;

/// X25519 and ML-KEM-768 together, so a chat stays shut if either one holds.
const SUITE: Ciphersuite = Ciphersuite::MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519;

/// Keys kept for messages that arrive late. The library's default of 5 loses
/// messages. Keeping more means old keys live a little longer.
const LATE_MESSAGES: u32 = 40;
/// The furthest one message may skip ahead.
const LONGEST_JUMP: u32 = 2000;
/// Past key periods kept, for messages already on their way at a key change.
const PAST_PERIODS: usize = 2;

pub struct Device {
    // Keeps keys in memory only. Safe saving replaces this later in Stage 1.
    library: OpenMlsRustCrypto,
    signer: SignatureKeyPair,
}

impl Device {
    pub fn new() -> Result<Self, Error> {
        Ok(Device {
            library: OpenMlsRustCrypto::default(),
            signer: SignatureKeyPair::new(SUITE.signature_algorithm()).or(Err(Error::Failed))?,
        })
    }

    /// The library wants a name here. It's visible to the relay, so leave it empty.
    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(Vec::new()).into(),
            signature_key: self.signer.public().into(),
        }
    }

    pub fn public_keys(&self) -> Result<Vec<u8>, Error> {
        KeyPackage::builder()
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

    pub fn join(self, id: &[u8], knock: &[u8]) -> Result<Chat, Error> {
        let message = MlsMessageIn::tls_deserialize_exact(knock).or(Err(Error::Broken))?;
        let MlsMessageBodyIn::Welcome(welcome) = message.extract() else {
            return Err(Error::Refused);
        };
        let settings = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .max_past_epochs(PAST_PERIODS)
            .sender_ratchet_configuration(ratchet())
            .build();
        let group = StagedWelcome::new_from_welcome(&self.library, &settings, welcome, None)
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
        Ok(Chat { device: self, group })
    }
}

pub struct Chat {
    device: Device,
    group: MlsGroup,
}

impl Chat {
    pub fn id(&self) -> &[u8] {
        self.group.group_id().as_slice()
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
        let opened = self
            .group
            .process_message(&self.device.library, message)
            .or(Err(Error::Refused))?;
        match opened.into_content() {
            ProcessedMessageContent::ApplicationMessage(text) => Ok(text.into_bytes()),
            // Key changes come with the messages step. Until then nothing but
            // text is accepted, so nobody can be added to a chat.
            _ => Err(Error::Refused),
        }
    }
}

fn ratchet() -> SenderRatchetConfiguration {
    SenderRatchetConfiguration::new(LATE_MESSAGES, LONGEST_JUMP)
}
