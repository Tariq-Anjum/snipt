//! Webview-facing commands (`plugin:telephony|<name>`). Each runs the
//! (blocking) native call off the IPC thread.

use tauri::{AppHandle, Runtime, command};

use crate::models::*;
use crate::{Error, Result, TelephonyExt};

async fn blocking<R, T, F>(app: AppHandle<R>, f: F) -> Result<T>
where
    R: Runtime,
    T: Send + 'static,
    F: FnOnce(&AppHandle<R>) -> Result<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || f(&app))
        .await
        .map_err(|_| Error::Unsupported)?
}

#[command]
pub(crate) async fn request_default_sms_role<R: Runtime>(app: AppHandle<R>) -> Result<RoleResult> {
    blocking(app, |a| a.telephony().request_default_sms_role()).await
}

#[command]
pub(crate) async fn status<R: Runtime>(app: AppHandle<R>) -> Result<Status> {
    blocking(app, |a| a.telephony().status()).await
}

#[command]
pub(crate) async fn copy_sensitive<R: Runtime>(
    app: AppHandle<R>,
    text: String,
    clear_after_ms: Option<u64>,
) -> Result<Done> {
    blocking(app, move |a| {
        a.telephony().copy_sensitive(CopyRequest {
            text,
            clear_after_ms,
        })
    })
    .await
}

#[command]
pub(crate) async fn set_secure<R: Runtime>(
    app: AppHandle<R>,
    scope: SecureScope,
    on: bool,
) -> Result<Done> {
    blocking(app, move |a| {
        a.telephony().set_secure(SecureRequest { scope, on })
    })
    .await
}

#[command]
pub(crate) async fn display_boost<R: Runtime>(app: AppHandle<R>, on: bool) -> Result<Done> {
    blocking(app, move |a| {
        a.telephony().display_boost(ToggleRequest { on })
    })
    .await
}

#[command]
pub(crate) async fn set_system_bars<R: Runtime>(app: AppHandle<R>, light: bool) -> Result<Done> {
    blocking(app, move |a| {
        a.telephony().set_system_bars(SystemBarsRequest { light })
    })
    .await
}

/// Largest widget snapshot accepted from the webview.
const MAX_WIDGET_SNAPSHOT: usize = 16 * 1024;

#[command]
pub(crate) async fn update_widgets<R: Runtime>(
    app: AppHandle<R>,
    snapshot: String,
    epoch: Option<i64>,
) -> Result<Done> {
    if snapshot.len() > MAX_WIDGET_SNAPSHOT {
        return Ok(Done { ok: false });
    }
    blocking(app, move |a| {
        a.telephony()
            .update_widgets(WidgetRequest { snapshot, epoch })
    })
    .await
}

#[command]
pub(crate) async fn widget_epoch<R: Runtime>(app: AppHandle<R>) -> Result<WidgetEpochResult> {
    blocking(app, |a| a.telephony().widget_epoch()).await
}

#[command]
pub(crate) async fn sync_widget_contacts<R: Runtime>(
    app: AppHandle<R>,
    contacts: std::collections::BTreeMap<String, String>,
) -> Result<Done> {
    blocking(app, move |a| {
        a.telephony()
            .sync_widget_contacts(WidgetContactsRequest { contacts })
    })
    .await
}

#[command]
pub(crate) async fn take_compose<R: Runtime>(app: AppHandle<R>) -> Result<Compose> {
    blocking(app, |a| a.telephony().take_compose()).await
}

#[command]
pub(crate) async fn import_inbox<R: Runtime>(app: AppHandle<R>) -> Result<ImportResult> {
    blocking(app, |a| a.telephony().import_inbox()).await
}

#[command]
pub(crate) async fn request_permissions<R: Runtime>(
    app: AppHandle<R>,
    set: Vec<String>,
) -> Result<Status> {
    blocking(app, move |app| {
        app.telephony()
            .call("requestPermissions", serde_json::json!({"set": set}))
    })
    .await
}

#[command]
pub(crate) async fn list_contacts<R: Runtime>(app: AppHandle<R>) -> Result<Contacts> {
    blocking(app, move |app| app.telephony().call("listContacts", ())).await
}

#[command]
pub(crate) async fn open_notification_listener_settings<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Done> {
    blocking(app, move |app| {
        app.telephony().call("openNotificationListenerSettings", ())
    })
    .await
}

#[command]
pub(crate) async fn open_default_sms_app_settings<R: Runtime>(app: AppHandle<R>) -> Result<Done> {
    blocking(app, move |app| {
        app.telephony().call("openDefaultSmsAppSettings", ())
    })
    .await
}

#[command]
pub(crate) async fn open_app_notification_settings<R: Runtime>(
    app: AppHandle<R>,
    package: String,
) -> Result<Done> {
    blocking(app, move |app| {
        app.telephony().call(
            "openAppNotificationSettings",
            serde_json::json!({"packageName": package}),
        )
    })
    .await
}

#[command]
pub(crate) async fn open_sms_conversation<R: Runtime>(app: AppHandle<R>, address: String) -> Result<Done> {
    blocking(app, move |app| app.telephony().call("openSmsConversation", serde_json::json!({"address": address}))).await
}

