// Explicit application ACL (R2 #7). With an app manifest, Tauri checks every
// app command against the capabilities, so only commands granted there
// (`permissions/ui.toml`, set "ui") are callable from the webview. Native-only
// paths (receivers, send callbacks, provider sync) go through the JNI core
// and have no webview command at all.
const COMMANDS: &[&str] = &[
    "threads_page",
    "messages_page",
    "search",
    "mark_read",
    "star",
    "archive",
    "set_threads_vaulted",
    "vault_thread_ids",
    "vault_migration_pending",
    "vault_session_open",
    "block",
    "delete_messages",
    "get_thread",
    "mms_image",
    "inbox_counts",
    "reminders",
    "set_reminder_done",
    "get_settings",
    "queue_outgoing",
    "finance_summary",
    "payment_methods",
    "set_payment_method_override",
    "portfolio_data",
    "update_portfolio_data",
    "import_legacy_portfolio",
    "stock_portfolio",
    "budget_stats",
    "set_cycle",
    "set_budget",
    "set_budget_period",
    "weekly_scan",
    "apply_cleanup",
    "purge_expired_otps",
    "otp_items",
    "vault_reveal",
    "translate",
    "backup_create",
    "backup_restore",
    "backup_save",
    "backup_restore_picked",
    "backup_restore_resume",
    "restore_delete_candidate",
    "capabilities",
    "set_back_handler",
    "power_state",
    // Registered only in debug / `dev-seed` builds (dev simulator, sample data).
    "import_seed",
    "ingest_incoming",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build script failed");
}
