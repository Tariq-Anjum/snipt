use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use sms_crypto::message_vault::Key;
use zeroize::Zeroizing;

type LockCallback = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

fn fire_once(cb: &LockCallback) {
    if let Some(f) = cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
        f();
    }
}

pub(super) struct VaultSession {
    key: Arc<Mutex<Option<Zeroizing<Key>>>>,
    until: Instant,
    on_lock: LockCallback,
    _cancel_expiry: mpsc::Sender<()>,
}

impl VaultSession {
    pub(super) fn new(
        key: Zeroizing<Key>,
        ttl_ms: u64,
        on_lock: Option<Box<dyn FnOnce() + Send>>,
    ) -> std::io::Result<Self> {
        let key = Arc::new(Mutex::new(Some(key)));
        let on_lock = Arc::new(Mutex::new(on_lock));
        let expires = Arc::clone(&key);
        let notify_expiry = Arc::clone(&on_lock);
        let (cancel, wait) = mpsc::channel();
        let duration = Duration::from_millis(ttl_ms);
        let until = Instant::now() + duration;
        std::thread::Builder::new()
            .name("vault-expiry".into())
            .spawn(move || {
                if matches!(
                    wait.recv_timeout(until.saturating_duration_since(Instant::now())),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) && expires.lock().unwrap_or_else(|e| e.into_inner()).take().is_some()
                {
                    fire_once(&notify_expiry);
                }
            })?;
        Ok(Self {
            key,
            until,
            on_lock,
            _cancel_expiry: cancel,
        })
    }

    pub(super) fn key(&self) -> Option<Zeroizing<Key>> {
        let mut key = self.key.lock().unwrap_or_else(|e| e.into_inner());
        if Instant::now() >= self.until {
            let had_key = key.take().is_some();
            drop(key);
            if had_key {
                fire_once(&self.on_lock);
            }
            return None;
        }
        key.clone()
    }

    /// Prevent a lock event when replacing an open session or shutting down the core.
    pub(super) fn suppress_lock_event(&mut self) {
        self.on_lock.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

impl Drop for VaultSession {
    fn drop(&mut self) {
        let had_key = self.key.lock().unwrap_or_else(|e| e.into_inner()).take().is_some();
        if had_key {
            fire_once(&self.on_lock);
        }
    }
}

pub(super) struct HeldRestore {
    pub(super) restore_id: u64,
    pub(super) content: Zeroizing<String>,
    pub(super) passphrase: Zeroizing<String>,
    pub(super) candidate_ids: Vec<i64>,
    pub(super) until: Instant,
    pub(super) reserved: bool,
}

/// Held backup content + passphrase with both deadline-on-access and scheduled background zeroization.
pub(super) struct PendingRestore {
    slot: Arc<Mutex<Option<HeldRestore>>>,
    cancel_expiry: mpsc::Sender<()>,
}

impl PendingRestore {
    pub(super) fn new(held: HeldRestore) -> std::io::Result<Self> {
        let slot = Arc::new(Mutex::new(Some(held)));
        let expires = Arc::clone(&slot);
        let (cancel_expiry, wait) = mpsc::channel();
        std::thread::Builder::new()
            .name("restore-expiry".into())
            .spawn(move || {
                loop {
                    let wait_for = {
                        let mut guard = expires.lock().unwrap_or_else(|e| e.into_inner());
                        let Some(d) = guard.as_ref() else {
                            break;
                        };
                        let now = Instant::now();
                        if !d.reserved && now >= d.until {
                            guard.take();
                            break;
                        }
                        let rem = d.until.saturating_duration_since(now);
                        if d.reserved {
                            rem.max(Duration::from_millis(50))
                        } else {
                            rem
                        }
                    };
                    match wait.recv_timeout(wait_for) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            })?;
        Ok(Self {
            slot,
            cancel_expiry,
        })
    }

    pub(super) fn take_if_valid(&self) -> Option<HeldRestore> {
        let held = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        (Instant::now() < held.until).then_some(held)
    }

    pub(super) fn begin_delete(
        &self,
        restore_id: u64,
        candidate_id: i64,
        extend_ms: u64,
    ) -> Result<(), &'static str> {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let Some(d) = guard.as_mut() else {
            return Err("No restore is waiting. Choose the backup again.");
        };
        if Instant::now() >= d.until {
            guard.take();
            return Err("No restore is waiting. Choose the backup again.");
        }
        if d.reserved {
            return Err("Restore deletion is already in progress.");
        }
        if d.restore_id != restore_id || !d.candidate_ids.contains(&candidate_id) {
            return Err("No restore is waiting. Choose the backup again.");
        }
        d.reserved = true;
        d.until = Instant::now() + Duration::from_millis(extend_ms);
        Ok(())
    }

    pub(super) fn set_reserved(&self, reserved: bool, extend_ms: Option<u64>) {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = guard.as_mut() {
            d.reserved = reserved;
            if let Some(ms) = extend_ms {
                d.until = Instant::now() + Duration::from_millis(ms);
            }
        }
    }

    pub(super) fn is_reserved(&self) -> bool {
        self.slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|d| d.reserved)
    }

    pub(super) fn is_present_raw(&self) -> bool {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
}

impl Drop for PendingRestore {
    fn drop(&mut self) {
        let _ = self.cancel_expiry.send(());
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}
