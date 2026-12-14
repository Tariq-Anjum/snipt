//! Conversation-vault encryption. Locked delivery uses ephemeral-static X25519,
//! combined with ML-KEM-768 for post-quantum (hybrid) drop keys, then HKDF-SHA256
//! and the same AES-256-GCM record format as direct writes. Drop keys made before
//! the hybrid upgrade stay X25519-only and still open.

use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Payload},
};
use aws_lc_rs::{
    agreement::{self, PrivateKey, UnparsedPublicKey, X25519},
    hkdf,
    kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_768},
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error)]
#[error("Could not open or seal the conversation vault record")]
pub struct VaultCipherError;

pub type Key = [u8; 32];

pub const PQ_PUBLIC_LEN: usize = 1184;
const PQ_SECRET_LEN: usize = 2400;
const PQ_CIPHERTEXT_LEN: usize = 1088;
/// Wrapped private key sizes: nonce + secret + tag.
pub const WRAPPED_X25519_LEN: usize = 12 + 32 + 16;
pub const WRAPPED_HYBRID_LEN: usize = 12 + 32 + PQ_SECRET_LEN + 16;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DropKey {
    pub public: Key,
    pub wrapped_private: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapped_data_key: Option<String>,
    /// ML-KEM-768 encapsulation key; present on hybrid (post-quantum) drop keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pq_public: Option<Vec<u8>>,
}

/// Unwrapped drop-box private key: X25519, plus the ML-KEM-768 secret and public key when hybrid.
pub struct DropPrivate {
    x25519: Zeroizing<Key>,
    pq: Option<(Zeroizing<Vec<u8>>, Vec<u8>)>,
}

impl DropKey {
    /// New drop keys are always hybrid X25519 + ML-KEM-768.
    pub fn new(key: &Key) -> Result<Self, VaultCipherError> {
        let x25519 = Zeroizing::new(crate::random_bytes::<32>());
        let public = public_key(&x25519)?;
        let pq = DecapsulationKey::generate(&ML_KEM_768).map_err(|_| VaultCipherError)?;
        let pq_public = pq_public_bytes(&pq)?;
        let mut secret = Zeroizing::new(x25519.to_vec());
        secret.extend_from_slice(pq.key_bytes().map_err(|_| VaultCipherError)?.as_ref());
        let wrapped_private = seal(key, &wrap_aad(&public, Some(&pq_public)), &secret)?;
        Ok(Self {
            public,
            wrapped_private,
            wrapped_data_key: None,
            pq_public: Some(pq_public),
        })
    }

    pub fn is_hybrid(&self) -> bool {
        self.pq_public.is_some()
    }

    pub fn open(&self, key: &Key) -> Result<DropPrivate, VaultCipherError> {
        let plain = open(key, &wrap_aad(&self.public, self.pq_public.as_deref()), &self.wrapped_private)?;
        let pq_len = if self.is_hybrid() { PQ_SECRET_LEN } else { 0 };
        let (x25519, pq_secret) = plain
            .split_first_chunk::<32>()
            .filter(|(_, rest)| rest.len() == pq_len)
            .ok_or(VaultCipherError)?;
        let x25519 = Zeroizing::new(*x25519);
        if public_key(&x25519)? != self.public {
            return Err(VaultCipherError);
        }
        let pq = match &self.pq_public {
            None => None,
            Some(pq_public) => {
                // The wrap's AAD binds the secret to pq_public; a key imported from bytes
                // cannot re-derive its public half, so only check that it parses.
                let secret = Zeroizing::new(pq_secret.to_vec());
                DecapsulationKey::new(&ML_KEM_768, &secret).map_err(|_| VaultCipherError)?;
                Some((secret, pq_public.clone()))
            }
        };
        Ok(DropPrivate { x25519, pq })
    }
}

fn pq_public_bytes(dk: &DecapsulationKey) -> Result<Vec<u8>, VaultCipherError> {
    dk.encapsulation_key()
        .and_then(|ek| ek.key_bytes().map(|b| b.as_ref().to_vec()))
        .map_err(|_| VaultCipherError)
}

fn wrap_aad(public: &Key, pq_public: Option<&[u8]>) -> Vec<u8> {
    match pq_public {
        None => [b"snipt/vault/drop-key/v1".as_slice(), public].concat(),
        Some(pq) => [b"snipt/vault/drop-key/v2".as_slice(), public, pq].concat(),
    }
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

/// ML-KEM part of a hybrid drop box: shared secret, ciphertext, recipient encapsulation key.
type PqParts<'a> = (&'a [u8], &'a [u8], &'a [u8]);

