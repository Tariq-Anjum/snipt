//! Tauri command surface (PLAN S8). Each command is a thin async wrapper over
//! a [`Core`](crate::core::Core) method run on a blocking thread.

use sms_crypto::EncryptedOtpPayload;
use sms_engine::budget::BudgetPlannerSummary;
use sms_engine::cleanup::{CleanupBucketId, WeeklyScanReport};
use sms_engine::inbox::ReminderItem;
use sms_engine::translate::TranslationResult;
use sms_store::{
    InboxCounts, IngestReport, MessageCursor, OutgoingSms, SendStatus, ThreadCursor, ThreadPage,
    ThreadRow,
};
use sms_types::{BudgetLimits, FinanceSummary, PaymentCycleConfig};
use std::collections::HashSet;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_telephony::TelephonyExt;

use tauri_plugin_telephony::models::{BackRequest, PowerState, ProviderIds, ReadNotification, SendRequest, ThreadIds, VaultPreviewCleanup};
#[cfg(target_os = "android")]
use tauri_plugin_telephony::models::WidgetVaultSync;
use zeroize::Zeroizing;

use crate::core::{
    AppSettings, AppState, BackupFile, Capabilities, MessagesPage, OtpItemView, OutgoingResult,
    RestoreReport,
};
use crate::error::{CmdError, CmdResult, RestoreError};
use crate::picker;

#[tauri::command]
pub async fn threads_page(
    state: State<'_, AppState>,
    filter: String,
    tab: Option<sms_types::InboxTab>,
    sim: Option<u8>,
    after: Option<ThreadCursor>,
    limit: Option<usize>,
) -> CmdResult<ThreadPage> {
    state
        .run(move |c| c.threads_page_with_tab(&filter, tab, sim, after, limit))
        .await
}

#[tauri::command]
pub async fn messages_page(
    state: State<'_, AppState>,
    thread_id: i64,
    before: Option<MessageCursor>,
    limit: Option<usize>,
) -> CmdResult<MessagesPage> {
    state
        .run(move |c| c.messages_page(thread_id, before, limit))
        .await
}

#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    filter: String,
    tab: Option<sms_types::InboxTab>,
    sim: Option<u8>,
    query: String,
    limit: Option<usize>,
    offset: Option<usize>,
) -> CmdResult<Vec<ThreadRow>> {
    state
        .run(move |c| c.search_with_tab(&filter, tab, sim, &query, limit, offset))
        .await
}

/// Run a blocking native (Kotlin) call off the async runtime. Native
/// failures are not fatal to the store operation that preceded them.
async fn native<R: Runtime, T: Send + 'static>(
    app: &AppHandle<R>,
    f: impl FnOnce(&AppHandle<R>) -> T + Send + 'static,
) -> Option<T> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || f(&app))
        .await
        .ok()
}

/// Provider rows (Android default-SMS app) changed successfully by a native
/// mark-read / delete call. Any failure (role lost, provider write refused,
/// IPC error) leaves the id out, so its local row stays as it was.
async fn provider_ok<R: Runtime>(
    app: &AppHandle<R>,
    ids: Vec<i64>,
    mms: bool,
    delete: bool,
) -> HashSet<i64> {
    if ids.is_empty() {
        return HashSet::new();
    }
    let res = native(app, move |a| {
        let req = ProviderIds {
            provider_ids: ids,
            mms,
        };
        if delete {
            a.telephony().provider_delete(req)
        } else {
            a.telephony().provider_mark_read(req)
        }
    })
    .await;
    match res {
        Some(Ok(r)) => r
            .results
            .into_iter()
            .filter(|x| x.ok)
            .map(|x| x.provider_id)
            .collect(),
        _ => HashSet::new(),
    }
}

/// Provider first (Android), then the store: a message whose provider row
/// could not be marked read stays unread locally and the call fails, so the
/// UI keeps it retryable instead of reporting a success the next default
/// SMS app would not see. Desktop has no provider.
#[tauri::command]
pub async fn mark_read<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    sms_id: i64,
) -> CmdResult<bool> {
    let (sms, mms) = state
        .run(move |c| Ok((c.provider_refs(&[sms_id])?, c.mms_refs(&[sms_id])?)))
        .await?;
    if cfg!(target_os = "android") {
        for (refs, is_mms) in [(sms, false), (mms, true)] {
            let want: Vec<i64> = refs.iter().map(|r| r.provider_id).collect();
            let ok = provider_ok(&app, want.clone(), is_mms, false).await;
            if !want.iter().all(|p| ok.contains(p)) {
                return Err(CmdError(
                    "Could not mark the message read in the system SMS store; try again.".into(),
                ));
            }
        }
    }
    let (read, changed) = state.run(move |c| c.mark_read_notification(sms_id)).await?;
    if let Some(thread_id) = changed.filter(|_| cfg!(target_os = "android")) {
        native(&app, move |a| a.telephony().cancel_read_notification(ReadNotification { thread_id, sms_id })).await;
    }
    Ok(read)
}

#[tauri::command]
pub async fn star(state: State<'_, AppState>, sms_id: i64, starred: bool) -> CmdResult<bool> {
    state.run(move |c| c.star(sms_id, starred)).await
}

#[tauri::command]
pub async fn archive(state: State<'_, AppState>, thread_id: i64, archived: bool) -> CmdResult<()> {
    state.run(move |c| c.archive(thread_id, archived)).await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultMoveOutcome {
    message_ids: Vec<i64>,
    database_cleanup_failed: bool,
    notification_cleanup_failed: bool,
    widget_cleanup_failed: bool,
}

#[tauri::command]
pub async fn set_threads_vaulted<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    thread_ids: Vec<i64>,
    vaulted: bool,
) -> CmdResult<VaultMoveOutcome> {
    let moved = thread_ids.clone();
    let saved = state.run(move |c| c.set_threads_vaulted(&thread_ids, vaulted)).await?;
    if !vaulted && cfg!(target_os = "android") && !moved.is_empty() {
        let _ = native(&app, move |a| {
            a.telephony().unvault_threads(ThreadIds { thread_ids: moved })
        })
        .await;
        return Ok(finish_vault_move(saved, false, || async { None }).await);
    }
    Ok(finish_vault_move(saved, vaulted && cfg!(target_os = "android"), || {
        cancel_notifications_for_vault(&app, moved.clone())
    }).await)
}

