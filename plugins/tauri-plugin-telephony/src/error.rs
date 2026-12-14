use serde::{Serialize, ser::Serializer};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Desktop builds (Linux backup viewer) have no radio.
    #[error("telephony is not available on this device")]
    Unsupported,
    #[error("only plain https links can be opened")]
    InvalidUrl,
    /// Self-update failure, written for the user.
    #[error("{0}")]
    Update(String),
    #[cfg(target_os = "android")]
    #[error(transparent)]
    PluginInvoke(#[from] tauri::plugin::mobile::PluginInvokeError),
}

// Errors cross IPC as plain strings; they never carry message bodies.
impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}
