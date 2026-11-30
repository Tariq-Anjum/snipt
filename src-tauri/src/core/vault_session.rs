use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use sms_crypto::message_vault::Key;
use zeroize::Zeroizing;

pub(super) struct VaultSession {
    key: Arc<Mutex<Option<Zeroizing<Key>>>>,
    until: Instant,
    _cancel_expiry: mpsc::Sender<()>,
}

impl VaultSession {
    pub(super) fn new(key: Zeroizing<Key>, ttl_ms: u64) -> std::io::Result<Self> {
        let key = Arc::new(Mutex::new(Some(key)));
        let expires = Arc::clone(&key);
        let (cancel, wait) = mpsc::channel();
        let duration = Duration::from_millis(ttl_ms);
        let until = Instant::now() + duration;
        std::thread::Builder::new()
            .name("vault-expiry".into())
            .spawn(move || {
                let _ = wait.recv_timeout(until.saturating_duration_since(Instant::now()));
                expires.lock().unwrap_or_else(|e| e.into_inner()).take();
            })?;
        Ok(Self {
            key,
            until,
            _cancel_expiry: cancel,
        })
    }

    pub(super) fn key(&self) -> Option<Zeroizing<Key>> {
        let mut key = self.key.lock().unwrap_or_else(|e| e.into_inner());
        if Instant::now() >= self.until {
            key.take();
        }
        key.clone()
    }
}

impl Drop for VaultSession {
    fn drop(&mut self) {
        self.key.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}