async fn clear_vault_previews<F>(
    clear_previews: bool,
    mut attempt: impl FnMut() -> F,
) -> VaultPreviewCleanup
where
    F: std::future::Future<Output = Option<VaultPreviewCleanup>>,
{
    let mut cleared = VaultPreviewCleanup {
        notifications_cleared: !clear_previews,
        widgets_cleared: !clear_previews,
    };
    if clear_previews {
        for _ in 0..2 {
            if let Some(done) = attempt().await {
                cleared.notifications_cleared |= done.notifications_cleared;
                cleared.widgets_cleared |= done.widgets_cleared;
            }
            if cleared.notifications_cleared && cleared.widgets_cleared {
                break;
            }
        }
    }
    cleared
}

async fn cancel_notifications_for_vault<R: Runtime>(
    app: &AppHandle<R>,
    thread_ids: Vec<i64>,
) -> Option<VaultPreviewCleanup> {
    native(app, move |a| a.telephony().cancel_notifications(ThreadIds { thread_ids }))
        .await
        .and_then(Result::ok)
}

#[cfg(target_os = "android")]
async fn sync_widget_vault<R: Runtime>(
    app: &AppHandle<R>,
    thread_ids: Vec<i64>,
    replace: bool,
) -> Option<VaultPreviewCleanup> {
    native(app, move |a| {
        a.telephony()
            .sync_widget_vault(WidgetVaultSync { thread_ids, replace })
    })
    .await
    .and_then(Result::ok)
}

#[cfg(not(target_os = "android"))]
async fn sync_widget_vault<R: Runtime>(
    _app: &AppHandle<R>,
    _thread_ids: Vec<i64>,
    _replace: bool,
) -> Option<VaultPreviewCleanup> {
    None
}

#[cfg(any(target_os = "android", test))]
fn run_sync_attempts(
    vault_threads: Result<Vec<i64>, CmdError>,
    mut attempt: impl FnMut(Vec<i64>, bool) -> Option<VaultPreviewCleanup>,
) {
    let (thread_ids, replace) = match vault_threads {
        Ok(ids) => (ids, true),
        Err(_) => (Vec::new(), false),
    };
    for _ in 0..2 {
        if attempt(thread_ids.clone(), replace).is_some_and(|done| done.widgets_cleared) {
            break;
        }
    }
}

#[cfg(target_os = "android")]
pub(crate) fn sync_widget_vault_on_start<R: Runtime>(app: &AppHandle<R>, state: &AppState) {
    run_sync_attempts(state.with_core(|c| c.vault_thread_ids()), |thread_ids, replace| {
        app.telephony()
            .sync_widget_vault(WidgetVaultSync { thread_ids, replace })
            .ok()
    });
}

async fn finish_vault_move<F>(
    saved: sms_store::VaultMove,
    clear_previews: bool,
    attempt: impl FnMut() -> F,
) -> VaultMoveOutcome
where
    F: std::future::Future<Output = Option<VaultPreviewCleanup>>,
{
    let cleared = clear_vault_previews(clear_previews, attempt).await;
    VaultMoveOutcome {
        message_ids: saved.message_ids,
        database_cleanup_failed: saved.database_cleanup_failed,
        notification_cleanup_failed: !cleared.notifications_cleared,
        widget_cleanup_failed: !cleared.widgets_cleared,
    }
}

struct RestoreRun<T> {
    result: Result<T, RestoreError>,
    vault_threads: Result<Vec<i64>, CmdError>,
}

fn run_restore_collecting_vault<T>(
    core: &mut crate::core::Core,
    f: impl FnOnce(&mut crate::core::Core) -> Result<T, RestoreError>,
) -> RestoreRun<T> {
    let result = f(core);
    let vault_threads = core.vault_thread_ids();
    RestoreRun {
        result,
        vault_threads,
    }
}

async fn finish_restore_sync<T, F>(
    run: RestoreRun<T>,
    run_cleanup: bool,
    android: bool,
    mut attempt: impl FnMut(Vec<i64>, bool) -> F,
) -> Result<T, RestoreError>
where
    F: std::future::Future<Output = Option<VaultPreviewCleanup>>,
{
    let mut widget_error: Option<RestoreError> = None;
    if android && run_cleanup {
        let (vault_threads, read_error) = match run.vault_threads {
            Ok(ids) => (ids, None),
            Err(e) => (Vec::new(), Some(RestoreError::from(e))),
        };
        // Union mode (replace = false) never removes newer vault protection added concurrently.
        let cleared = clear_vault_previews(true, || attempt(vault_threads.clone(), false)).await;
        widget_error = read_error.or_else(|| {
            (!cleared.widgets_cleared).then(|| {
                CmdError("Could not clear home-screen widget previews after restore.".into()).into()
            })
        });
    }
    match run.result {
        Ok(val) => match widget_error {
            Some(err) => Err(err),
            None => Ok(val),
        },
        Err(err) => Err(err),
    }
}

async fn run_backup_restore<R: Runtime>(
    app: &AppHandle<R>,
    state: &State<'_, AppState>,
    content: String,
    passphrase: Zeroizing<String>,
) -> Result<RestoreReport, RestoreError> {
    let run = state
        .run_with(move |c| {
            Ok::<_, RestoreError>(run_restore_collecting_vault(c, |c| {
                c.backup_restore(&content, &passphrase)
            }))
        })
        .await?;
    finish_restore_sync(run, true, cfg!(target_os = "android"), |thread_ids, replace| {
        sync_widget_vault(app, thread_ids, replace)
    })
    .await
}

#[tauri::command]
pub async fn vault_migration_pending(state: State<'_, AppState>) -> CmdResult<bool> {
    state.run(|c| c.vault_migration_pending()).await
}

