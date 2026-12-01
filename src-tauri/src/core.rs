//! Window-free application core: the store, the OTP vault and settings.
//! Every command is a thin async wrapper over a method of [`Core`], so the
//! command layer is testable without a Tauri window.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sms_crypto::{EncryptedOtpPayload, OtpVault, message_vault::Key};
use zeroize::Zeroizing;
use sms_engine::budget::BudgetPlannerSummary;
use sms_engine::cleanup::{CleanupBucketId, WeeklyScanReport};
use sms_engine::inbox::{ActiveOtpItem, InboxFilter, ReminderItem};
use sms_engine::otp::redact_otp_code;
use sms_engine::translate::{TranslationResult, translate_sms_to_english};
use sms_store::{
    InboxCounts, IncomingSms, IngestReport, MessageCursor, OutgoingSms, PartKind, PartOutcome,
    ProviderRef, SendStatus, SendUpdate, Store, ThreadCursor, ThreadPage, ThreadRow,
};
use sms_types::{BudgetLimits, FinanceSummary, ParsedSms, PaymentCycleConfig};

use crate::error::{CmdError, CmdResult, RestoreError};

mod mms;
mod vault_session;
use vault_session::{HeldRestore, PendingRestore, VaultSession};
pub use mms::{MmsImage, MmsIngestOut, MmsNoticeOut, MmsRetrieved, TRUNCATED_NOTE};
/// MMS wire types (JNI / tests).
pub mod mms_types {
    pub use super::mms::{ProviderPart, ThumbJob};
}

/// Upper bounds on untrusted frontend input.
pub const MAX_QUERY_CHARS: usize = 256;
pub const MAX_IDS: usize = 20_000;
pub const MAX_TRANSLATE_CHARS: usize = 20_000;
pub const MAX_BACKUP_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_BODY_CHARS: usize = 20_000;
pub const MAX_SENDER_CHARS: usize = 128;
const DEFAULT_PAGE: usize = 50;

const KEY_CYCLE: &str = "cycle_config";
const KEY_BUDGET: &str = "budget_limits";
const KEY_PERIOD: &str = "budget_period";

/// Longest a native vault session can stay open without being renewed (matches the Kotlin key timeout).
const VAULT_SESSION_MAX_MS: u64 = 5 * 60_000;

pub struct Core {
    store: Store,
    vault: OtpVault,
    /// Android: false until the Keystore-unwrapped key is installed
    /// ([`Core::set_vault_key`]); vault payloads are neither issued nor
    /// decrypted before that (they would be bound to a throwaway key). Linux
    /// uses an ephemeral per-session key by design and is ready at once.
    vault_ready: bool,
    caps: Capabilities,
    /// Open while the user has unlocked the message vault. Only native code sets it
    /// ([`Core::set_vault_session`], from the Keystore/PIN unlock); no command lets the webview open it.
    /// Message bodies of vaulted threads are refused or redacted while it is closed.
    vault_session: Option<VaultSession>,
    /// Messages whose deletion is in progress (provider row first, then the
    /// store). A send cannot start on them meanwhile (R5 #3).
    deleting: std::collections::HashSet<i64>,
    pending_restore: Option<PendingRestore>,
    pending_restore_ttl_ms: u64,
    next_restore_id: u64,
    emitter: Option<Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>>,
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(mut s) = self.vault_session.take() {
            s.suppress_lock_event();
        }
    }
}

/// Shared handle stored in Tauri state.
#[derive(Clone)]
pub struct AppState(Arc<Mutex<Core>>);

impl AppState {
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, CmdError> {
        let tz = local_tz_offset_min();
        let store = Store::open(db_path, tz)?;
        Ok(AppState(Arc::new(Mutex::new(Core::new(store)))))
    }

    pub fn from_core(core: Core) -> Self {
        AppState(Arc::new(Mutex::new(core)))
    }

    /// One process-wide core for the Tauri window and the JNI receiver path
    /// (Android): both open the same DB through one connection and one OTP
    /// vault. The first caller opens it; later callers get the same handle
    /// (the path of later calls is ignored, both sides pass the same file).
    pub fn shared(db_path: impl AsRef<Path>) -> Result<Self, CmdError> {
        static SHARED: OnceLock<AppState> = OnceLock::new();
        // Opening and recovery are one serialized step (R5 #3): Tauri and a
        // JNI receiver can race here; without the lock the second opener
        // ran recovery after the first had started a live send, closing
        // its hand-off guard.
        static INIT: Mutex<()> = Mutex::new(());
        if let Some(s) = SHARED.get() {
            return Ok(s.clone());
        }
        let _init = INIT
            .lock()
            .map_err(|_| CmdError("internal state poisoned".into()))?;
        if let Some(s) = SHARED.get() {
            return Ok(s.clone());
        }
        let opened = Self::open(db_path)?;
        // First open in this process: no send hand-off can be running yet,
        // so any open one was interrupted by process death (R4 #4).
        opened.with_core(|c| Ok(c.store.recover_interrupted_handoffs()?))?;
        Ok(SHARED.get_or_init(|| opened).clone())
    }

    /// Synchronous exclusive access (JNI threads; never the async runtime).
    pub fn with_core<T>(&self, f: impl FnOnce(&mut Core) -> CmdResult<T>) -> CmdResult<T> {
        let mut guard = self
            .0
            .lock()
            .map_err(|_| CmdError("internal state poisoned".into()))?;
        f(&mut guard)
    }

    /// Run `f` on a blocking thread with exclusive access to the core.
    pub async fn run_with<T, E, F>(&self, f: F) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<CmdError> + Send + 'static,
        F: FnOnce(&mut Core) -> Result<T, E> + Send + 'static,
    {
        let me = self.0.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut guard = me
                .lock()
                .map_err(|_| CmdError("internal state poisoned".into()))?;
            f(&mut guard)
        })
        .await
        .map_err(|_| CmdError("background task failed".into()))?
    }

    /// Run `f` on a blocking thread with exclusive access to the core.
    pub async fn run<T, F>(&self, f: F) -> CmdResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Core) -> CmdResult<T> + Send + 'static,
    {
        self.run_with(f).await
    }
}

pub fn local_tz_offset_min() -> i32 {
    chrono::Local::now().offset().local_minus_utc() / 60
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// A stored message plus its send state (outgoing messages queued through
/// `queue_outgoing`). Serialises as the flat `ParsedSms` JSON with an optional
/// `sendStatus` key, so the frontend type is `ParsedSms & { sendStatus? }`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    #[serde(flatten)]
    pub parsed: ParsedSms,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_status: Option<SendStatus>,
    /// Thread view: the OTP is masked in `sms.body` and `otp.code`; the code
    /// is only here, encrypted (decrypt with `vault_reveal`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub otp_vault: Option<EncryptedOtpPayload>,
    /// MMS attachments (metadata only; image bytes via `mms_image`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<sms_store::AttachmentMeta>,
}

