//! Wire types shared by the Rust commands and the Kotlin plugin (camelCase JSON).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub sub_id: i32,
    /// 0-based SIM slot.
    pub slot: i32,
    pub carrier: String,
}

/// What the Android shell can do right now.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Snipt holds `android.app.role.SMS`.
    pub default_sms_role: bool,
    /// Telephony feature present and SEND_SMS granted.
    pub can_send: bool,
    /// Active SIM count (0 when READ_PHONE_STATE is not granted).
    pub sim_slots: u8,
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    /// MMS receive available (S15: default-SMS role + RECEIVE_MMS).
    pub mms: bool,
    /// POST_NOTIFICATIONS granted (always true below API 33).
    pub notifications: bool,
    #[serde(default)]
    pub contacts_granted: bool,
    #[serde(default)]
    pub phone_granted: bool,
    #[serde(default)]
    pub sms_granted: bool,
    #[serde(default)]
    pub notifications_granted: bool,
    #[serde(default)]
    pub notification_listener_enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RoleResult {
    pub held: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendRequest {
    /// Store id of the queued outgoing message (`queue_outgoing`).
    pub id: i64,
    pub address: String,
    pub body: String,
    pub sim_slot: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CopyRequest {
    pub text: String,
    /// Wipe delay; clamped to 5..=120 s by the shell, default 30 s.
    #[serde(default)]
    pub clear_after_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SecureScope {
    /// A sensitive screen (OTP vault) is showing.
    Vault,
    /// User preference: secure every screen.
    Global,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SecureRequest {
    pub scope: SecureScope,
    pub on: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToggleRequest {
    pub on: bool,
}

/// Status/navigation bar icon style: `light` = light background, dark icons.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemBarsRequest {
    pub light: bool,
}

/// Home-screen widget snapshot (JSON built by the web UI; masked, no OTPs).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetRequest {
    pub snapshot: String,
    #[serde(default)]
    pub epoch: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetEpochResult {
    pub epoch: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetContactsRequest {
    pub contacts: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackRequest {
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PowerState {
    pub power_save: bool,
    /// `PowerManager.getCurrentThermalStatus()` (0 none .. 6 shutdown).
    pub thermal: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadNotification {
    pub thread_id: i64,
    pub sms_id: i64,
}

/// Conversations whose posted notifications must go.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadIds {
    pub thread_ids: Vec<i64>,
}

/// Vaulted thread ids pushed to the home-screen widget; `replace = false` unions into the stored set.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetVaultSync {
    pub thread_ids: Vec<i64>,
    pub replace: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultPreviewCleanup {
    pub notifications_cleared: bool,
    pub widgets_cleared: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderIds {
    pub provider_ids: Vec<i64>,
    /// Ids are `content://mms` rows (S15) instead of `content://sms`.
    #[serde(default)]
    pub mms: bool,
}

/// Outcome of one provider row write (`ok` = verified changed/gone).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRowResult {
    pub provider_id: i64,
    pub ok: bool,
}

/// Per-row results of `providerMarkRead` / `providerDelete`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderResults {
    #[serde(default)]
    pub results: Vec<ProviderRowResult>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: i64,
    pub skipped: i64,
}

/// Draft handed over by another app (SENDTO sms:/smsto:, SEND text/plain).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Compose {
    pub present: bool,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub body: String,
    /// Tab a home-screen widget asked to open ("inbox" / "finance" / "budget" / "compose" / "settings"), or "".
    #[serde(default)]
    pub tab: String,
    /// Thread a home-screen widget row asked to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    #[serde(default)]
    pub ok: bool,
}

/// Storage Access Framework save (`ACTION_CREATE_DOCUMENT`): the user picks
/// the destination (local folder, Drive, OneDrive, Dropbox, any provider), then
/// the shell streams `content` into it through `ContentResolver`. The content
/// is the already-encrypted backup envelope; it is never logged.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SafSaveRequest {
    /// Suggested file name (`EXTRA_TITLE`).
    pub name: String,
    pub content: String,
}

// `content` is ciphertext, but keep it out of any `{:?}` log regardless.
impl std::fmt::Debug for SafSaveRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SafSaveRequest")
            .field("name", &self.name)
            .field("content", &format_args!("<{} bytes>", self.content.len()))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SafSaveResult {
    /// The user dismissed the picker; nothing was written.
    pub cancelled: bool,
}

/// Result of `ACTION_OPEN_DOCUMENT`: the chosen file's name and text.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SafOpenResult {
    pub cancelled: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub content: String,
}

impl std::fmt::Debug for SafOpenResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SafOpenResult")
            .field("cancelled", &self.cancelled)
            .field("name", &self.name)
            .field("content", &format_args!("<{} bytes>", self.content.len()))
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Contact {
    pub name: String,
    pub numbers: Vec<String>,
    pub starred: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Contacts {
    pub contacts: Vec<Contact>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CompanionReplyResult {
    pub sent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configured: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultAttempt {
    pub attempt_id: i64,
}

#[cfg(test)]
mod tests {
    use super::Compose;

    #[test]
    fn compose_preserves_widget_thread_id() {
        let from_kotlin = r#"{"present":false,"tab":"inbox","threadId":42}"#;
        let parsed: Compose = serde_json::from_str(from_kotlin).expect("deserialize Compose");
        assert_eq!(parsed.tab, "inbox");
        assert_eq!(parsed.thread_id, Some(42));
        let to_webview = serde_json::to_value(&parsed).expect("serialize Compose");
        assert_eq!(to_webview["threadId"], 42);

        let empty = serde_json::to_value(Compose::default()).expect("serialize default Compose");
        assert!(empty.get("threadId").is_none());
    }
}

/// Self-update check (Android): `version` is set only when a newer release exists.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub current: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default)]
    pub notes: String,
    /// Download size in bytes.
    #[serde(default)]
    pub size: u64,
}