#[tauri::command]
pub async fn vault_thread_ids(state: State<'_, AppState>) -> CmdResult<Vec<i64>> {
    state.run(|c| c.vault_thread_ids()).await
}

#[tauri::command]
pub async fn block(state: State<'_, AppState>, sender: String, blocked: bool) -> CmdResult<()> {
    state.run(move |c| c.block(&sender, blocked)).await
}

/// Per-row outcome of `delete_messages`.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteOutcome {
    pub deleted: usize,
    /// Requested messages that are still stored: their provider row could
    /// not be deleted, or a send hand-off was in progress (R4 #4). Visible
    /// and retryable.
    pub failed_ids: Vec<i64>,
}

/// Deletes the Telephony provider rows first (Android), then only those
/// store rows whose provider row is gone (or that have none). Failed rows
/// are reported per id and kept.
#[tauri::command]
pub async fn delete_messages<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    ids: Vec<i64>,
) -> CmdResult<DeleteOutcome> {
    delete_messages_with(state.inner(), ids, |provider_ids, is_mms| {
        let app = app.clone();
        async move {
            if cfg!(target_os = "android") {
                provider_ok(&app, provider_ids, is_mms, true).await
            } else {
                provider_ids.into_iter().collect()
            }
        }
    })
    .await
}

async fn delete_messages_with<F, Fut>(
    state: &AppState,
    ids: Vec<i64>,
    delete_provider: F,
) -> CmdResult<DeleteOutcome>
where
    F: Fn(Vec<i64>, bool) -> Fut,
    Fut: std::future::Future<Output = HashSet<i64>>,
{
    // Reserve first (R5 #3): a message mid-send is refused before its
    // provider row is touched, and a reserved one cannot start a send.
    let (ids, busy) = state.run(move |c| c.reserve_delete(&ids)).await?;
    let reserved = ids.clone();
    let out = delete_reserved(state, ids, delete_provider).await;
    let released = state
        .run(move |c| {
            c.release_delete(&reserved);
            Ok(())
        })
        .await;
    let mut out = out?;
    released?;
    out.failed_ids.extend(busy);
    Ok(out)
}

async fn delete_reserved<F, Fut>(
    state: &AppState,
    ids: Vec<i64>,
    delete_provider: F,
) -> CmdResult<DeleteOutcome>
where
    F: Fn(Vec<i64>, bool) -> Fut,
    Fut: std::future::Future<Output = HashSet<i64>>,
{
    let lookup = ids.clone();
    let (sms, mms) = state
        .run(move |c| Ok((c.provider_refs(&lookup)?, c.mms_refs(&lookup)?)))
        .await?;
    let mut failed_ids = Vec::new();
    // SMS and MMS provider ids are separate namespaces: one call each.
    for (refs, is_mms) in [(sms, false), (mms, true)] {
        if refs.is_empty() {
            continue;
        }
        let ok = delete_provider(refs.iter().map(|r| r.provider_id).collect(), is_mms).await;
        failed_ids.extend(
            refs.iter()
                .filter(|r| !ok.contains(&r.provider_id))
                .map(|r| r.id),
        );
    }
    let keep: HashSet<i64> = failed_ids.iter().copied().collect();
    let delete: Vec<i64> = ids.into_iter().filter(|i| !keep.contains(i)).collect();
    let (deleted, kept) = state
        .run(move |c| {
            let n = c.delete_reserved(&delete)?;
            Ok((n, c.existing(&delete)?))
        })
        .await?;
    failed_ids.extend(kept);
    Ok(DeleteOutcome {
        deleted,
        failed_ids,
    })
}

/// Image bytes of an MMS attachment (thumbnail or full size). Only
/// allow-listed image types stored by the core are returned, as base64 for a
/// `blob:` URL: no file path or content URI ever reaches the webview.
#[tauri::command]
pub async fn mms_image(
    state: State<'_, AppState>,
    part_id: i64,
    thumb: bool,
) -> CmdResult<crate::core::MmsImage> {
    state.run(move |c| c.mms_image(part_id, thumb)).await
}