impl std::ops::Deref for MessageView {
    type Target = ParsedSms;
    fn deref(&self) -> &ParsedSms {
        &self.parsed
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MessagesPage {
    pub messages: Vec<MessageView>,
    pub next: Option<MessageCursor>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub cycle_config: PaymentCycleConfig,
    pub budget_limits: BudgetLimits,
    pub budget_period: BudgetPeriod,
}

/// Budget month and manual reset. `reset_day` (1..=28): the budget period
/// starts on this day each month. `manual_from_ms`: the user pressed "Start
/// fresh"; active totals and the budget count only from this instant until
/// the next period starts. Nothing is deleted either way.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetPeriod {
    #[serde(default = "default_reset_day")]
    pub reset_day: u8,
    #[serde(default)]
    pub manual_from_ms: Option<i64>,
}

fn default_reset_day() -> u8 {
    1
}

impl Default for BudgetPeriod {
    fn default() -> Self {
        BudgetPeriod {
            reset_day: 1,
            manual_from_ms: None,
        }
    }
}

/// What the platform shows for a newly received message. `message` is
/// redacted: the body has the OTP masked and `otp.code` is bullets; the code
/// is only in `otpVault` (decrypt with `vault_reveal`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPayload {
    /// False for a duplicate delivery, a blocked sender or a Spam thread.
    pub notify: bool,
    pub title: String,
    pub message: ParsedSms,
    pub otp_vault: Option<EncryptedOtpPayload>,
    pub otp_expires_at_ms: Option<i64>,
    /// The message landed in a vaulted thread. Title, body, sender and every extraction are then
    /// empty: the platform may post only a generic "New message in Vault" notice.
    #[serde(default)]
    pub vaulted: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IncomingResult {
    /// False when the provider id was already stored (nothing ingested).
    pub inserted: bool,
    pub thread: ThreadRow,
    pub notification: NotificationPayload,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingResult {
    pub message: MessageView,
    pub thread: ThreadRow,
}

/// Drops everything that says what a message is about (vaulted thread notifications carry none of it).
fn strip_content(p: &mut ParsedSms) {
    p.sms.body.clear();
    p.sms.sender.clear();
    p.sms.contact_name = None;
    p.sms.rcs_rich_card = None;
    p.otp = None;
    p.transaction = None;
    p.reminder = None;
}

/// Mask the OTP in a message that leaves the core without an explicit reveal.
pub fn redact_parsed(p: &mut ParsedSms) {
    if let Some(otp) = p.otp.as_mut() {
        p.sms.body = redact_otp_code(&p.sms.body, &otp.code);
        otp.code = "\u{2022}".repeat(otp.code.chars().count());
    }
}

/// OTP list entry: the plaintext code never crosses IPC in the list; the UI
/// asks `vault_reveal` with the encrypted payload for one item at a time.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OtpItemView {
    pub item: ActiveOtpItem,
    pub vault: EncryptedOtpPayload,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub filename: String,
    pub content: String,
    pub message_count: usize,
    /// Legacy vault messages left out until encrypted on first unlock.
    #[serde(default)]
    pub vault_excluded: usize,
}

/// One message a notification's "Mark as read" covers, with its system-store rows (if any).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReadTarget {
    pub msg_id: i64,
    pub provider_id: Option<i64>,
    /// `content://mms` row of an MMS (separate id namespace).
    pub mms_id: Option<i64>,
}

/// A notification action's validated source message.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActionTarget {
    pub msg_id: i64,
    pub thread_id: i64,
    pub provider_id: Option<i64>,
    /// `content://mms` row of an MMS (separate id namespace).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mms_id: Option<i64>,
    pub is_read: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReconcileReport {
    pub deleted: usize,
    pub marked_read: usize,
    /// Provider inbox ids never ingested (and not deleted locally): replay.
    pub missing: Vec<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub ingest: IngestReport,
    pub archived_threads: usize,
    #[serde(default)]
    pub vault_threads: usize,
    pub blocked_senders: usize,
    /// Incoming messages kept under a new id (their id was taken by a
    /// different local message).
    pub remapped_messages: usize,
    /// Portfolio records in the backup that were invalid and left out.
    #[serde(default)]
    pub skipped_portfolio: usize,
}

/// Platform capabilities for the UI. The Linux build is a read-only backup
/// viewer (no radio): `canSend` is false and `queue_outgoing` is rejected.
/// On Android, `canSend` means the core accepts outgoing messages into the
/// send queue; the radio send, the default-SMS role, RCS/MMS and the SIM count
/// are reported by the telephony plugin (S12), so until it updates them they
/// stay at the conservative values below.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub platform: &'static str,
    pub can_send: bool,
    pub read_only: bool,
    pub default_sms_role: bool,
    pub rcs: bool,
    pub mms: bool,
    /// SIM slots the store accepts (0 and 1).
    pub sim_slots: u8,
    /// Native save/open picker for backups (SAF on Android, file dialog on
    /// Linux); false only in the dev browser, which uses download/file input.
    pub native_picker: bool,
}

pub fn platform_capabilities() -> Capabilities {
    let android = cfg!(target_os = "android");
    Capabilities {
        platform: if android { "android" } else { "linux" },
        can_send: android,
        read_only: !android,
        default_sms_role: false,
        rcs: false,
        mms: false,
        sim_slots: 2,
        native_picker: true,
    }
}

fn inbox_filter(filter: &str, tab: Option<sms_types::InboxTab>) -> CmdResult<InboxFilter> {
    match tab {
        Some(tab) => Ok(InboxFilter::Tab(tab)),
        None => parse_filter(filter),
    }
}

fn parse_filter(s: &str) -> CmdResult<InboxFilter> {
    InboxFilter::parse(s).ok_or_else(|| CmdError::invalid("unknown filter"))
}

fn check_sim(sim: Option<u8>) -> CmdResult<()> {
    match sim {
        Some(s) if s > 1 => Err(CmdError::invalid("sim must be 0 or 1")),
        _ => Ok(()),
    }
}

fn check_ids(ids: &[i64]) -> CmdResult<()> {
    if ids.len() > MAX_IDS {
        return Err(CmdError::invalid("too many ids"));
    }
    Ok(())
}

fn page_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(DEFAULT_PAGE).clamp(1, 500)
}

fn valid_day(d: f64) -> bool {
    d.is_finite() && (1.0..=31.0).contains(&d)
}

fn to_json<T: Serialize>(v: &T) -> CmdResult<String> {
    serde_json::to_string(v).map_err(|_| CmdError("serialise failed".into()))
}

fn valid_budget(l: &BudgetLimits) -> bool {
    [
        l.food_dining,
        l.transport_travel,
        l.bills_utilities,
        l.shopping_retail,
        l.general_other,
    ]
    .iter()
    .all(|v| v.is_finite() && *v >= 0.0 && *v <= 1e12)
}

fn check_text(s: &str, max: usize, what: &str) -> CmdResult<()> {
    if s.chars().count() > max {
        return Err(CmdError::invalid(&format!("{what} too long")));
    }
    Ok(())
}

impl Core {
    pub fn new(store: Store) -> Self {
        Self::with_capabilities(store, platform_capabilities())
    }

    /// Test seam: a core that behaves as another platform would.
    pub fn with_capabilities(store: Store, caps: Capabilities) -> Self {
        Core {
            store,
            vault: OtpVault::new_random(),
            vault_ready: caps.platform != "android",
            caps,
            vault_session: None,
            deleting: std::collections::HashSet::new(),
            pending_restore: None,
            pending_restore_ttl_ms: VAULT_SESSION_MAX_MS,
            next_restore_id: 1,
            emitter: None,
        }
    }

    pub fn set_emitter(&mut self, emitter: Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>) {
        self.emitter = Some(emitter);
    }

    fn lock_notifier(&self) -> Option<Box<dyn FnOnce() + Send>> {
        self.emitter.clone().map(|emit| -> Box<dyn FnOnce() + Send> {
            Box::new(move || emit("vault-locked", serde_json::json!({})))
        })
    }

    /// Test seam: cap the held-restore TTL (clamped to `VAULT_SESSION_MAX_MS`).
    pub fn set_restore_hold_ttl_ms(&mut self, ttl_ms: u64) {
        self.pending_restore_ttl_ms = ttl_ms.min(VAULT_SESSION_MAX_MS);
    }

    /// Test seam: true only if the held-restore slot has not been cleared/zeroized.
    pub fn pending_restore_present_raw(&self) -> bool {
        self.pending_restore
            .as_ref()
            .is_some_and(PendingRestore::is_present_raw)
    }

