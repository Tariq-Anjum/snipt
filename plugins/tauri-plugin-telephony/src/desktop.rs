//! Desktop (Linux backup viewer): no radio. Queries report "nothing
//! available"; display/back/secure toggles are harmless no-ops; anything that
//! would touch SMS returns `Error::Unsupported`.

use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use tauri::{AppHandle, Runtime, plugin::PluginApi};

use crate::Error;
use crate::models::*;

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> crate::Result<Telephony<R>> {
    Ok(Telephony(PhantomData))
}

pub struct Telephony<R: Runtime>(PhantomData<fn() -> R>);

impl<R: Runtime> Telephony<R> {
    pub(crate) fn call<T: DeserializeOwned>(
        &self,
        _command: &str,
        _payload: impl serde::Serialize,
    ) -> crate::Result<T> {
        Err(Error::Unsupported)
    }

    pub fn status(&self) -> crate::Result<Status> {
        Ok(Status::default())
    }

    pub fn request_default_sms_role(&self) -> crate::Result<RoleResult> {
        Err(Error::Unsupported)
    }

    pub fn send(&self, _req: SendRequest) -> crate::Result<Done> {
        Err(Error::Unsupported)
    }

    pub fn copy_sensitive(&self, _req: CopyRequest) -> crate::Result<Done> {
        Err(Error::Unsupported)
    }

    pub fn set_secure(&self, _req: SecureRequest) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn display_boost(&self, _req: ToggleRequest) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn set_system_bars(&self, _req: SystemBarsRequest) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn update_widgets(&self, _req: WidgetRequest) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn widget_epoch(&self) -> crate::Result<WidgetEpochResult> {
        Ok(WidgetEpochResult { epoch: 0 })
    }

    pub fn sync_widget_contacts(&self, _req: WidgetContactsRequest) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn unvault_threads(&self, _ids: ThreadIds) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn set_back_handler(&self, _req: BackRequest) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn power_state(&self) -> crate::Result<PowerState> {
        Ok(PowerState::default())
    }

    pub fn cancel_read_notification(&self, _req: ReadNotification) -> crate::Result<Done> {
        Ok(Done { ok: false })
    }

    pub fn cancel_notifications(&self, _ids: ThreadIds) -> crate::Result<VaultPreviewCleanup> {
        Err(Error::Unsupported)
    }

    pub fn sync_widget_vault(&self, _req: WidgetVaultSync) -> crate::Result<VaultPreviewCleanup> {
        Err(Error::Unsupported)
    }

    pub fn provider_mark_read(&self, _ids: ProviderIds) -> crate::Result<ProviderResults> {
        Err(Error::Unsupported)
    }

    pub fn provider_delete(&self, _ids: ProviderIds) -> crate::Result<ProviderResults> {
        Err(Error::Unsupported)
    }

    pub fn import_inbox(&self) -> crate::Result<ImportResult> {
        Err(Error::Unsupported)
    }

    pub fn take_compose(&self) -> crate::Result<Compose> {
        Ok(Compose::default())
    }

    /// Desktop uses native file dialogs from the app crate instead.
    pub fn saf_save(&self, _req: SafSaveRequest) -> crate::Result<SafSaveResult> {
        Err(Error::Unsupported)
    }

    pub fn saf_open(&self) -> crate::Result<SafOpenResult> {
        Err(Error::Unsupported)
    }

    fn home() -> crate::Result<std::path::PathBuf> {
        std::env::var_os("HOME").map(Into::into).ok_or_else(|| Error::Update("HOME is not set".into()))
    }

    pub fn check_update(&self, current: &str) -> crate::Result<UpdateCheck> {
        crate::desktop_update::check(current)
    }

    pub fn install_update(&self) -> crate::Result<Done> {
        crate::desktop_update::install(&Self::home()?)?;
        Ok(Done { ok: true })
    }

    pub fn relaunch(&self) -> crate::Result<()> {
        crate::desktop_update::relaunch(&Self::home()?)
    }
}