#[tauri::command]
pub async fn get_thread(
    state: State<'_, AppState>,
    thread_id: i64,
) -> CmdResult<Option<ThreadRow>> {
    state.run(move |c| c.get_thread(thread_id)).await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxCountsResponse {
    #[serde(flatten)]
    base: InboxCounts,
    tab_unread: std::collections::BTreeMap<sms_types::InboxTab, i64>,
}

#[tauri::command]
pub async fn inbox_counts(
    state: State<'_, AppState>,
    sim: Option<u8>,
) -> CmdResult<InboxCountsResponse> {
    state
        .run(move |c| {
            Ok(InboxCountsResponse {
                base: c.inbox_counts(sim)?,
                tab_unread: c.tab_unread_counts(sim)?,
            })
        })
        .await
}

#[tauri::command]
pub async fn reminders(state: State<'_, AppState>) -> CmdResult<Vec<ReminderItem>> {
    state.run(|c| c.reminders()).await
}

#[tauri::command]
pub async fn set_reminder_done(
    state: State<'_, AppState>,
    sms_id: i64,
    done: bool,
) -> CmdResult<()> {
    state.run(move |c| c.set_reminder_done(sms_id, done)).await
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CmdResult<AppSettings> {
    state.run(|c| c.get_settings()).await
}

/// Dev simulator only (registered in debug / `dev-seed` builds): on
/// Android the receiver ingests natively over JNI, never through the webview.
#[cfg(any(debug_assertions, feature = "dev-seed"))]
#[tauri::command]
pub async fn ingest_incoming(
    state: State<'_, AppState>,
    message: sms_store::IncomingSms,
    provider_id: Option<i64>,
) -> CmdResult<crate::core::IncomingResult> {
    state
        .run(move |c| c.ingest_incoming(&message, provider_id))
        .await
}

/// Queue in the store, then hand the message to the radio (Android
/// `SmsManager` via the plugin, which opens a send attempt and binds its
/// provider row through the JNI core). Callbacks advance the state
/// monotonically; a rejected hand-off marks it `failed`. The result carries
/// the state persisted after the hand-off, not the initial `queued`.
#[tauri::command]
pub async fn queue_outgoing<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    message: OutgoingSms,
) -> CmdResult<OutgoingResult> {
    let sim_slot = message.sim_slot;
    let mut out = state.run(move |c| c.queue_outgoing(&message)).await?;
    let req = SendRequest {
        id: out.message.sms.id,
        address: out.message.sms.sender.clone(),
        body: out.message.sms.body.clone(),
        sim_slot,
    };
    let id = req.id;
    let sent = native(&app, move |a| a.telephony().send(req)).await;
    let persisted = state
        .run(move |c| {
            if !matches!(sent, Some(Ok(_))) {
                c.set_send_status(id, SendStatus::Failed)?;
            }
            c.send_status(id)
        })
        .await?;
    out.message.send_status = persisted;
    Ok(out)
}

#[tauri::command]
pub async fn portfolio_data(
    state: State<'_, AppState>,
    include_vaulted: Option<bool>,
) -> CmdResult<sms_types::portfolio_data::PortfolioData> {
    state.run(move |c| c.portfolio_data_with_vault(include_vaulted.unwrap_or(true))).await
}

#[tauri::command]
pub async fn import_legacy_portfolio(
    state: State<'_, AppState>,
    json: String,
) -> CmdResult<sms_types::portfolio_data::PortfolioMergeReport> {
    state.run(move |c| c.import_legacy_portfolio(&json)).await
}

#[tauri::command]
pub async fn update_portfolio_data(
    state: State<'_, AppState>,
    change: sms_types::portfolio_data::PortfolioChange,
) -> CmdResult<()> {
    state.run(move |c| c.update_portfolio_data(&change)).await
}

#[tauri::command]
pub async fn stock_portfolio(
    state: State<'_, AppState>,
) -> CmdResult<sms_engine::stocks::PortfolioSummary> {
    state.run(|c| c.stock_portfolio()).await
}

#[tauri::command]
pub async fn payment_methods(
    state: State<'_, AppState>,
) -> CmdResult<Vec<sms_types::payment_methods::PaymentMethodDetails>> {
    state.run(|c| c.payment_methods()).await
}

#[tauri::command]
pub async fn set_payment_method_override(
    state: State<'_, AppState>,
    id: String,
    value: Option<sms_types::payment_methods::PaymentMethodOverride>,
) -> CmdResult<()> {
    state
        .run(move |c| c.set_payment_method_override(&id, value))
        .await
}

#[tauri::command]
pub async fn finance_summary(
    state: State<'_, AppState>,
    only_active_cycle: bool,
) -> CmdResult<FinanceSummary> {
    state
        .run(move |c| c.finance_summary(only_active_cycle))
        .await
}

#[tauri::command]
pub async fn budget_stats(
    state: State<'_, AppState>,
    only_active_cycle: bool,
) -> CmdResult<BudgetPlannerSummary> {
    state.run(move |c| c.budget_stats(only_active_cycle)).await
}

#[tauri::command]
pub async fn set_cycle(
    state: State<'_, AppState>,
    config: PaymentCycleConfig,
) -> CmdResult<PaymentCycleConfig> {
    state.run(move |c| c.set_cycle(config)).await
}

#[tauri::command]
pub async fn set_budget(
    state: State<'_, AppState>,
    limits: BudgetLimits,
) -> CmdResult<BudgetLimits> {
    state.run(move |c| c.set_budget(limits)).await
}

#[tauri::command]
pub async fn set_budget_period(
    state: State<'_, AppState>,
    period: crate::core::BudgetPeriod,
) -> CmdResult<crate::core::BudgetPeriod> {
    state.run(move |c| c.set_budget_period(period)).await
}

#[tauri::command]
pub async fn weekly_scan(state: State<'_, AppState>) -> CmdResult<WeeklyScanReport> {
    state.run(|c| c.weekly_scan()).await
}

#[tauri::command]
pub async fn apply_cleanup(
    state: State<'_, AppState>,
    buckets: Vec<CleanupBucketId>,
) -> CmdResult<usize> {
    state.run(move |c| c.apply_cleanup(&buckets)).await
}

#[tauri::command]
pub async fn purge_expired_otps(state: State<'_, AppState>) -> CmdResult<usize> {
    state.run(|c| c.purge_expired_otps()).await
}

#[tauri::command]
pub async fn otp_items(state: State<'_, AppState>) -> CmdResult<Vec<OtpItemView>> {
    state.run(|c| c.otp_items()).await
}

#[tauri::command]
pub async fn vault_reveal(
    state: State<'_, AppState>,
    payload: EncryptedOtpPayload,
) -> CmdResult<String> {
    state.run(move |c| c.vault_reveal(&payload)).await
}

#[tauri::command]
pub async fn translate(state: State<'_, AppState>, text: String) -> CmdResult<TranslationResult> {
    state.run(move |c| c.translate(&text)).await
}

/// The passphrase `String` is moved into `Zeroizing` at once, so its buffer
/// is wiped when the closure drops it (on success, error or panic). Copies in
/// the IPC JSON payload owned by Tauri are outside this crate's control.
#[tauri::command]
pub async fn backup_create(
    state: State<'_, AppState>,
    passphrase: String,
) -> CmdResult<BackupFile> {
    let passphrase = Zeroizing::new(passphrase);
    state.run(move |c| c.backup_create(&passphrase)).await
}

#[tauri::command]
pub async fn backup_restore<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    content: String,
    passphrase: String,
) -> Result<RestoreReport, RestoreError> {
    let passphrase = Zeroizing::new(passphrase);
    run_backup_restore(&app, &state, content, passphrase).await
}

/// Outcome of the native "save backup" flow.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSaved {
    /// The user dismissed the picker; nothing was written.
    pub cancelled: bool,
    pub filename: String,
    pub message_count: usize,
    /// Legacy vault messages left out until encrypted on first unlock.
    pub vault_excluded: usize,
}