    pub fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }

    /// Android shell report (telephony plugin `status`): role, radio, SIMs.
    /// `canSend` can only be lowered from the build default, never raised
    /// (Linux stays read-only whatever a caller claims).
    pub fn apply_platform_status(
        &mut self,
        default_sms_role: bool,
        can_send: bool,
        sim_slots: u8,
        mms: bool,
    ) -> Capabilities {
        let base = platform_capabilities();
        self.caps.default_sms_role = default_sms_role;
        self.caps.can_send = base.can_send && can_send;
        self.caps.read_only = !self.caps.can_send;
        self.caps.sim_slots = sim_slots.clamp(1, 2);
        self.caps.mms = mms;
        self.caps.clone()
    }

    /// Install the persistent OTP-vault data key (Android: unwrapped by the
    /// Keystore in Kotlin). Payloads issued under the previous key stop
    /// decrypting, so this runs before the UI lists vault items.
    pub fn set_vault_key(&mut self, dek: [u8; 32]) {
        self.vault = OtpVault::from_key(dek);
        self.vault_ready = true;
    }

    pub fn vault_ready(&self) -> bool {
        self.vault_ready
    }

    /// Only the native credential path supplies the conversation data key.
    pub fn set_vault_session(&mut self, ttl_ms: u64, key: Option<Zeroizing<Key>>) -> CmdResult<()> {
        self.set_vault_session_with_wrap(ttl_ms, key, None)
    }

    pub fn set_vault_session_with_wrap(
        &mut self, ttl_ms: u64, key: Option<Zeroizing<Key>>, native_wrap: Option<&str>,
    ) -> CmdResult<()> {
        if ttl_ms > 0 {
            if let Some(mut old) = self.vault_session.take() {
                old.suppress_lock_event();
            }
            let key = key.ok_or_else(CmdError::vault_locked)?;
            self.store.unlock_vault_with_wrap(&key, native_wrap)?;
            let on_lock = self.lock_notifier();
            self.vault_session = Some(
                VaultSession::new(key, ttl_ms.min(VAULT_SESSION_MAX_MS), on_lock)
                    .map_err(|_| CmdError("Could not start the vault session".into()))?,
            );
        } else if self.vault_session.take().is_some()
            && !self
                .pending_restore
                .as_ref()
                .is_some_and(PendingRestore::is_reserved)
        {
            self.pending_restore = None;
        }
        Ok(())
    }

    fn message_vault_key(&self) -> Option<Zeroizing<Key>> {
        self.vault_session.as_ref().and_then(VaultSession::key)
    }

    pub fn vault_session_open(&self) -> bool {
        self.message_vault_key().is_some()
    }

    pub fn reset_message_vault(&mut self) -> CmdResult<()> {
        self.set_vault_session(0, None)?;
        Ok(self.store.reset_vault()?)
    }

    pub fn vault_migration_pending(&self) -> CmdResult<bool> {
        Ok(self.store.vault_migration_pending()?)
    }

    fn is_vaulted(&self, thread_id: i64) -> CmdResult<bool> {
        self.store
            .connection()
            .prepare_cached("SELECT 1 FROM vault_threads WHERE thread_id = ?1")
            .and_then(|mut s| s.exists([thread_id]))
            .map_err(|_| CmdError("could not check the vault".into()))
    }

    /// Refuses a vaulted thread while the vault is locked (fails closed when the check itself fails).
    fn guard_thread(&self, thread_id: i64) -> CmdResult<()> {
        if self.vault_session_open() || !self.is_vaulted(thread_id)? {
            Ok(())
        } else {
            Err(CmdError::vault_locked())
        }
    }

    /// The thread an outgoing message will land in, resolved like `Store::queue_outgoing` does.
    fn outgoing_thread(&self, out: &OutgoingSms) -> CmdResult<Option<i64>> {
        if let Some(t) = out.thread_id {
            return Ok(Some(t));
        }
        let Some(addr) = &out.address else {
            return Ok(None);
        };
        let addr = sms_types::js::trim(addr).to_lowercase();
        use rusqlite::OptionalExtension;
        self.store
            .connection()
            .query_row(
                "SELECT thread_id FROM messages WHERE sender_lc = ?1 ORDER BY ins_seq LIMIT 1",
                [addr],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| CmdError("could not check the vault".into()))
    }

    fn require_vault(&self) -> CmdResult<()> {
        if self.vault_ready {
            Ok(())
        } else {
            Err(CmdError(
                "The code vault is still unlocking; try again.".into(),
            ))
        }
    }

    /// Plaintext OTP of one stored message, for the native "Copy OTP"
    /// notification action only (never sent over IPC).
    pub fn otp_code(&self, sms_id: i64) -> CmdResult<Option<String>> {
        let Some(mut m) = self.store.message(sms_id)? else {
            return Ok(None);
        };
        // A stale notification action must not copy a code out of a locked vault thread.
        if self.guard_thread(m.sms.thread_id).is_err() {
            return Ok(None);
        }
        if self.is_vaulted(m.sms.thread_id)? {
            let Some(key) = self.message_vault_key() else { return Ok(None) };
            self.store.reveal_message(&mut m, &key)?;
        }
        Ok(m.otp.map(|o| o.code))
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    // ---- settings ------------------------------------------------------

    fn load_setting<T: for<'de> Deserialize<'de> + Default>(&self, key: &str) -> CmdResult<T> {
        use rusqlite::OptionalExtension;
        let json: Option<String> = self
            .store
            .connection()
            .query_row("SELECT json FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(sms_store::StoreError::from)?;
        Ok(match json {
            // A corrupt row falls back to defaults rather than bricking the app.
            Some(j) => serde_json::from_str(&j).unwrap_or_default(),
            None => T::default(),
        })
    }

    fn save_setting<T: Serialize>(&self, key: &str, v: &T) -> CmdResult<()> {
        let json = serde_json::to_string(v).map_err(|_| CmdError("serialise failed".into()))?;
        self.store
            .connection()
            .execute(
                "INSERT INTO settings(key, json) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET json = excluded.json",
                (key, json),
            )
            .map_err(sms_store::StoreError::from)?;
        Ok(())
    }

    pub fn cycle_config(&self) -> CmdResult<PaymentCycleConfig> {
        self.load_setting(KEY_CYCLE)
    }

    pub fn budget_limits(&self) -> CmdResult<BudgetLimits> {
        self.load_setting(KEY_BUDGET)
    }

    pub fn get_settings(&self) -> CmdResult<AppSettings> {
        Ok(AppSettings {
            cycle_config: self.cycle_config()?,
            budget_limits: self.budget_limits()?,
            budget_period: self.budget_period()?,
        })
    }

    pub fn budget_period(&self) -> CmdResult<BudgetPeriod> {
        self.load_setting(KEY_PERIOD)
    }

    pub fn set_budget_period(&mut self, p: BudgetPeriod) -> CmdResult<BudgetPeriod> {
        if !(1..=28).contains(&p.reset_day) {
            return Err(CmdError::invalid("budget reset day must be 1..=28"));
        }
        if let Some(ms) = p.manual_from_ms
            && (ms < 0 || ms > now_ms() + 60_000)
        {
            return Err(CmdError::invalid("reset time out of range"));
        }
        self.save_setting(KEY_PERIOD, &p)?;
        Ok(p)
    }

    /// The manual floor only while it is inside the current budget period:
    /// once the next period starts, the reset has done its job.
    fn reset_floor(&self, p: &BudgetPeriod, now: i64) -> Option<i64> {
        let start = sms_engine::budget::get_cycle_window(
            f64::from(p.reset_day),
            now,
            self.store.tz_offset_min,
        )
        .start_ms;
        p.manual_from_ms.filter(|&ms| ms > start)
    }

    pub fn set_cycle(&mut self, cfg: PaymentCycleConfig) -> CmdResult<PaymentCycleConfig> {
        if !(valid_day(cfg.upi) && valid_day(cfg.credit_card) && valid_day(cfg.savings_account)) {
            return Err(CmdError::invalid("cycle day must be 1..=31"));
        }
        self.save_setting(KEY_CYCLE, &cfg)?;
        Ok(cfg)
    }

    pub fn set_budget(&mut self, l: BudgetLimits) -> CmdResult<BudgetLimits> {
        if !valid_budget(&l) {
            return Err(CmdError::invalid("budget limit out of range"));
        }
        self.save_setting(KEY_BUDGET, &l)?;
        Ok(l)
    }

    // ---- inbox ---------------------------------------------------------

    pub fn threads_page(
        &self,
        filter: &str,
        sim: Option<u8>,
        after: Option<ThreadCursor>,
        limit: Option<usize>,
    ) -> CmdResult<ThreadPage> {
        self.threads_page_with_tab(filter, None, sim, after, limit)
    }

    pub fn threads_page_with_tab(
        &self,
        filter: &str,
        tab: Option<sms_types::InboxTab>,
        sim: Option<u8>,
        after: Option<ThreadCursor>,
        limit: Option<usize>,
    ) -> CmdResult<ThreadPage> {
        check_sim(sim)?;
        Ok(self
            .store
            .threads_page(inbox_filter(filter, tab)?, sim, after, page_limit(limit))?)
    }

    pub fn messages_page(
        &self,
        thread_id: i64,
        before: Option<MessageCursor>,
        limit: Option<usize>,
    ) -> CmdResult<MessagesPage> {
        self.guard_thread(thread_id)?;
        let (mut messages, next) = self.store.messages_page(thread_id, before, page_limit(limit))?;
        let vaulted = self.is_vaulted(thread_id)?;
        if vaulted {
            let key = self.message_vault_key().ok_or_else(CmdError::vault_locked)?;
            for message in &mut messages {
                self.store.reveal_message(message, &key).map_err(|err| match err {
                    sms_store::StoreError::VaultCipher(_) =>
                        CmdError("This message requires the original vault key. (vault_original_key_needed)".into()),
                    other => other.into(),
                })?;
            }
        }
        Ok(MessagesPage {
            messages: self.with_send_status(messages, vaulted)?,
            next,
        })
    }

    fn with_send_status(&self, messages: Vec<ParsedSms>, vaulted: bool) -> CmdResult<Vec<MessageView>> {
        let outgoing: Vec<i64> = messages
            .iter()
            .filter(|m| m.sms.is_outgoing)
            .map(|m| m.sms.id)
            .collect();
        let status: std::collections::HashMap<i64, SendStatus> =
            self.store.send_statuses(&outgoing)?.into_iter().collect();
        let ids: Vec<i64> = messages.iter().map(|m| m.sms.id).collect();
        let mut attachments = self.store.mms_attachments(&ids)?;
        Ok(messages
            .into_iter()
            .map(|mut parsed| {
                let otp_vault = parsed
                    .otp
                    .as_ref()
                    .filter(|_| self.vault_ready)
                    .map(|o| self.vault.encrypt_otp(&o.code));
                if !vaulted {
                    redact_parsed(&mut parsed);
                }
                MessageView {
                    send_status: status.get(&parsed.sms.id).copied(),
                    otp_vault,
                    attachments: attachments.remove(&parsed.sms.id).unwrap_or_default(),
                    parsed,
                }
            })
            .collect())
    }

    pub fn get_thread(&self, thread_id: i64) -> CmdResult<Option<ThreadRow>> {
        self.guard_thread(thread_id)?;
        Ok(self.store.thread(thread_id)?)
    }

    pub fn inbox_counts(&self, sim: Option<u8>) -> CmdResult<InboxCounts> {
        check_sim(sim)?;
        Ok(self.store.inbox_counts(sim)?)
    }

    /// Real unread count per inbox tab across all matching threads (not limited to a fetched page).
    pub fn tab_unread_counts(
        &self,
        sim: Option<u8>,
    ) -> CmdResult<std::collections::BTreeMap<sms_types::InboxTab, i64>> {
        check_sim(sim)?;
        use sms_types::InboxTab;
        let mut tabs = InboxTab::ALL
            .into_iter()
            .filter(|t| *t != InboxTab::Vault)
            .map(|tab| (tab, 0i64))
            .collect::<std::collections::BTreeMap<_, _>>();
        let fresh_otp = "EXISTS (SELECT 1 FROM messages o
             WHERE o.thread_id = threads.thread_id AND o.is_outgoing = 0 AND o.otp_json IS NOT NULL
               AND o.ts_ms >= (CAST(strftime('%s', 'now') AS INTEGER) - 900) * 1000)";
        let sql = format!(
            "SELECT CASE WHEN {fresh_otp} THEN 'OTP' ELSE inbox_tab END AS tab, COALESCE(SUM(unread), 0)
             FROM threads
             WHERE is_archived = 0 AND is_blocked = 0 AND category <> 'Spam'
               AND (?1 IS NULL OR sim_slot = ?1)
               AND thread_id NOT IN (SELECT thread_id FROM vault_threads)
             GROUP BY tab"
        );
        let conn = self.store.connection();
        let mut stmt = conn.prepare_cached(&sql).map_err(sms_store::StoreError::from)?;
        let rows = stmt
            .query_map([sim], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(sms_store::StoreError::from)?;
        for row in rows {
            let (label, unread) = row.map_err(sms_store::StoreError::from)?;
            if let Some(tab) = InboxTab::parse(&label)
                && tab != InboxTab::Vault
            {
                tabs.insert(tab, unread);
            }
        }
        tabs.insert(InboxTab::All, tabs.values().sum());
        Ok(tabs)
    }

    pub fn search(
        &self,
        filter: &str,
        sim: Option<u8>,
        query: &str,
        limit: Option<usize>,
    ) -> CmdResult<Vec<ThreadRow>> {
        self.search_with_tab(filter, None, sim, query, limit, None)
    }

    pub fn search_with_tab(
        &self,
        filter: &str,
        tab: Option<sms_types::InboxTab>,
        sim: Option<u8>,
        query: &str,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> CmdResult<Vec<ThreadRow>> {
        check_sim(sim)?;
        if query.chars().count() > MAX_QUERY_CHARS {
            return Err(CmdError::invalid("query too long"));
        }
        Ok(self
            .store
            .search_page(
                inbox_filter(filter, tab)?,
                sim,
                query,
                offset.unwrap_or(0),
                page_limit(limit),
            )?)
    }

    pub fn mark_read(&mut self, sms_id: i64) -> CmdResult<bool> {
        Ok(self.store.mark_read(sms_id)?)
    }

    pub fn mark_read_notification(&mut self, sms_id: i64) -> CmdResult<(bool, Option<i64>)> {
        Ok(self.store.mark_read_notification(sms_id)?)
    }

    /// Notification "Mark as read": every unread incoming message of the conversation up to `sms_id`, with the
    /// system-store rows to mark. Nothing changes yet (the provider is written first).
    pub fn read_targets(&self, sms_id: i64) -> CmdResult<Vec<ReadTarget>> {
        let ids = self.store.unread_through(sms_id)?;
        let sms = self.store.provider_refs(&ids)?;
        let mms = self.store.mms_refs(&ids)?;
        let row = |refs: &[ProviderRef], id: i64| refs.iter().find(|r| r.id == id).map(|r| r.provider_id);
        Ok(ids
            .into_iter()
            .map(|msg_id| ReadTarget {
                msg_id,
                provider_id: row(&sms, msg_id),
                mms_id: row(&mms, msg_id),
            })
            .collect())
    }

    /// Marks what [`Core::read_targets`] listed; true when the message still exists.
    pub fn mark_read_through(&mut self, sms_id: i64) -> CmdResult<bool> {
        if self.store.message(sms_id)?.is_none() {
            return Ok(false);
        }
        self.store.mark_read_through(sms_id)?;
        Ok(true)
    }

    pub fn star(&mut self, sms_id: i64, starred: bool) -> CmdResult<bool> {
        Ok(self.store.set_starred(sms_id, starred)?)
    }

    pub fn archive(&mut self, thread_id: i64, archived: bool) -> CmdResult<()> {
        Ok(self.store.set_archived(thread_id, archived)?)
    }

    /// Moves conversations into the vault (hidden from every list) or back to the inbox.
    pub fn set_threads_vaulted(&mut self, thread_ids: &[i64], vaulted: bool) -> CmdResult<sms_store::VaultMove> {
        if thread_ids.len() > 10_000 {
            return Err(CmdError::invalid("too many threads"));
        }
        let key = self.message_vault_key().ok_or_else(CmdError::vault_locked)?;
        Ok(self.store.set_vaulted(thread_ids, vaulted, &key)?)
    }

    pub fn vault_thread_ids(&self) -> CmdResult<Vec<i64>> {
        Ok(self.store.vault_thread_ids()?)
    }

    pub fn block(&mut self, sender: &str, blocked: bool) -> CmdResult<()> {
        if sender.trim().is_empty() || sender.chars().count() > 128 {
            return Err(CmdError::invalid("sender"));
        }
        Ok(self.store.set_blocked(sender, blocked)?)
    }

    pub fn delete_messages(&mut self, ids: &[i64]) -> CmdResult<usize> {
        check_ids(ids)?;
        Ok(self.store.delete_messages(ids)?)
    }

    // ---- reminders -----------------------------------------------------

    pub fn reminders(&self) -> CmdResult<Vec<ReminderItem>> {
        Ok(self.store.reminders()?)
    }

    pub fn set_reminder_done(&mut self, sms_id: i64, done: bool) -> CmdResult<()> {
        Ok(self.store.set_reminder_done(sms_id, done)?)
    }

    // ---- platform: receive, send queue, provider sync -------------------

    /// One message delivered by the platform (Android `SMS_DELIVER`, or the
    /// dev simulator): classify, store, and build the notification payload.
    pub fn ingest_incoming(
        &mut self,
        input: &IncomingSms,
        provider_id: Option<i64>,
    ) -> CmdResult<IncomingResult> {
        self.ingest_with_receipt(input, provider_id, |_, _, _| Ok(()))
    }

    pub(crate) fn ingest_with_receipt(
        &mut self,
        input: &IncomingSms,
        provider_id: Option<i64>,
        receipt: impl FnOnce(&rusqlite::Transaction<'_>, &sms_types::RawSms, bool) -> rusqlite::Result<()>,
    ) -> CmdResult<IncomingResult> {
        if input.sender.trim().is_empty() {
            return Err(CmdError::invalid("sender"));
        }
        check_text(&input.sender, MAX_SENDER_CHARS, "sender")?;
        check_text(&input.body, MAX_BODY_CHARS, "body")?;
        if let Some(c) = &input.contact_name {
            check_text(c, MAX_SENDER_CHARS, "contactName")?;
        }
        let (raw, inserted) = self
            .store
            .ingest_with_receipt(input, provider_id, now_ms(), receipt)?;
        self.incoming_result(raw.id, raw.thread_id, inserted)
    }

    /// Replay / first-run import of a provider row: refused (None) when the
    /// row was deleted locally (tombstone), checked in the insert transaction.
    pub fn ingest_replayed(
        &mut self,
        input: &IncomingSms,
        provider_id: i64,
    ) -> CmdResult<Option<IncomingResult>> {
        if input.sender.trim().is_empty() {
            return Err(CmdError::invalid("sender"));
        }
        check_text(&input.sender, MAX_SENDER_CHARS, "sender")?;
        check_text(&input.body, MAX_BODY_CHARS, "body")?;
        if let Some(c) = &input.contact_name {
            check_text(c, MAX_SENDER_CHARS, "contactName")?;
        }
        match self.store.ingest_replayed(input, provider_id, now_ms())? {
            None => Ok(None),
            Some((raw, inserted)) => Ok(Some(self.incoming_result(
                raw.id,
                raw.thread_id,
                inserted,
            )?)),
        }
    }

    /// Notification payload + thread for a stored incoming message (SMS or
    /// MMS): OTP masked in the body, code only in the vault payload.
    pub(crate) fn incoming_result(
        &self,
        msg_id: i64,
        thread_id: i64,
        inserted: bool,
    ) -> CmdResult<IncomingResult> {
        let thread = self
            .store
            .thread(thread_id)?
            .ok_or_else(|| CmdError("thread missing after ingest".into()))?;
        let mut message = self
            .store
            .message(msg_id)?
            .ok_or_else(|| CmdError("message missing after ingest".into()))?;
        let vaulted = self.is_vaulted(thread_id)?;
        let otp_vault = message
            .otp
            .as_ref()
            .filter(|_| self.vault_ready && !vaulted)
            .map(|o| self.vault.encrypt_otp(&o.code));
        let otp_expires_at_ms = message
            .otp
            .as_ref()
            .filter(|_| !vaulted)
            .map(|o| sms_types::time::expiry_ms(message.sms.timestamp_ms, o.ttl_seconds));
        redact_parsed(&mut message);
        let mut title = thread.display_name.clone();
        if vaulted {
            title.clear();
            strip_content(&mut message);
        }
        let notify = inserted
            && !thread.is_blocked
            && thread.classification.category != sms_types::Category::Spam;
        Ok(IncomingResult {
            inserted,
            notification: NotificationPayload {
                notify,
                title,
                message,
                otp_vault,
                otp_expires_at_ms,
                vaulted,
            },
            thread,
        })
    }

    /// Store an outgoing SMS as `queued`. Rejected where the platform cannot
    /// send (Linux is a read-only backup viewer).
    ///
    /// This is the webview's path: it returns the thread and message, so a send to a conversation that
    /// is in the locked vault is refused. Native receivers use [`Core::queue_outgoing_native`].
    pub fn queue_outgoing(&mut self, out: &OutgoingSms) -> CmdResult<OutgoingResult> {
        if let Some(t) = self.outgoing_thread(out)? {
            self.guard_thread(t)?;
        }
        self.queue_outgoing_native(out)
    }

    /// Same as [`Core::queue_outgoing`] without the vault check; only ids leave the JNI bridge.
    pub fn queue_outgoing_native(&mut self, out: &OutgoingSms) -> CmdResult<OutgoingResult> {
        if !self.caps.can_send {
            return Err(CmdError("sending is not available on this device".into()));
        }
        check_text(&out.body, MAX_BODY_CHARS, "body")?;
        if let Some(a) = &out.address {
            check_text(a, MAX_SENDER_CHARS, "address")?;
        }
        let raw = self.store.queue_outgoing(out, now_ms())?;
        let mut parsed = self.store.message(raw.id)?
            .ok_or_else(|| CmdError("message missing after queue".into()))?;
        parsed.sms.body = raw.body;
        let thread = self
            .store
            .thread(raw.thread_id)?
            .ok_or_else(|| CmdError("thread missing after queue".into()))?;
        Ok(OutgoingResult {
            message: MessageView {
                parsed,
                send_status: Some(SendStatus::Queued),
                otp_vault: None,
                attachments: Vec::new(),
            },
            thread,
        })
    }

    /// Monotonic send-state move for failures before an attempt exists
    /// (rejected hand-off). Returns the persisted state.
    pub fn set_send_status(
        &mut self,
        sms_id: i64,
        status: SendStatus,
    ) -> CmdResult<Option<SendUpdate>> {
        Ok(self.store.set_send_status(sms_id, status)?)
    }

    /// Stored send state of one message (None: not outgoing).
    pub fn send_status(&self, sms_id: i64) -> CmdResult<Option<SendStatus>> {
        Ok(self
            .store
            .send_statuses(&[sms_id])?
            .into_iter()
            .next()
            .map(|(_, s)| s))
    }

    pub fn begin_send_attempt(&mut self, sms_id: i64, parts: u32) -> CmdResult<i64> {
        if self.deleting.contains(&sms_id) {
            return Err(CmdError::invalid("message is being deleted"));
        }
        Ok(self.store.begin_send_attempt(sms_id, parts, now_ms())?)
    }

    /// Reserve `ids` for deletion before any provider row is touched (R5 #3):
    /// ids with an open send hand-off are returned as busy and not reserved;
    /// reserved ids cannot start a send until [`Core::release_delete`].
    pub fn reserve_delete(&mut self, ids: &[i64]) -> CmdResult<(Vec<i64>, Vec<i64>)> {
        check_ids(ids)?;
        let busy = self.store.handoff_open(ids)?;
        let reserved: Vec<i64> = ids.iter().copied().filter(|i| !busy.contains(i)).collect();
        self.deleting.extend(reserved.iter().copied());
        Ok((reserved, busy))
    }

    pub fn release_delete(&mut self, ids: &[i64]) {
        for i in ids {
            self.deleting.remove(i);
        }
    }

    /// Close a send hand-off (see [`Store::end_send_handoff`]).
    pub fn end_send_handoff(
        &mut self,
        attempt_id: i64,
        handed_off: bool,
    ) -> CmdResult<Option<SendUpdate>> {
        Ok(self.store.end_send_handoff(attempt_id, handed_off)?)
    }

    /// Of `ids`, those still stored (a delete kept them).
    pub fn existing(&self, ids: &[i64]) -> CmdResult<Vec<i64>> {
        check_ids(ids)?;
        let mut out = Vec::new();
        for id in ids {
            if self.store.message(*id)?.is_some() {
                out.push(*id);
            }
        }
        Ok(out)
    }

    pub fn bind_send_provider(&mut self, attempt_id: i64, provider_id: i64) -> CmdResult<bool> {
        Ok(self.store.bind_send_provider(attempt_id, provider_id)?)
    }

    pub fn record_send_part(
        &mut self,
        attempt_id: i64,
        part: u32,
        kind: PartKind,
        outcome: PartOutcome,
    ) -> CmdResult<Option<SendUpdate>> {
        Ok(self
            .store
            .record_send_part(attempt_id, part, kind, outcome)?)
    }

    /// Validates a notification action against the message it was posted
    /// for: the message must still exist (ids are never reused, so a deleted
    /// source never matches again) and its sender must equal `address`.
    pub fn action_target(&self, sms_id: i64, address: &str) -> CmdResult<Option<ActionTarget>> {
        let Some(m) = self.store.message(sms_id)? else {
            return Ok(None);
        };
        let want = sms_types::js::trim(address).to_lowercase();
        if want.is_empty() || m.sms.sender.to_lowercase() != want {
            return Ok(None);
        }
        // A notification posted before the conversation moved into the vault may not act on it (open or locked).
        if self.is_vaulted(m.sms.thread_id)? {
            return Ok(None);
        }
        let provider_id = self
            .store
            .provider_refs(&[sms_id])?
            .first()
            .map(|r| r.provider_id);
        let mms_id = self
            .store
            .mms_refs(&[sms_id])?
            .first()
            .map(|r| r.provider_id);
        Ok(Some(ActionTarget {
            msg_id: sms_id,
            thread_id: m.sms.thread_id,
            provider_id,
            mms_id,
            is_read: m.sms.is_read.unwrap_or(false),
        }))
    }

    pub fn provider_refs(&self, ids: &[i64]) -> CmdResult<Vec<ProviderRef>> {
        check_ids(ids)?;
        Ok(self.store.provider_refs(ids)?)
    }

    pub fn provider_mark_read(&mut self, provider_ids: &[i64]) -> CmdResult<usize> {
        check_ids(provider_ids)?;
        Ok(self.store.provider_mark_read(provider_ids)?)
    }

    pub fn provider_delete(&mut self, provider_ids: &[i64]) -> CmdResult<usize> {
        check_ids(provider_ids)?;
        Ok(self.store.provider_delete(provider_ids)?)
    }

    /// Local `(id, providerId)` candidates and tombstones; captured before
    /// the provider query of a reconcile pass (Android, on start/resume).
    pub fn provider_snapshot(&self) -> CmdResult<sms_store::ReconcileSnapshot> {
        Ok(self.store.provider_snapshot()?)
    }

    /// Explicit "import missing messages": provider inbox ids the store
    /// neither holds nor deleted locally (see [`Store::provider_missing`]).
    pub fn provider_missing(&self, inbox: &[i64]) -> CmdResult<Vec<i64>> {
        if inbox.len() > 10 * MAX_IDS {
            return Err(CmdError::invalid("too many ids"));
        }
        Ok(self.store.provider_missing(inbox)?)
    }

    /// Provider -> store sync against the pre-query candidate set (see
    /// [`Store::provider_reconcile`]): a message received after the snapshot
    /// is never deleted; `missing` provider inbox rows are replayed by the
    /// caller.
    pub fn provider_reconcile(
        &mut self,
        candidates: &[ProviderRef],
        tombstones: &[i64],
        present: &[i64],
        read: &[i64],
        inbox: &[i64],
    ) -> CmdResult<ReconcileReport> {
        if candidates.len() > 10 * MAX_IDS
            || tombstones.len() > 10 * MAX_IDS
            || present.len() > 10 * MAX_IDS
            || read.len() > 10 * MAX_IDS
            || inbox.len() > 10 * MAX_IDS
        {
            return Err(CmdError::invalid("too many ids"));
        }
        let r = self
            .store
            .provider_reconcile(candidates, tombstones, present, read, inbox)?;
        Ok(ReconcileReport {
            deleted: r.deleted,
            marked_read: r.marked_read,
            missing: r.missing,
        })
    }

    // ---- finance -------------------------------------------------------

    fn vaulted_message_ids(&self) -> CmdResult<std::collections::HashSet<i64>> {
        use sms_store::StoreError;
        let mut stmt = self.store.connection().prepare_cached(
            "SELECT m.id FROM messages m JOIN vault_threads v USING(thread_id)",
        ).map_err(StoreError::from)?;
        let ids = stmt.query_map([], |r| r.get(0)).map_err(StoreError::from)?
            .collect::<Result<_, _>>().map_err(StoreError::from)?;
        Ok(ids)
    }

    pub fn portfolio_data(&self) -> CmdResult<sms_types::portfolio_data::PortfolioData> {
        self.portfolio_data_with_vault(true)
    }

    pub fn portfolio_data_with_vault(&self, include_vaulted: bool) -> CmdResult<sms_types::portfolio_data::PortfolioData> {
        let key = include_vaulted.then(|| self.message_vault_key()).flatten();
        Ok(self.store.portfolio_data_with_vault(key.as_deref())?)
    }

    pub fn update_portfolio_data(
        &mut self,
        change: &sms_types::portfolio_data::PortfolioChange,
    ) -> CmdResult<()> {
        let key = self.message_vault_key();
        Ok(self.store.update_portfolio_with_vault(change, now_ms(), key.as_deref())?)
    }

    /// One-time import of the portfolio the web UI kept in localStorage; idempotent merge.
    pub fn import_legacy_portfolio(
        &mut self,
        json: &str,
    ) -> CmdResult<sms_types::portfolio_data::PortfolioMergeReport> {
        if json.len() > MAX_BACKUP_BYTES {
            return Err(CmdError::invalid("legacy portfolio too large"));
        }
        Ok(self.store.import_legacy_portfolio(json, now_ms())?)
    }

    pub fn stock_portfolio(&self) -> CmdResult<sms_engine::stocks::PortfolioSummary> {
        let data = self.portfolio_data()?;
        let prices = data
            .stock_ltp
            .into_iter()
            .map(|(symbol, ltp)| (symbol, ltp.price))
            .collect();
        Ok(sms_engine::stocks::compute_stock_portfolio(
            &data.stock_trades,
            &prices,
        ))
    }

    pub fn payment_methods(
        &self,
    ) -> CmdResult<Vec<sms_types::payment_methods::PaymentMethodDetails>> {
        Ok(self.store.payment_methods()?)
    }

    pub fn set_payment_method_override(
        &mut self,
        id: &str,
        value: Option<sms_types::payment_methods::PaymentMethodOverride>,
    ) -> CmdResult<()> {
        Ok(self.store.set_payment_method_override(id, value)?)
    }

    pub fn finance_summary(&self, only_active_cycle: bool) -> CmdResult<FinanceSummary> {
        let cfg = self.cycle_config()?;
        let now = now_ms();
        let floor = self.reset_floor(&self.budget_period()?, now);
        // Amounts stay in every total. While the vault is locked its transactions are not returned one by one:
        // they leave `transactions` and come back as one aggregate (`vault_locked`), so no text, sender,
        // merchant, account digits, reference, balance, date or single amount of theirs is visible.
        let key = self.message_vault_key();
        let vaulted: std::collections::HashSet<i64> = match key.as_ref() {
            Some(key) => self.store.vault_unreadable_threads(key)?,
            None => self.store.vault_thread_ids()?,
        }.into_iter().collect();
        let mut summary = self
            .store
            .finance_summary_hiding(&cfg, now, only_active_cycle, floor, &vaulted, key.as_deref())?;
        if !vaulted.is_empty() {
            let (hidden, shown) = std::mem::take(&mut summary.transactions)
                .into_iter()
                .partition(|t| vaulted.contains(&t.thread_id));
            summary.transactions = shown;
            summary.vault_locked = Some(locked_vault_finance(&hidden, now, self.store.tz_offset_min));
        }
        Ok(summary)
    }

    pub fn budget_stats(&self, only_active_cycle: bool) -> CmdResult<BudgetPlannerSummary> {
        let cfg = self.cycle_config()?;
        let limits = self.budget_limits()?;
        let period = self.budget_period()?;
        let now = now_ms();
        let floor = self.reset_floor(&period, now);
        Ok(self.store.budget_stats_period(
            &cfg,
            &limits,
            now,
            only_active_cycle,
            period.reset_day,
            floor,
        )?)
    }

    // ---- cleanup -------------------------------------------------------

    /// Weekly scan with OTP codes masked in the sample bodies (the scan
    /// itself is the TS-parity engine; masking happens at the IPC edge).
    pub fn weekly_scan(&self) -> CmdResult<WeeklyScanReport> {
        let mut report = self.store.weekly_scan(now_ms())?;
        for sample in report.buckets.iter_mut().flat_map(|b| b.samples.iter_mut()) {
            if let Some(code) = self
                .store
                .message(sample.sms_id)?
                .and_then(|m| m.otp)
                .map(|o| o.code)
            {
                sample.body = redact_otp_code(&sample.body, &code);
            }
        }
        Ok(report)
    }

    /// Deletes exactly the messages a fresh scan places in the chosen buckets;
    /// the frontend cannot name arbitrary message ids for cleanup.
    pub fn apply_cleanup(&mut self, buckets: &[CleanupBucketId]) -> CmdResult<usize> {
        let report = self.store.weekly_scan(now_ms())?;
        let ids: Vec<i64> = report
            .buckets
            .iter()
            .filter(|b| buckets.contains(&b.id))
            .flat_map(|b| b.message_ids.iter().copied())
            .collect();
        Ok(self.store.delete_messages(&ids)?)
    }

    // ---- OTP vault -----------------------------------------------------

    pub fn otp_items(&self) -> CmdResult<Vec<OtpItemView>> {
        self.require_vault()?;
        let items = self.store.otp_items(now_ms())?;
        Ok(items
            .into_iter()
            .map(|mut item| {
                let vault = self.vault.encrypt_otp(&item.otp.code);
                item.body = redact_otp_code(&item.body, &item.otp.code);
                item.otp.code = "\u{2022}".repeat(item.otp.code.chars().count());
                OtpItemView { item, vault }
            })
            .collect())
    }

    /// store.ts `purgeExpiredOtpMessages`: deletes OTP messages whose TTL
    /// (24 h for every extracted OTP) has passed, unless they also carry a
    /// transaction or reminder or are starred. Returns the number purged.
    pub fn purge_expired_otps(&mut self) -> CmdResult<usize> {
        Ok(self.store.purge_expired_otps(now_ms())?.len())
    }

    pub fn vault_reveal(&self, payload: &EncryptedOtpPayload) -> CmdResult<String> {
        self.require_vault()?;
        Ok(self.vault.decrypt_otp(payload)?.to_string())
    }

    // ---- translate -----------------------------------------------------

    pub fn translate(&self, text: &str) -> CmdResult<TranslationResult> {
        if text.chars().count() > MAX_TRANSLATE_CHARS {
            return Err(CmdError::invalid("text too long"));
        }
        Ok(translate_sms_to_english(text))
    }

    // ---- backup --------------------------------------------------------

    pub fn backup_create(&self, passphrase: &str) -> CmdResult<BackupFile> {
        let now = now_ms();
        let conn = self.store.connection();
        let snapshot = conn
            .unchecked_transaction()
            .map_err(sms_store::StoreError::from)?;
        let ids = |sql: &str| -> CmdResult<Vec<i64>> {
            let mut st = conn.prepare(sql).map_err(sms_store::StoreError::from)?;
            let v = st
                .query_map([], |r| r.get(0))
                .map_err(sms_store::StoreError::from)?
                .collect::<Result<Vec<i64>, _>>()
                .map_err(sms_store::StoreError::from)?;
            Ok(v)
        };
        let archive = self.store.vault_archive()?;
        let vaulted = self.vaulted_message_ids()?;
        let mut payload = sms_crypto::MySmsBackupPayload {
            schema_version: if archive.records.is_empty() { 2 } else { 3 },
            app: "mySMS".into(),
            created_at_ms: now,
            provider: sms_crypto::CloudBackupProvider::default(),
            messages: self.store.all_messages()?,
            archived_thread_ids: ids("SELECT thread_id FROM archived_threads ORDER BY thread_id")?,
            vault_thread_ids: self.store.vault_thread_ids()?,
            vault: None,
            blocked_senders: self.store.blocked_senders()?,
            completed_reminder_sms_ids: ids("SELECT msg_id FROM reminders_done ORDER BY msg_id")?,
            cycle_config: self.cycle_config()?,
            budget_limits: self.budget_limits()?,
            scan_schedule_day: String::new(),
            auto_translate_to_english: false,
            portfolio: Some(self.store.portfolio_data()?),
        };
        let legacy = |id| vaulted.contains(&id) && !archive.records.contains_key(&id);
        let before = payload.messages.len();
        payload.messages.retain(|m| !legacy(m.id));
        let vault_excluded = before - payload.messages.len();
        if let Some(portfolio) = &mut payload.portfolio {
            portfolio.stock_trades.retain(|t| !t.source_sms_id.is_some_and(legacy));
        }
        let present: std::collections::HashSet<_> = payload.messages.iter().map(|m| m.thread_id).collect();
        payload.vault_thread_ids.retain(|id| present.contains(id));
        if !archive.records.is_empty() {
            payload.vault = Some(archive);
        }
        snapshot.commit().map_err(sms_store::StoreError::from)?;
        let message_count = payload.messages.len();
        let (_, content) = sms_crypto::create_encrypted_backup(
            &payload,
            passphrase,
            sms_crypto::backup::WRITER_ITERATIONS,
        )?;
        Ok(BackupFile {
            filename: sms_crypto::build_backup_filename(now, self.store.tz_offset_min),
            content,
            message_count,
            vault_excluded,
        })
    }

    pub fn backup_restore(
        &mut self,
        content: &str,
        passphrase: &str,
    ) -> Result<RestoreReport, RestoreError> {
        if content.len() > MAX_BACKUP_BYTES {
            return Err(CmdError::invalid("backup too large").into());
        }
        let p = sms_crypto::restore_encrypted_backup(content, passphrase)?;
        let mut settings: Vec<(&str, String)> = Vec::new();
        if valid_day(p.cycle_config.upi)
            && valid_day(p.cycle_config.credit_card)
            && valid_day(p.cycle_config.savings_account)
        {
            settings.push((KEY_CYCLE, to_json(&p.cycle_config)?));
        }
        if valid_budget(&p.budget_limits) {
            settings.push((KEY_BUDGET, to_json(&p.budget_limits)?));
        }
        // One atomic merge: validated first, id collisions remapped, nothing
        // written if anything is invalid.
        let o = self.store.restore_merge_with_key(
            &sms_store::RestoreInput {
                messages: &p.messages,
                archived_thread_ids: &p.archived_thread_ids,
                blocked_senders: &p.blocked_senders,
                completed_reminder_ids: &p.completed_reminder_sms_ids,
                settings: &settings,
                vault_thread_ids: &p.vault_thread_ids,
            },
            p.portfolio.as_ref(),
            p.vault.as_ref(),
            self.message_vault_key().as_deref(),
        )?;
        Ok(RestoreReport {
            ingest: o.ingest,
            archived_threads: o.archived_threads,
            vault_threads: o.vault_threads,
            blocked_senders: o.blocked_senders,
            remapped_messages: o.remapped_messages,
            skipped_portfolio: o.skipped_portfolio,
        })
    }

    /// Restore; on Android an "unlock first" refusal holds the backup and returns Ok(None).
    /// An ambiguous-trade refusal also holds the backup for a retry after duplicate deletion.
    pub fn backup_restore_or_hold(
        &mut self,
        content: Zeroizing<String>,
        passphrase: Zeroizing<String>,
    ) -> Result<Option<RestoreReport>, RestoreError> {
        self.pending_restore = None;
        self.hold_or_restore(content, passphrase, None)
    }

    /// `proceed=false` drops the held backup. `proceed=true` runs it once with the session key now open.
    pub fn backup_restore_resume(
        &mut self,
        proceed: bool,
    ) -> Result<Option<RestoreReport>, RestoreError> {
        let pending = self.pending_restore.take();
        if !proceed {
            return Ok(None);
        }
        let p = pending
            .and_then(|p| p.take_if_valid())
            .ok_or_else(|| CmdError("No restore is waiting. Choose the backup again.".into()))?;
        self.hold_or_restore(p.content, p.passphrase, Some(p.until))
    }

    /// Step (a)+(b) of candidate deletion: verify the held restore is present, unexpired, and
    /// owns `candidate_id`, reserve the message and extend/reserve the held restore before any
    /// provider or store deletion occurs.
    pub fn begin_restore_delete(
        &mut self,
        restore_id: u64,
        candidate_id: i64,
    ) -> Result<(Vec<ProviderRef>, Vec<ProviderRef>), RestoreError> {
        let ttl = self.pending_restore_ttl_ms;
        let check = self
            .pending_restore
            .as_ref()
            .ok_or("No restore is waiting. Choose the backup again.")
            .and_then(|p| p.begin_delete(restore_id, candidate_id, ttl));
        if let Err(msg) = check {
            if self
                .pending_restore
                .as_ref()
                .is_some_and(|p| !p.is_present_raw())
            {
                self.pending_restore = None;
            }
            return Err(CmdError(msg.into()).into());
        }
        let (_reserved, busy) = self.reserve_delete(&[candidate_id])?;
        if !busy.is_empty() {
            if let Some(p) = &self.pending_restore {
                p.set_reserved(false, Some(ttl));
            }
            return Err(CmdError("This message is currently being sent; try again.".into()).into());
        }
        match (self.provider_refs(&[candidate_id]), self.mms_refs(&[candidate_id])) {
            (Ok(sms), Ok(mms)) => Ok((sms, mms)),
            (Err(e), _) | (_, Err(e)) => {
                self.cancel_restore_delete(candidate_id);
                Err(e.into())
            }
        }
    }

    pub fn cancel_restore_delete(&mut self, candidate_id: i64) {
        self.release_delete(&[candidate_id]);
        if let Some(p) = &self.pending_restore {
            p.set_reserved(false, Some(self.pending_restore_ttl_ms));
        }
    }

    /// Step (c)+(d) of candidate deletion: delete the reserved candidate and retry the held restore.
    pub fn finish_restore_delete(
        &mut self,
        candidate_id: i64,
    ) -> Result<Option<RestoreReport>, RestoreError> {
        self.release_delete(&[candidate_id]);
        if !self
            .pending_restore
            .as_ref()
            .is_some_and(PendingRestore::is_reserved)
        {
            return Err(CmdError("No restore is waiting. Choose the backup again.".into()).into());
        }
        let deleted = self.delete_messages(&[candidate_id])?;
        let kept = self.existing(&[candidate_id])?;
        if deleted == 0 || !kept.is_empty() {
            if let Some(p) = &self.pending_restore {
                p.set_reserved(false, Some(self.pending_restore_ttl_ms));
            }
            return Err(
                CmdError("Could not delete the message from the system SMS store; it is kept. Try again.".into())
                    .into(),
            );
        }
        self.backup_restore_resume(true)
    }

    /// Atomically verify/reserve the held restore, delete one duplicate candidate, and retry.
    pub fn restore_delete_candidate(
        &mut self,
        restore_id: u64,
        candidate_id: i64,
    ) -> Result<Option<RestoreReport>, RestoreError> {
        self.begin_restore_delete(restore_id, candidate_id)?;
        self.finish_restore_delete(candidate_id)
    }

    fn set_pending_restore(
        &mut self,
        restore_id: u64,
        content: Zeroizing<String>,
        passphrase: Zeroizing<String>,
        candidate_ids: Vec<i64>,
        until: std::time::Instant,
    ) -> Result<(), RestoreError> {
        if std::time::Instant::now() >= until {
            self.pending_restore = None;
            return Err(CmdError("No restore is waiting. Choose the backup again.".into()).into());
        }
        self.pending_restore = Some(
            PendingRestore::new(HeldRestore {
                restore_id,
                content,
                passphrase,
                candidate_ids,
                until,
                reserved: false,
            })
            .map_err(|_| CmdError("Could not hold the restore session".into()))?,
        );
        Ok(())
    }

    fn hold_or_restore(
        &mut self,
        content: Zeroizing<String>,
        passphrase: Zeroizing<String>,
        until: Option<std::time::Instant>,
    ) -> Result<Option<RestoreReport>, RestoreError> {
        let ttl = self.pending_restore_ttl_ms;
        let deadline = || {
            until.unwrap_or_else(|| {
                std::time::Instant::now() + std::time::Duration::from_millis(ttl)
            })
        };
        match self.backup_restore(&content, &passphrase) {
            Err(RestoreError::Message { ref message })
                if self.caps.platform == "android"
                    && message.contains(sms_store::UNLOCK_TO_MERGE) =>
            {
                self.set_pending_restore(0, content, passphrase, Vec::new(), deadline())?;
                Ok(None)
            }
            Err(RestoreError::AmbiguousTradeSource {
                message,
                candidates,
                ..
            }) => {
                let restore_id = self.next_restore_id;
                self.next_restore_id = self.next_restore_id.wrapping_add(1).max(1);
                let candidate_ids: Vec<i64> = candidates.iter().map(|c| c.message_id).collect();
                self.set_pending_restore(restore_id, content, passphrase, candidate_ids, deadline())?;
                Err(RestoreError::AmbiguousTradeSource {
                    message,
                    restore_id,
                    candidates,
                })
            }
            other => other.map(Some),
        }
    }

    // ---- dev -----------------------------------------------------------

    pub fn import_seed(&mut self) -> CmdResult<IngestReport> {
        if !seed_allowed() {
            return Err(CmdError("import_seed is disabled in this build".into()));
        }
        Ok(self
            .store
            .ingest_batch(&sms_testdata::seed::create_seed_messages(now_ms()))?)
    }
}

/// `import_seed` exists only in debug builds or with `--features dev-seed`.
pub const fn seed_allowed() -> bool {
    cfg!(debug_assertions) || cfg!(feature = "dev-seed")
}

/// The aggregate of the vaulted transactions while the vault is locked. Card payments and own-account transfers
/// count as items but not in the amounts, like everywhere else in finance. Periods follow the local calendar
/// (`tz_offset_min`), except the week, which is the last seven days.
fn locked_vault_finance(
    hidden: &[sms_types::FinanceTransactionItem],
    now_ms: i64,
    tz_offset_min: i32,
) -> sms_types::LockedVaultFinance {
    use sms_types::time::{DAY_MS, days_from_civil, local_date};
    use sms_types::{LockedVaultFinance, PeriodTotals, TxnDirection};
    let (year, month, day) = local_date(now_ms, tz_offset_min);
    let local_midnight = |days: i64| days * DAY_MS - i64::from(tz_offset_min) * 60_000;
    let starts = [
        local_midnight(days_from_civil(year, month, day)),
        now_ms - 7 * DAY_MS,
        local_midnight(days_from_civil(year, month, 1)),
        local_midnight(days_from_civil(year, 1, 1)),
        i64::MIN,
    ];
    let mut out = LockedVaultFinance {
        items: hidden.len() as i64,
        ..Default::default()
    };
    for t in hidden.iter().filter(|t| t.txn.kind.is_none() && t.txn.currency == "INR") {
        let (year, month, _) = local_date(t.timestamp_ms, tz_offset_min);
        let bucket = out.months.entry(format!("{year:04}-{month:02}")).or_default();
        let totals: [&mut PeriodTotals; 6] = [
            &mut out.today,
            &mut out.week,
            &mut out.month,
            &mut out.year,
            &mut out.all,
            bucket,
        ];
        for (period, start) in totals.into_iter().zip(starts.into_iter().chain([i64::MIN])) {
            if t.timestamp_ms < start {
                continue;
            }
            match t.txn.direction {
                TxnDirection::Debit => period.debit += t.txn.amount,
                TxnDirection::Credit => period.credit += t.txn.amount,
                TxnDirection::Unknown => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn vault_session_emits_lock_event_on_expiry_and_close_but_not_replace_or_drop() {
        let mut c = Core::new(Store::open_in_memory(330).unwrap());
        let events = Arc::new(AtomicUsize::new(0));
        let events_cb = Arc::clone(&events);
        c.set_emitter(Arc::new(move |name, _| {
            if name == "vault-locked" {
                events_cb.fetch_add(1, Ordering::SeqCst);
            }
        }));

        // Replacing an open session does not fire vault-locked.
        c.set_vault_session(60_000, Some(Zeroizing::new([1u8; 32]))).unwrap();
        c.set_vault_session(60_000, Some(Zeroizing::new([1u8; 32]))).unwrap();
        assert_eq!(events.load(Ordering::SeqCst), 0);

        // Explicit close (or app pause) emits vault-locked once.
        c.set_vault_session(0, None).unwrap();
        assert_eq!(events.load(Ordering::SeqCst), 1);

        // Closing again when already locked is a no-op.
        c.set_vault_session(0, None).unwrap();
        assert_eq!(events.load(Ordering::SeqCst), 1);

        // Session expiry timer emits vault-locked while idle.
        c.set_vault_session(40, Some(Zeroizing::new([1u8; 32]))).unwrap();
        std::thread::sleep(Duration::from_millis(120));
        assert!(!c.vault_session_open());
        assert_eq!(events.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn pending_restore_clears_at_deadline_and_on_open_session_lock_only() {
        let mut c = Core::with_capabilities(
            Store::open_in_memory(330).unwrap(),
            Capabilities {
                platform: "android",
                can_send: true,
                read_only: false,
                ..platform_capabilities()
            },
        );
        c.set_restore_hold_ttl_ms(50);

        // Held while locked (waiting for biometric/PIN after picker): closing an already-closed
        // session (as Android onPause does during ConfirmCredential) must keep the hold.
        c.set_pending_restore(
            1,
            Zeroizing::new("backup-bytes".into()),
            Zeroizing::new("secret-pass".into()),
            vec![10],
            std::time::Instant::now() + Duration::from_millis(50),
        )
        .unwrap();
        assert!(c.pending_restore_present_raw());
        c.set_vault_session(0, None).unwrap();
        assert!(c.pending_restore_present_raw());

        // Idle past deadline: scheduled timer clears/zeroizes without any resume call.
        std::thread::sleep(Duration::from_millis(130));
        assert!(!c.pending_restore_present_raw());

        // Held while vault session is open (duplicate chooser): locking the session clears it immediately.
        c.set_restore_hold_ttl_ms(60_000);
        c.set_vault_session(60_000, Some(Zeroizing::new([9u8; 32]))).unwrap();
        c.set_pending_restore(
            2,
            Zeroizing::new("backup-bytes".into()),
            Zeroizing::new("secret-pass".into()),
            vec![10],
            std::time::Instant::now() + Duration::from_millis(60_000),
        )
        .unwrap();
        assert!(c.pending_restore_present_raw());
        c.set_vault_session(0, None).unwrap();
        assert!(!c.pending_restore_present_raw());
    }
}