fn shared_key(
    private: &PrivateKey,
    peer: &Key,
    sender: &Key,
    recipient: &Key,
    pq: Option<PqParts<'_>>,
) -> Result<Zeroizing<Key>, VaultCipherError> {
    let peer = UnparsedPublicKey::new(&X25519, peer);
    agreement::agree(private, peer, VaultCipherError, |shared| {
        // Hybrid: both secrets feed one HKDF, with every public input bound in info.
        let mut ikm = Zeroizing::new(shared.to_vec());
        let mut info: Vec<&[u8]> = vec![b"snipt/vault/drop-box/v1", sender, recipient];
        if let Some((secret, ciphertext, pq_public)) = pq {
            ikm.extend_from_slice(secret);
            info = vec![b"snipt/vault/drop-box/v2", sender, recipient, ciphertext, pq_public];
        }
        let prk = hkdf::Salt::none(hkdf::HKDF_SHA256).extract(&ikm);
        let mut key = Zeroizing::new([0; 32]);
        prk.expand(&info, AesKeyLength)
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

/// Seals to a drop key. Pass its `pq_public` for a hybrid key; the record is then
/// sender (32) || ML-KEM ciphertext (1088) || nonce || AES-GCM ciphertext.
pub fn drop_seal(
    public: &Key,
    pq_public: Option<&[u8]>,
    aad: &[u8],
    bytes: &[u8],
) -> Result<Vec<u8>, VaultCipherError> {
    let ephemeral = PrivateKey::generate(&X25519).map_err(|_| VaultCipherError)?;
    let sender: Key = ephemeral
        .compute_public_key()
        .map_err(|_| VaultCipherError)?
        .as_ref()
        .try_into()
        .map_err(|_| VaultCipherError)?;
    let mut record = sender.to_vec();
    let key = match pq_public {
        None => shared_key(&ephemeral, public, &sender, public, None)?,
        Some(pq_public) => {
            let ek = EncapsulationKey::new(&ML_KEM_768, pq_public).map_err(|_| VaultCipherError)?;
            let (ciphertext, secret) = ek.encapsulate().map_err(|_| VaultCipherError)?;
            record.extend_from_slice(ciphertext.as_ref());
            let pq = (secret.as_ref(), ciphertext.as_ref(), pq_public);
            shared_key(&ephemeral, public, &sender, public, Some(pq))?
        }
    };
    record.extend(seal(&key, aad, bytes)?);
    Ok(record)
}

pub fn drop_open(
    private: &DropPrivate,
    public: &Key,
    aad: &[u8],
    bytes: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultCipherError> {
    let (sender, rest) = bytes.split_first_chunk::<32>().ok_or(VaultCipherError)?;
    let x25519 = private_key(&private.x25519)?;
    let (key, ciphertext) = match &private.pq {
        None => (shared_key(&x25519, sender, sender, public, None)?, rest),
        Some((secret, pq_public)) => {
            let (pq_ciphertext, rest) = rest.split_at_checked(PQ_CIPHERTEXT_LEN).ok_or(VaultCipherError)?;
            let dk = DecapsulationKey::new(&ML_KEM_768, secret).map_err(|_| VaultCipherError)?;
            let shared = dk.decapsulate(Ciphertext::from(pq_ciphertext)).map_err(|_| VaultCipherError)?;
            let pq = (shared.as_ref(), pq_ciphertext, pq_public.as_slice());
            (shared_key(&x25519, sender, sender, public, Some(pq))?, rest)
        }
    };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_drop_box_round_trip_and_tamper() {
        let key = [7; 32];
        let k = DropKey::new(&key).unwrap();
        assert!(k.is_hybrid());
        assert_eq!(k.wrapped_private.len(), WRAPPED_HYBRID_LEN);
        assert_eq!(k.pq_public.as_ref().unwrap().len(), PQ_PUBLIC_LEN);
        let sealed = drop_seal(&k.public, k.pq_public.as_deref(), b"aad", b"hello").unwrap();
        assert_eq!(sealed.len(), 32 + PQ_CIPHERTEXT_LEN + 12 + 5 + 16);
        let private = k.open(&key).unwrap();
        assert_eq!(&*drop_open(&private, &k.public, b"aad", &sealed).unwrap(), b"hello");
        let mut bad = sealed.clone();
        bad[40] ^= 1; // flips a bit inside the ML-KEM ciphertext
        assert!(drop_open(&private, &k.public, b"aad", &bad).is_err());
        assert!(k.open(&[8; 32]).is_err());
    }

    /// Key and record written by snipt 1.2.0 (before hybrid keys), test key [5; 32].
    #[test]
    fn opens_a_record_sealed_by_1_2_0() {
        use base64::Engine as _;
        let k: DropKey = serde_json::from_str(r#"{"public":[188,11,20,59,179,186,190,95,110,61,5,63,178,195,112,76,111,138,32,163,9,238,4,145,218,20,169,43,128,70,215,46],"wrappedPrivate":[37,250,189,148,218,197,126,147,43,225,115,110,36,86,40,12,225,19,189,35,33,236,191,230,237,17,118,226,77,213,55,244,215,18,26,173,77,50,244,104,241,209,116,127,181,33,68,155,215,127,130,152,184,126,95,62,171,245,111,164]}"#).unwrap();
        assert!(!k.is_hybrid());
        let sealed = base64::engine::general_purpose::STANDARD
            .decode("9jJ1LH1OgcVU0c3NslSsdnsKZ76KSEdKb4X1p0GoVXB2mqWNNA2a3qH0/zbiNlZBaBtf+hi9Bok8RnDu3DxG6DsR0aIAuG1KUpxeR/k4g/KN")
            .unwrap();
        let private = k.open(&[5; 32]).unwrap();
        let plain = drop_open(&private, &k.public, b"fixture-aad", &sealed).unwrap();
        assert_eq!(&*plain, b"sealed by snipt 1.2.0");
    }

    #[test]
    fn x25519_only_keys_still_open() {
        let key = [9; 32];
        let x = Zeroizing::new([3u8; 32]);
        let public = public_key(&x).unwrap();
        let legacy = DropKey {
            public,
            wrapped_private: seal(&key, &wrap_aad(&public, None), &*x).unwrap(),
            wrapped_data_key: None,
            pq_public: None,
        };
        let sealed = drop_seal(&public, None, b"a", b"old").unwrap();
        let private = legacy.open(&key).unwrap();
        assert_eq!(&*drop_open(&private, &public, b"a", &sealed).unwrap(), b"old");
        // A hybrid private key must not accept a classical record.
        let hybrid = DropKey::new(&key).unwrap().open(&key).unwrap();
        assert!(drop_open(&hybrid, &public, b"a", &sealed).is_err());
    }
}