/// Outcome of the native "restore backup" flow.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRestored {
    pub cancelled: bool,
    pub name: String,
    pub needs_unlock: bool,
    pub report: Option<RestoreReport>,
}

/// Encrypt, then let the user pick the destination (SAF on Android, a save
/// dialog on Linux). The ciphertext goes core -> native writer and never
/// crosses the webview; the passphrase buffer is wiped when this returns.
#[tauri::command]
pub async fn backup_save<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    passphrase: String,
) -> CmdResult<BackupSaved> {
    let passphrase = Zeroizing::new(passphrase);
    let file = state.run(move |c| c.backup_create(&passphrase)).await?;
    let (name, count, excluded) = (file.filename.clone(), file.message_count, file.vault_excluded);
    let content = Zeroizing::new(file.content);
    let written = native(&app, move |a| picker::save(a, &file.filename, &content))
        .await
        .ok_or_else(|| CmdError("backup picker failed".into()))??;
    Ok(BackupSaved {
        cancelled: !written,
        filename: name,
        message_count: count,
        vault_excluded: excluded,
    })
}

async fn restore_picked_with<PF, PFut, SF, SFut>(
    state: &AppState,
    passphrase: Zeroizing<String>,
    pick: PF,
    sync_widget: SF,
) -> Result<BackupRestored, RestoreError>
where
    PF: FnOnce() -> PFut,
    PFut: std::future::Future<Output = Result<Option<(String, String)>, RestoreError>>,
    SF: FnMut(Vec<i64>, bool) -> SFut,
    SFut: std::future::Future<Output = Option<VaultPreviewCleanup>>,
{
    state
        .run(|c| {
            c.clear_pending_restore();
            Ok(())
        })
        .await?;
    let Some((name, content)) = pick().await? else {
        return Ok(BackupRestored {
            cancelled: true,
            name: String::new(),
            needs_unlock: false,
            report: None,
        });
    };
    let run = state
        .run_with(move |c| {
            Ok::<_, RestoreError>(run_restore_collecting_vault(c, |c| {
                c.backup_restore_or_hold(Zeroizing::new(content), passphrase)
            }))
        })
        .await?;
    let run_cleanup = !matches!(run.result, Ok(None));
    let report = finish_restore_sync(run, run_cleanup, cfg!(target_os = "android"), sync_widget).await?;
    Ok(BackupRestored {
        cancelled: false,
        name,
        needs_unlock: report.is_none(),
        report,
    })
}

/// Let the user pick a backup file, then restore it with `passphrase`.
/// A wrong passphrase surfaces as the core's decrypt error.
#[tauri::command]
pub async fn backup_restore_picked<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    passphrase: String,
) -> Result<BackupRestored, RestoreError> {
    restore_picked_with(
        &state,
        Zeroizing::new(passphrase),
        || async {
            native(&app, picker::open)
                .await
                .ok_or_else(|| CmdError("backup picker failed".into()))?
                .map_err(RestoreError::from)
        },
        |thread_ids, replace| sync_widget_vault(&app, thread_ids, replace),
    )
    .await
}

/// Finish (proceed=true) or drop (proceed=false) a restore held for a vault unlock.
/// Ok(None) = still locked / dropped.
#[tauri::command]
pub async fn backup_restore_resume<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    proceed: bool,
) -> Result<Option<RestoreReport>, RestoreError> {
    let run = state
        .run_with(move |c| {
            Ok::<_, RestoreError>(run_restore_collecting_vault(c, |c| {
                c.backup_restore_resume(proceed)
            }))
        })
        .await?;
    let run_cleanup = !matches!(run.result, Ok(None));
    finish_restore_sync(run, run_cleanup, cfg!(target_os = "android"), |thread_ids, replace| {
        sync_widget_vault(&app, thread_ids, replace)
    })
    .await
}

/// Build capabilities, updated on Android with the shell's live status
/// (default-SMS role, radio, SIM count). Desktop reports the build values.
#[tauri::command]
pub async fn capabilities<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> CmdResult<Capabilities> {
    if cfg!(target_os = "android")
        && let Some(Ok(s)) = native(&app, |a| a.telephony().status()).await
    {
        return state
            .run(move |c| {
                Ok(c.apply_platform_status(s.default_sms_role, s.can_send, s.sim_slots, s.mms))
            })
            .await;
    }
    state.run(|c| Ok(c.capabilities())).await
}

/// Predictive back: the web layer consumes the back gesture only while it
/// has an overlay or open thread (`back` event); otherwise the system
/// back-to-home animation runs. No-op on desktop.
#[tauri::command]
pub async fn set_back_handler<R: Runtime>(app: AppHandle<R>, enabled: bool) -> CmdResult<()> {
    native(&app, move |a| {
        a.telephony().set_back_handler(BackRequest { enabled })
    })
    .await;
    Ok(())
}

/// Android power-save and thermal status (UI switches to Crisp Solid).
#[tauri::command]
pub async fn power_state<R: Runtime>(app: AppHandle<R>) -> CmdResult<PowerState> {
    match native(&app, |a| a.telephony().power_state()).await {
        Some(Ok(p)) => Ok(p),
        _ => Ok(PowerState::default()),
    }
}

/// Dev/debug only: rejects unless `debug_assertions` or `dev-seed` is on.
#[tauri::command]
pub async fn import_seed(state: State<'_, AppState>) -> CmdResult<IngestReport> {
    state.run(|c| c.import_seed()).await
}