/// Opens an https link in the phone's browser. Which sites are trusted is the UI's allow-list; this only
/// refuses anything that is not a plain https URL (no other scheme, no credentials in it, no control characters).
pub(crate) fn plain_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= 2048
        && !authority.is_empty()
        && !authority.contains('@')
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[command]
pub(crate) async fn open_url<R: Runtime>(app: AppHandle<R>, url: String) -> Result<Done> {
    if !plain_https_url(&url) {
        return Err(Error::InvalidUrl);
    }
    blocking(app, move |app| {
        app.telephony()
            .call("openUrl", serde_json::json!({"url": url}))
    })
    .await
}

#[command]
pub(crate) async fn companion_reply<R: Runtime>(
    app: AppHandle<R>,
    conversation_key: String,
    address: String,
    body: String,
) -> Result<CompanionReplyResult> {
    blocking(app, move |app| app.telephony().call("companionReply", serde_json::json!({"conversationKey": conversation_key, "address": address, "body": body}))).await
}

#[command]
pub(crate) async fn set_notification_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: std::collections::BTreeMap<String, bool>,
) -> Result<Done> {
    blocking(app, move |app| {
        app.telephony().call(
            "setNotificationSettings",
            serde_json::json!({"settings": settings}),
        )
    })
    .await
}

#[command]
pub(crate) async fn set_messaging_prefs<R: Runtime>(
    app: AppHandle<R>,
    settings: serde_json::Map<String, serde_json::Value>,
) -> Result<Done> {
    blocking(app, move |app| {
        app.telephony().call(
            "setMessagingPrefs",
            serde_json::json!({"settings": settings}),
        )
    })
    .await
}

#[command]
pub(crate) async fn biometric_unlock<R: Runtime>(
    app: AppHandle<R>,
    reason: String,
    configure: Option<bool>,
    attempt_id: Option<i64>,
) -> Result<VaultResult> {
    blocking(app, move |app| {
        app.telephony().call(
            "biometricUnlock",
            serde_json::json!({"reason": reason, "configure": configure.unwrap_or(false), "attemptId": attempt_id}),
        )
    })
    .await
}

#[command]
pub(crate) async fn vault_key<R: Runtime>(app: AppHandle<R>) -> Result<VaultResult> {
    blocking(app, move |app| app.telephony().call("vaultKey", ())).await
}

#[command]
pub(crate) async fn vault_pin<R: Runtime>(
    app: AppHandle<R>,
    pin: String,
    configure: Option<bool>,
    attempt_id: Option<i64>,
) -> Result<VaultResult> {
    blocking(app, move |app| {
        app.telephony().call(
            "vaultPin",
            serde_json::json!({"pin": pin, "configure": configure.unwrap_or(false), "attemptId": attempt_id}),
        )
    })
    .await
}

#[command]
pub(crate) async fn vault_lock<R: Runtime>(app: AppHandle<R>) -> Result<Done> {
    blocking(app, move |app| app.telephony().call("vaultLock", ())).await
}

#[command]
pub(crate) async fn vault_restore_begin<R: Runtime>(app: AppHandle<R>) -> Result<VaultAttempt> {
    blocking(app, move |app| app.telephony().call("vaultRestoreBegin", ())).await
}

#[command]
pub(crate) async fn vault_restore_abort<R: Runtime>(
    app: AppHandle<R>,
    attempt_id: Option<i64>,
) -> Result<Done> {
    blocking(app, move |app| {
        app.telephony().call(
            "vaultRestoreAbort",
            serde_json::json!({"attemptId": attempt_id}),
        )
    })
    .await
}

#[command]
pub(crate) async fn vault_reset<R: Runtime>(app: AppHandle<R>, pin: Option<String>) -> Result<VaultResult> {
    blocking(app, move |app| {
        app.telephony()
            .call("vaultReset", serde_json::json!({"pin": pin.unwrap_or_default()}))
    })
    .await
}

/// Snipt's newest GitHub release, if it is newer than this app (Android and Linux).
#[command]
pub(crate) async fn check_update<R: Runtime>(app: AppHandle<R>) -> Result<UpdateCheck> {
    let current = app.package_info().version.to_string();
    blocking(app, move |a| a.telephony().check_update(&current)).await
}

/// Downloads and checks the offered release. Android then asks the user to install it (`ok: false`: Android's
/// "install unknown apps" screen was opened first); Linux installs it for this user and needs a restart.
#[command]
pub(crate) async fn install_update<R: Runtime>(app: AppHandle<R>) -> Result<Done> {
    blocking(app, |a| a.telephony().install_update()).await
}

/// Linux: quits and starts the updated Snipt.
#[command]
pub(crate) async fn relaunch<R: Runtime>(app: AppHandle<R>) -> Result<Done> {
    app.telephony().relaunch()?;
    app.exit(0);
    Ok(Done { ok: true })
}

#[cfg(test)]
mod tests {
    use super::plain_https_url;

    #[test]
    fn only_plain_https_links_open() {
        assert!(plain_https_url("https://www.hdfcbank.com/pay?id=1#top"));
        assert!(!plain_https_url("http://www.hdfcbank.com"));
        assert!(!plain_https_url("intent://x#Intent;scheme=https;end"));
        assert!(!plain_https_url("javascript:alert(1)"));
        assert!(!plain_https_url("https://"));
        assert!(!plain_https_url("https://bank.com@evil.example/"));
        assert!(!plain_https_url("https://bank.com/a b"));
        assert!(!plain_https_url(&format!("https://a.com/{}", "x".repeat(2100))));
    }
}
