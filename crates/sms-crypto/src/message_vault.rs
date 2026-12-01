//! Conversation-vault encryption. Locked delivery uses ephemeral-static X25519
//! with HKDF-SHA256 and the same AES-256-GCM record format as direct writes.

use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Payload},
};
use aws_lc_rs::{
    agreement::{self, PrivateKey, UnparsedPublicKey, X25519},
    hkdf,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error)]
#[error("Could not open or seal the conversation vault record")]
pub struct VaultCipherError;

pub type Key = [u8; 32];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DropKey {
    pub public: Key,
    pub wrapped_private: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapped_data_key: Option<String>,
}

impl DropKey {
    pub fn new(key: &Key) -> Result<Self, VaultCipherError> {
        let private = Zeroizing::new(crate::random_bytes::<32>());
        let public = public_key(&private)?;
        let wrapped_private = seal(key, &wrap_aad(&public), &*private)?;
        Ok(Self {
            public,
            wrapped_private,
            wrapped_data_key: None,
        })
    }

    pub fn open(&self, key: &Key) -> Result<Zeroizing<Key>, VaultCipherError> {
        let plain = open(key, &wrap_aad(&self.public), &self.wrapped_private)?;
        let private = Zeroizing::new(plain.as_slice().try_into().map_err(|_| VaultCipherError)?);
        if public_key(&private)? != self.public {
            return Err(VaultCipherError);
        }
        Ok(private)
    }
}

fn wrap_aad(public: &Key) -> Vec<u8> {
    [b"snipt/vault/drop-key/v1".as_slice(), public].concat()
}

fn private_key(secret: &Key) -> Result<PrivateKey, VaultCipherError> {
    PrivateKey::from_private_key(&X25519, secret).map_err(|_| VaultCipherError)
}

fn public_key(secret: &Key) -> Result<Key, VaultCipherError> {
    private_key(secret)?
        .compute_public_key()
        .map_err(|_| VaultCipherError)?
        .as_ref()
        .try_into()
        .map_err(|_| VaultCipherError)
}

struct AesKeyLength;
impl hkdf::KeyType for AesKeyLength {
    fn len(&self) -> usize {
        32
    }
}

fn shared_key(
    private: &PrivateKey,
    peer: &Key,
    sender: &Key,
    recipient: &Key,
) -> Result<Zeroizing<Key>, VaultCipherError> {
    let peer = UnparsedPublicKey::new(&X25519, peer);
    agreement::agree(private, peer, VaultCipherError, |shared| {
        let prk = hkdf::Salt::none(hkdf::HKDF_SHA256).extract(shared);
        let info: &[&[u8]] = &[b"snipt/vault/drop-box/v1", sender, recipient];
        let mut key = Zeroizing::new([0; 32]);
        prk.expand(info, AesKeyLength)
            .map_err(|_| VaultCipherError)?
            .fill(&mut *key)
            .map_err(|_| VaultCipherError)?;
        Ok(key)
    })
}

pub fn seal(key: &Key, aad: &[u8], bytes: &[u8]) -> Result<Vec<u8>, VaultCipherError> {
    let nonce = crate::random_bytes::<12>();
    let cipher = Aes256Gcm::new(key.into());
    let mut record = nonce.to_vec();
    record.extend(
        cipher
            .encrypt((&nonce).into(), Payload { msg: bytes, aad })
            .map_err(|_| VaultCipherError)?,
    );
    Ok(record)
}

pub fn open(key: &Key, aad: &[u8], bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, VaultCipherError> {
    let (nonce, data) = bytes.split_first_chunk::<12>().ok_or(VaultCipherError)?;
    let cipher = Aes256Gcm::new(key.into());
    Ok(Zeroizing::new(
        cipher
            .decrypt(nonce.into(), Payload { msg: data, aad })
            .map_err(|_| VaultCipherError)?,
    ))
}

pub fn drop_seal(public: &Key, aad: &[u8], bytes: &[u8]) -> Result<Vec<u8>, VaultCipherError> {
    let ephemeral = PrivateKey::generate(&X25519).map_err(|_| VaultCipherError)?;
    let sender: Key = ephemeral
        .compute_public_key()
        .map_err(|_| VaultCipherError)?
        .as_ref()
        .try_into()
        .map_err(|_| VaultCipherError)?;
    let key = shared_key(&ephemeral, public, &sender, public)?;
    let mut record = sender.to_vec();
    record.extend(seal(&key, aad, bytes)?);
    Ok(record)
}

pub fn drop_open(
    private: &Key,
    public: &Key,
    aad: &[u8],
    bytes: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultCipherError> {
    let (sender, ciphertext) = bytes.split_first_chunk::<32>().ok_or(VaultCipherError)?;
    let key = shared_key(&private_key(private)?, sender, sender, public)?;
    open(&key, aad, ciphertext)
}

/// Ciphertext retains its original authenticated IDs when backup restore remaps
/// the local row IDs. The public key identifies the device vault generation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultRecord {
    pub public: Key,
    pub message_id: i64,
    pub thread_id: i64,
    pub drop_box: bool,
    pub ciphertext: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_trade_ciphertext: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_trade_batches: Vec<String>,
    /// Trades records from restored backups of the same message, merged without the key (round 10).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merged: Vec<VaultRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultPart {
    pub seq: u32,
    pub kind: String,
    pub content_type: String,
    pub size: i64,
    pub display_ok: bool,
    pub record: VaultRecord,
    pub thumb: Option<VaultRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultMessage {
    pub record: VaultRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trades: Option<VaultRecord>,
    pub finance: Option<sms_types::ExtractedTransaction>,
    pub parts: Vec<VaultPart>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultArchive {
    pub keys: Vec<DropKey>,
    pub records: std::collections::BTreeMap<i64, VaultMessage>,
    /// Written only by pre-release builds; restore refuses a non-empty list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlinked_trades: Vec<VaultRecord>,
}