pub fn register<R: tauri::Runtime>(b: tauri::Builder<R>) -> tauri::Builder<R> {
    #[cfg(any(debug_assertions, feature = "dev-seed"))]
    let b = b.invoke_handler(tauri::generate_handler![
        threads_page,
        messages_page,
        search,
        mark_read,
        star,
        archive,
        set_threads_vaulted,
        vault_thread_ids,
        vault_migration_pending,
        block,
        delete_messages,
        get_thread,
        mms_image,
        inbox_counts,
        reminders,
        set_reminder_done,
        get_settings,
        queue_outgoing,
        finance_summary,
        payment_methods,
        set_payment_method_override,
        portfolio_data,
        update_portfolio_data,
        import_legacy_portfolio,
        stock_portfolio,
        budget_stats,
        set_cycle,
        set_budget,
        set_budget_period,
        weekly_scan,
        apply_cleanup,
        purge_expired_otps,
        otp_items,
        vault_reveal,
        translate,
        backup_create,
        backup_restore,
        backup_save,
        backup_restore_picked,
        backup_restore_resume,
        capabilities,
        set_back_handler,
        power_state,
        import_seed,
        ingest_incoming,
    ]);
    #[cfg(not(any(debug_assertions, feature = "dev-seed")))]
    let b = b.invoke_handler(tauri::generate_handler![
        threads_page,
        messages_page,
        search,
        mark_read,
        star,
        archive,
        set_threads_vaulted,
        vault_thread_ids,
        vault_migration_pending,
        block,
        delete_messages,
        get_thread,
        mms_image,
        inbox_counts,
        reminders,
        set_reminder_done,
        get_settings,
        queue_outgoing,
        finance_summary,
        payment_methods,
        set_payment_method_override,
        portfolio_data,
        update_portfolio_data,
        import_legacy_portfolio,
        stock_portfolio,
        budget_stats,
        set_cycle,
        set_budget,
        set_budget_period,
        weekly_scan,
        apply_cleanup,
        purge_expired_otps,
        otp_items,
        vault_reveal,
        translate,
        backup_create,
        backup_restore,
        backup_save,
        backup_restore_picked,
        backup_restore_resume,
        capabilities,
        set_back_handler,
        power_state,
    ]);
    b
}

#[cfg(test)]
mod tests {
    use super::{
        RestoreRun, VaultPreviewCleanup, finish_restore_sync, finish_vault_move,
        run_restore_collecting_vault, run_sync_attempts,
    };
    use crate::error::{CmdError, RestoreError};
    use sms_store::{IncomingSms, Store};
    use zeroize::Zeroizing;

    #[test]
    fn committed_move_attempts_preview_cleanup_even_if_database_cleanup_failed() {
        let saved = sms_store::VaultMove { message_ids: vec![4], database_cleanup_failed: true };
        let mut replies = [None, Some(VaultPreviewCleanup {
            notifications_cleared: false,
            widgets_cleared: true,
        })].into_iter();
        let outcome = tauri::async_runtime::block_on(finish_vault_move(saved, true, || {
            std::future::ready(replies.next().expect("at most two attempts"))
        }));
        assert_eq!(replies.len(), 0);
        assert_eq!(outcome.message_ids, [4]);
        assert!(outcome.database_cleanup_failed);
        assert!(outcome.notification_cleanup_failed);
        assert!(!outcome.widget_cleanup_failed);
    }

    #[test]
    fn backup_restore_syncs_current_vault_set_on_success_retry_partial_failure_and_startup() {
        let mut source = crate::core::Core::new(Store::open_in_memory(0).unwrap());
        source
            .set_vault_session(60_000, Some(Zeroizing::new([7; 32])))
            .unwrap();
        let vaulted_tid = source
            .ingest_with_receipt(
                &IncomingSms {
                    sender: "HDFCBK".into(),
                    body: "Secret bank alert".into(),
                    timestamp_ms: Some(1_795_336_200_000),
                    sim_slot: 0,
                    is_known_contact: false,
                    contact_name: None,
                    protocol: None,
                },
                Some(1),
                |_, _, _| Ok(()),
            )
            .unwrap()
            .thread
            .thread_id;
        source.set_threads_vaulted(&[vaulted_tid], true).unwrap();
        let vaulted_backup = source.backup_create("correct horse").unwrap();

        let mut plain_source = crate::core::Core::new(Store::open_in_memory(0).unwrap());
        plain_source
            .ingest_with_receipt(
                &IncomingSms {
                    sender: "+919876543210".into(),
                    body: "Hello there".into(),
                    timestamp_ms: Some(1_795_336_250_000),
                    sim_slot: 0,
                    is_known_contact: false,
                    contact_name: None,
                    protocol: None,
                },
                Some(2),
                |_, _, _| Ok(()),
            )
            .unwrap();
        let plain_backup = plain_source.backup_create("correct horse").unwrap();

        // 1. Even a non-vault restore pushes the store's current vault set (empty) and clears previews.
        let mut target = crate::core::Core::new(Store::open_in_memory(0).unwrap());
        let plain_run = run_restore_collecting_vault(&mut target, |c| {
            c.backup_restore(&plain_backup.content, "correct horse")
        });
        assert!(plain_run.result.is_ok());
        assert_eq!(plain_run.vault_threads.as_ref().unwrap(), &Vec::<i64>::new());
        let mut called: Vec<(Vec<i64>, bool)> = Vec::new();
        tauri::async_runtime::block_on(finish_restore_sync(plain_run, true, true, |ids, replace| {
            called.push((ids, replace));
            std::future::ready(Some(VaultPreviewCleanup {
                notifications_cleared: true,
                widgets_cleared: true,
            }))
        }))
        .unwrap();
        assert_eq!(called, vec![(Vec::<i64>::new(), false)]);

        // 2. Restoring a backup with a vaulted thread pushes the updated vault set in union mode (with retry).
        let vaulted_run = run_restore_collecting_vault(&mut target, |c| {
            c.backup_restore(&vaulted_backup.content, "correct horse")
        });
        let expected_ids = vaulted_run.vault_threads.as_ref().unwrap().clone();
        assert_eq!(expected_ids.len(), 1);
        called.clear();
        let mut replies = [
            None,
            Some(VaultPreviewCleanup {
                notifications_cleared: true,
                widgets_cleared: true,
            }),
        ]
        .into_iter();
        tauri::async_runtime::block_on(finish_restore_sync(vaulted_run, true, true, |ids, replace| {
            called.push((ids, replace));
            std::future::ready(replies.next().expect("at most two attempts"))
        }))
        .unwrap();
        assert_eq!(called, vec![(expected_ids.clone(), false), (expected_ids.clone(), false)]);

        // 3. Re-restoring when vault membership is unchanged STILL pushes (union) + clears + refreshes.
        let repeat_run = run_restore_collecting_vault(&mut target, |c| {
            c.backup_restore(&vaulted_backup.content, "correct horse")
        });
        called.clear();
        tauri::async_runtime::block_on(finish_restore_sync(repeat_run, true, true, |ids, replace| {
            called.push((ids, replace));
            std::future::ready(Some(VaultPreviewCleanup {
                notifications_cleared: true,
                widgets_cleared: true,
            }))
        }))
        .unwrap();
        assert_eq!(called, vec![(expected_ids.clone(), false)]);

        // 4. Partial failure after commit (e.g. DB cleanup fails after restore commits) STILL runs widget cleanup.
        let mut partial_target = crate::core::Core::new(Store::open_in_memory(0).unwrap());
        let partial_run = run_restore_collecting_vault::<crate::core::RestoreReport>(
            &mut partial_target,
            |c| {
                c.backup_restore(&vaulted_backup.content, "correct horse")?;
                Err(RestoreError::Message {
                    message: "db cleanup failed after commit".into(),
                })
            },
        );
        let partial_ids = partial_run.vault_threads.as_ref().unwrap().clone();
        assert_eq!(partial_ids.len(), 1);
        called.clear();
        let partial_err = tauri::async_runtime::block_on(finish_restore_sync(
            partial_run,
            true,
            true,
            |ids, replace| {
                called.push((ids, replace));
                std::future::ready(Some(VaultPreviewCleanup {
                    notifications_cleared: true,
                    widgets_cleared: true,
                }))
            },
        ))
        .unwrap_err();
        assert_eq!(called, vec![(partial_ids, false)]);
        assert!(partial_err.message().contains("db cleanup failed"));

        // 5. If both widget cleanup attempts fail, restore returns an error (not success).
        let fail_run = run_restore_collecting_vault(&mut target, |c| {
            c.backup_restore(&vaulted_backup.content, "correct horse")
        });
        called.clear();
        let widget_err = tauri::async_runtime::block_on(finish_restore_sync(
            fail_run,
            true,
            true,
            |ids, replace| {
                called.push((ids, replace));
                std::future::ready(Some(VaultPreviewCleanup {
                    notifications_cleared: true,
                    widgets_cleared: false,
                }))
            },
        ))
        .unwrap_err();
        assert_eq!(called, vec![(expected_ids.clone(), false), (expected_ids.clone(), false)]);
        assert!(widget_err.message().contains("widget"));

        // 6. Startup helper pushes current vault set in replace mode and retries once if first attempt fails.
        called.clear();
        let mut start_replies = [
            None,
            Some(VaultPreviewCleanup {
                notifications_cleared: true,
                widgets_cleared: true,
            }),
        ]
        .into_iter();
        run_sync_attempts(Ok(expected_ids.clone()), |ids, replace| {
            called.push((ids, replace));
            start_replies.next().flatten()
        });
        assert_eq!(called, vec![(expected_ids.clone(), true), (expected_ids, true)]);
    }

