//! Command error: serialises to a plain string for the frontend. Messages are
//! generic by construction (no SMS bodies, OTPs or passphrases).

use serde::{Serialize, Serializer};

#[derive(Debug, PartialEq, Eq)]
pub struct CmdError(pub String);

/// Error code inside [`CmdError::vault_locked`].
pub const VAULT_LOCKED: &str = "vault_locked";

pub type CmdResult<T> = Result<T, CmdError>;

impl CmdError {
    pub fn invalid(msg: &str) -> Self {
        CmdError(format!("invalid input: {msg}"))
    }

    /// A vaulted conversation was asked for while the vault is locked. The text reads well on its own;
    /// the code in brackets is what the UI matches on.
    pub fn vault_locked() -> Self {
        CmdError(format!("This conversation is in the Vault. Unlock the Vault to open it. ({VAULT_LOCKED})"))
    }
}

impl std::fmt::Display for CmdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CmdError {}

impl Serialize for CmdError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl From<sms_store::StoreError> for CmdError {
    fn from(e: sms_store::StoreError) -> Self {
        CmdError(e.to_string())
    }
}

impl From<sms_crypto::BackupError> for CmdError {
    fn from(e: sms_crypto::BackupError) -> Self {
        CmdError(e.to_string())
    }
}

impl From<sms_crypto::VaultError> for CmdError {
    fn from(e: sms_crypto::VaultError) -> Self {
        CmdError(e.to_string())
    }
}
