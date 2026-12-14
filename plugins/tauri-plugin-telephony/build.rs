// Commands the web UI may invoke as `plugin:telephony|<name>`. Commands the
// app crate calls internally (send, provider sync, back handler, power state)
// are Rust methods on `Telephony` and are not exposed to the webview.
const COMMANDS: &[&str] = &[
    "request_default_sms_role",
    "status",
    "copy_sensitive",
    "set_secure",
    "display_boost",
    "set_system_bars",
    "update_widgets",
    "widget_epoch",
    "sync_widget_contacts",
    "import_inbox",
    "take_compose",
    "request_permissions",
    "list_contacts",
    "open_notification_listener_settings",
    "open_default_sms_app_settings",
    "open_app_notification_settings",
    "open_url",
    "open_sms_conversation",
    "companion_reply",
    "set_notification_settings",
    "set_messaging_prefs",
    "biometric_unlock",
    "vault_key",
    "vault_pin",
    "vault_lock",
    "vault_restore_begin",
    "vault_restore_abort",
    "vault_reset",
    "check_update",
    "install_update",
    "relaunch",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .android_path("android")
        .build();
}