    #[test]
    fn vault_read_failure_still_clears_widget_previews_in_union_mode() {
        let mut restore_calls = Vec::new();
        let mut restore_replies = [
            None,
            Some(VaultPreviewCleanup {
                notifications_cleared: true,
                widgets_cleared: true,
            }),
        ]
        .into_iter();
        let err = tauri::async_runtime::block_on(finish_restore_sync(
            RestoreRun {
                result: Ok(()),
                vault_threads: Err(CmdError("vault read failed".into())),
            },
            true,
            true,
            |ids, replace| {
                restore_calls.push((ids, replace));
                std::future::ready(restore_replies.next().flatten())
            },
        ))
        .unwrap_err();
        assert_eq!(restore_calls, vec![(vec![], false), (vec![], false)]);
        assert!(err.message().contains("vault read failed"));

        let mut startup_calls = Vec::new();
        let mut startup_replies = [
            None,
            Some(VaultPreviewCleanup {
                notifications_cleared: true,
                widgets_cleared: true,
            }),
        ]
        .into_iter();
        run_sync_attempts(Err(CmdError("vault read failed".into())), |ids, replace| {
            startup_calls.push((ids, replace));
            startup_replies.next().flatten()
        });
        assert_eq!(startup_calls, vec![(vec![], false), (vec![], false)]);
    }

    #[test]
    fn replacement_restore_cancelled_picker_drops_previous_hold() {
        let mut core = crate::core::Core::with_capabilities(
            Store::open_in_memory(0).unwrap(),
            crate::core::Capabilities {
                platform: "android",
                ..crate::core::platform_capabilities()
            },
        );
        core.set_vault_session(60_000, Some(Zeroizing::new([7; 32]))).unwrap();
        let tid = core
            .ingest_with_receipt(
                &IncomingSms {
                    sender: "HDFCBK".into(),
                    body: "Secret bank alert".into(),
                    timestamp_ms: Some(1_795_336_200_000),
                    sim_slot: 0,
                    is_known_contact: false,
                    contact_name: None,
                    protocol: None,
                },
                Some(1),
                |_, _, _| Ok(()),
            )
            .unwrap()
            .thread
            .thread_id;
        let backup_a = core.backup_create("pass-a").unwrap();
        core.set_threads_vaulted(&[tid], true).unwrap();
        core.set_vault_session(0, None).unwrap();

        let state = crate::core::AppState::from_core(core);
        let first = tauri::async_runtime::block_on(super::restore_picked_with(
            &state,
            Zeroizing::new("pass-a".into()),
            || async { Ok(Some(("a.mysms.enc".into(), backup_a.content))) },
            |_, _| std::future::ready(None),
        ))
        .unwrap();
        assert!(!first.cancelled);
        assert!(first.needs_unlock);
        assert!(state.with_core(|c| Ok(c.pending_restore_present_raw())).unwrap());

        // Start backup B, then cancel the file picker: previous hold A must already be dropped/zeroized.
        let second = tauri::async_runtime::block_on(super::restore_picked_with(
            &state,
            Zeroizing::new("pass-b".into()),
            || async { Ok(None) },
            |_, _| std::future::ready(None),
        ))
        .unwrap();
        assert!(second.cancelled);
        assert!(!state.with_core(|c| Ok(c.pending_restore_present_raw())).unwrap());
        let err = state
            .with_core(|c| Ok(c.backup_restore_resume(true)))
            .unwrap()
            .unwrap_err();
        assert!(err.to_string().contains("Choose the backup again"));
    }

    #[test]
    fn delete_after_lock_finishes_and_locked_reserve_skips_android() {
        let mut core = crate::core::Core::with_capabilities(
            Store::open_in_memory(0).unwrap(),
            crate::core::Capabilities {
                platform: "android",
                ..crate::core::platform_capabilities()
            },
        );
        core.set_vault_session(60_000, Some(Zeroizing::new([7; 32]))).unwrap();
        let r = core
            .ingest_with_receipt(
                &IncomingSms {
                    sender: "HDFCBK".into(),
                    body: "Secret bank alert".into(),
                    timestamp_ms: Some(1_795_336_200_000),
                    sim_slot: 0,
                    is_known_contact: false,
                    contact_name: None,
                    protocol: None,
                },
                Some(42),
                |_, _, _| Ok(()),
            )
            .unwrap();
        let (tid, mid) = (r.thread.thread_id, r.notification.message.sms.id);
        core.set_threads_vaulted(&[tid], true).unwrap();
        core.set_vault_session(0, None).unwrap();

        let state = crate::core::AppState::from_core(core);

        // (1) Reserve while locked -> VAULT_LOCKED before any Android provider delete call.
        let android_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(Vec<i64>, bool)>::new()));
        let calls_ref = android_calls.clone();
        let locked_err = tauri::async_runtime::block_on(super::delete_messages_with(
            &state,
            vec![mid],
            move |pids, is_mms| {
                let calls_ref = calls_ref.clone();
                async move {
                    calls_ref.lock().unwrap().push((pids.clone(), is_mms));
                    pids.into_iter().collect()
                }
            },
        ))
        .err()
        .expect("expected VAULT_LOCKED");
        assert!(locked_err.to_string().contains(crate::error::VAULT_LOCKED));
        assert!(android_calls.lock().unwrap().is_empty());
        assert_eq!(state.with_core(|c| Ok(c.store().message_count()?)).unwrap(), 1);

        // (2) Reserve while unlocked, lock during Android provider delete, finish -> succeeds.
        state
            .with_core(|c| c.set_vault_session(60_000, Some(Zeroizing::new([7; 32]))))
            .unwrap();
        let calls_ref2 = android_calls.clone();
        let state_ref = state.clone();
        let out = tauri::async_runtime::block_on(super::delete_messages_with(
            &state,
            vec![mid],
            move |pids, is_mms| {
                let calls_ref2 = calls_ref2.clone();
                let state_ref = state_ref.clone();
                async move {
                    calls_ref2.lock().unwrap().push((pids.clone(), is_mms));
                    // Vault locks while Android is deleting the provider row.
                    state_ref.with_core(|c| c.set_vault_session(0, None)).unwrap();
                    pids.into_iter().collect()
                }
            },
        ))
        .unwrap();
        assert_eq!(out.deleted, 1);
        assert!(out.failed_ids.is_empty());
        assert_eq!(*android_calls.lock().unwrap(), vec![(vec![42], false)]);
        assert_eq!(state.with_core(|c| Ok(c.store().message_count()?)).unwrap(), 0);
    }

    #[test]
    fn overlapping_deletes_do_not_double_reserve_or_leave_store_stale() {
        let mut core = crate::core::Core::new(Store::open_in_memory(0).unwrap());
        let mut add = |body: &str, pid: i64| {
            let sms = IncomingSms {
                sender: "+919876543210".into(), body: body.into(),
                timestamp_ms: Some(1_795_336_200_000 + pid), sim_slot: 0,
                is_known_contact: false, contact_name: None, protocol: None,
            };
            core.ingest_with_receipt(&sms, Some(pid), |_, _, _| Ok(()))
                .unwrap()
                .notification
                .message
                .sms
                .id
        };
        let (m1, m2, m3) = (add("a", 101), add("b", 102), add("c", 103));
        let state = crate::core::AppState::from_core(core);
        let provider = std::sync::Arc::new(std::sync::Mutex::new(
            std::collections::HashSet::from([101, 102, 103]),
        ));
        let second_pids = std::sync::Arc::new(std::sync::Mutex::new(Vec::<i64>::new()));

        let (state_ref, prov_ref, seen_ref) = (state.clone(), provider.clone(), second_pids.clone());
        let first = tauri::async_runtime::block_on(super::delete_messages_with(
            &state,
            vec![m1, m2],
            move |pids, _| {
                let (st, prov, seen) = (state_ref.clone(), prov_ref.clone(), seen_ref.clone());
                async move {
                    let second = super::delete_messages_with(&st, vec![m2, m3], |p2, _| {
                        seen.lock().unwrap().extend(&p2);
                        let mut p = prov.lock().unwrap();
                        std::future::ready(p2.into_iter().filter(|id| p.remove(id)).collect())
                    })
                    .await
                    .unwrap();
                    assert_eq!((second.deleted, second.failed_ids), (1, vec![m2]));
                    assert_eq!(*seen.lock().unwrap(), vec![103]);
                    assert_eq!(*prov.lock().unwrap(), std::collections::HashSet::from([101, 102]));
                    assert_eq!(st.with_core(|c| c.existing(&[m1, m2, m3])).unwrap(), vec![m1, m2]);
                    let mut p = prov.lock().unwrap();
                    pids.into_iter().filter(|id| p.remove(id)).collect()
                }
            },
        ))
        .unwrap();
        assert_eq!((first.deleted, first.failed_ids), (2, vec![]));
        assert!(provider.lock().unwrap().is_empty());
        assert_eq!(state.with_core(|c| Ok(c.store().message_count()?)).unwrap(), 0);
    }
}
