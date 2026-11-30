import { useEffect, useState, type FormEvent } from 'react';
import { SWIPE_ACTIONS, type AndroidStatus, type MessagingPreferences, type Permission, type SetPreference } from '../api/messagingPreferences';
import { configureVault, lockNativeVault } from '../api/manualVault';
import { acquireVaultSecure } from '../api/telephony';
import type { Capabilities } from '../api';

export interface MessagingSettingsProps {
  initialGroup: string;
  platform: Capabilities['platform'];
  nativeStatus?: AndroidStatus;
  preferences: MessagingPreferences;
  setPreference: SetPreference;
  onGrant: (set: Permission[]) => void;
  onOpenAndroidSettings: (command: string, args?: Record<string, unknown>) => void;
  onOpenVault: () => void;
  onOpenBackup: () => void;
  onOpenBudget: () => void;
  /** Whether the Android build applies the SMS/MMS settings (null: not known yet, treated as yes). */
  nativePrefsSupported?: boolean | null;
}

const rowClass = 'flex min-h-12 items-center justify-between gap-2 px-4 py-2 text-sm font-medium';
const fieldClass = 'rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-900 px-2 py-1.5 text-xs';
const buttonClass = 'rounded-lg bg-slate-200 dark:bg-slate-800 px-3 py-2 text-xs font-semibold disabled:opacity-50';

type BooleanKey = { [K in keyof MessagingPreferences]: MessagingPreferences[K] extends boolean ? K : never }[keyof MessagingPreferences];

function PreferenceToggle({ name, label, settings, disabled = false }: {
  name: BooleanKey;
  label: string;
  settings: MessagingSettingsProps;
  disabled?: boolean;
}) {
  return <label className={rowClass}>
    {label}<input type="checkbox" role="switch" checked={!disabled && settings.preferences[name]} disabled={disabled}
      onChange={(e) => settings.setPreference(name, e.target.checked)} className="size-4 accent-blue-700" />
  </label>;
}

export function InboxMessagingFields({ settings, defaultSms }: { settings: MessagingSettingsProps; defaultSms: boolean }) {
  const { preferences, setPreference } = settings;
  const nativeOff = settings.nativePrefsSupported === false;
  return (
    <>
      <label className={rowClass}>Search bar
        <select value={preferences['inbox.searchPosition']} className={fieldClass} onChange={(e) =>
          setPreference('inbox.searchPosition', e.target.value === 'top' ? 'top' : 'bottom')}>
          <option value="bottom">Bottom</option><option value="top">Top</option>
        </select>
      </label>
      {([
        ['inbox.swipeLeftToRight', 'Swipe left to right'],
        ['inbox.swipeRightToLeft', 'Swipe right to left'],
      ] as const).map(([key, label]) => (
        <label key={key} className={rowClass}>{label}
          <select className={fieldClass} value={preferences[key]} onChange={(e) =>
            setPreference(key, SWIPE_ACTIONS.find((action) => action === e.target.value) ?? 'none')}>
            {SWIPE_ACTIONS.map((action) => <option key={action} value={action}>{action === 'vault' ? 'Save to Vault' : action[0].toUpperCase() + action.slice(1)}</option>)}
          </select>
        </label>
      ))}
      <PreferenceToggle name="messaging.rcs.companion" label="RCS Companion" settings={settings} disabled={defaultSms} />
      <fieldset disabled={!defaultSms} className="divide-y divide-slate-200 dark:divide-slate-800 disabled:opacity-55">
        <legend className="px-4 pt-3 text-xs font-semibold">{defaultSms ? 'SMS and MMS' : 'SMS and MMS settings require Snipt as the default app.'}</legend>
        {/* These four are applied by the Android app itself; without that support they would only look like they work. */}
        <fieldset disabled={nativeOff} className="divide-y divide-slate-200 dark:divide-slate-800 disabled:opacity-55">
          {defaultSms && nativeOff && <p className="px-4 py-2 text-xs">This Android build cannot apply these settings yet, so they are switched off.</p>}
          <PreferenceToggle name="messaging.sms.deliveryReports" label="SMS delivery reports" settings={settings} disabled={!defaultSms || nativeOff} />
          <PreferenceToggle name="messaging.mms.autoDownload" label="Automatically download MMS" settings={settings} disabled={!defaultSms || nativeOff} />
          <label className={rowClass}>MMS size limit (KB)
            <input type="number" min={1} max={10240} step={1} value={preferences['messaging.mms.maxSizeKb']} className={`${fieldClass} w-24`}
              onChange={(e) => {
                const value = e.currentTarget.valueAsNumber;
                if (Number.isInteger(value) && value >= 1 && value <= 10240) setPreference('messaging.mms.maxSizeKb', value);
              }} />
          </label>
          <PreferenceToggle name="messaging.groupMms" label="Group MMS" settings={settings} disabled={!defaultSms || nativeOff} />
        </fieldset>
        <PreferenceToggle name="messaging.charCounter" label="Character counter" settings={settings} disabled={!defaultSms} />
        <label className={rowClass}>SMS signature
          <input type="text" maxLength={120} value={preferences['messaging.signature']} className={`${fieldClass} w-32`}
            onChange={(e) => setPreference('messaging.signature', e.target.value)} />
        </label>
        <PreferenceToggle name="messaging.sendOnEnter" label="Send on Enter" settings={settings} disabled={!defaultSms} />
      </fieldset>
    </>
  );
}

export function NotificationSettings({ settings, defaultSms }: { settings: MessagingSettingsProps; defaultSms: boolean }) {
  return <>
    <PreferenceToggle settings={settings} name="messaging.notifications" label="Messaging notifications" />
    <p className="px-4 py-2 text-xs text-slate-600 dark:text-slate-300">
      {defaultSms ? 'On by default while Snipt is your default SMS app.'
        : 'Off while another app is your default SMS app, which shows its own alerts. Turn this on to get Snipt alerts as well.'}
    </p>
    <PreferenceToggle settings={settings} name="finance.notifications" label="Finance notifications" />
    <PreferenceToggle settings={settings} name="budget.notifications" label="Budget notifications" />
    <PreferenceToggle settings={settings} name="reminders.payment" label="Payment reminder notifications" />
  </>;
}

export function ReminderSettings({ settings }: { settings: MessagingSettingsProps }) {
  return <>
    <PreferenceToggle settings={settings} name="reminders.showCards" label="Show bill reminder cards in the inbox" />
    <div className={rowClass}>
      <span>Reminders, OTP codes and backup</span>
      <button type="button" className={buttonClass} onClick={settings.onOpenBackup}>Open</button>
    </div>
  </>;
}

export function PermissionSettings({ settings }: { settings: MessagingSettingsProps }) {
  const status = settings.nativeStatus;
  if (settings.platform !== 'android') return <p className="px-4 py-3 text-sm">Phone permissions are managed in the Android app.</p>;
  const permissions = [
    ['sms', 'SMS', status?.smsGranted ?? (status?.defaultSmsRole ? true : undefined)],
    ['contacts', 'Contacts', status?.contactsGranted],
    ['phone', 'Phone', status?.phoneGranted],
    ['notifications', 'Notifications', status?.notificationsGranted ?? status?.notifications],
  ] as const;
  return <>
    {permissions.some(([, , granted]) => !granted) && (
      <div className={rowClass}><span>Allow phone permissions</span>
        <button type="button" onClick={() => settings.onGrant(permissions.filter(([, , granted]) => !granted).map(([key]) => key))}
          className={buttonClass}>Grant all</button>
      </div>
    )}
    {permissions.map(([key, label, granted]) => (
      <div className={rowClass} key={key}>
        <span>{label}<span className="block text-xs text-slate-600 dark:text-slate-300">{granted === undefined ? 'Status unavailable' : granted ? 'Allowed' : 'Permission needed'}</span></span>
        <button type="button" className={buttonClass} disabled={granted} onClick={() => settings.onGrant([key])}>Grant {label}</button>
      </div>
    ))}
    <div className={rowClass}>
      <span>Notification access<span className="block text-xs text-slate-600 dark:text-slate-300">{status?.notificationListenerEnabled ? 'Enabled' : 'Needed for RCS Companion'}</span></span>
      <button type="button" className={buttonClass} onClick={() => settings.onOpenAndroidSettings('open_notification_listener_settings')}>Open settings</button>
    </div>
  </>;
}

export function VaultSettings({ settings }: { settings: MessagingSettingsProps }) {
  const [configure, setConfigure] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  const [screenProtected, setScreenProtected] = useState(false);
  useEffect(() => {
    if (!configure) return;
    let live = true;
    let release: (() => void) | null = null;
    void acquireVaultSecure(settings.platform).then((protectedScreen) => {
      if (!live) { protectedScreen?.(); return; }
      release = protectedScreen;
      if (protectedScreen) setScreenProtected(true);
      else setError('Screen protection is unavailable.');
    });
    return () => {
      live = false;
      release?.();
    };
  }, [configure, settings.platform]);

  const setupPin = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!screenProtected) return;
    const data = new FormData(event.currentTarget);
    const pin = String(data.get('pin'));
    if (pin !== data.get('confirm')) { setError('PINs must match.'); return; }
    event.currentTarget.reset();
    setBusy(true);
    setError('');
    try {
      const result = await configureVault(settings.platform, 'pin', pin);
      if (!result.ok) throw new Error(result.error ?? 'This Android build could not set the vault PIN.');
      settings.setPreference('vault.lock', 'pin');
      setConfigure(false);
      setScreenProtected(false);
      void lockNativeVault(settings.platform).catch(() => {});
    } catch (err) { setError((err as Error).message); }
    finally { setBusy(false); }
  };

  return <>
    <label className={rowClass}>Vault lock
      <select className={fieldClass} value={configure ? 'pin' : settings.preferences['vault.lock']}
        disabled={settings.platform !== 'android' || busy}
        onChange={(e) => {
          setError('');
          if (e.target.value === 'pin') { setConfigure(true); return; }
          setConfigure(false);
          setScreenProtected(false);
          if (settings.preferences['vault.lock'] === 'biometric') return;
          setBusy(true);
          void configureVault(settings.platform, 'biometric').then((result) => {
            if (!result.ok) throw new Error(result.error ?? 'Device screen lock setup failed.');
            settings.setPreference('vault.lock', 'biometric');
            void lockNativeVault(settings.platform).catch(() => {});
          }).catch((err: Error) => setError(err.message)).finally(() => setBusy(false));
        }}>
        <option value="biometric">Device screen lock</option><option value="pin">App PIN</option>
      </select>
    </label>
    <p className="px-4 py-2 text-xs">Unlock the vault before changing an existing lock.</p>
    {configure && screenProtected && <form onSubmit={setupPin} className="px-4 py-3 flex flex-wrap gap-2">
      <input type="password" name="pin" placeholder="New PIN" aria-label="New vault PIN" className={`${fieldClass} w-28`}
        pattern="[0-9]{6,32}" inputMode="numeric" autoComplete="off" maxLength={32} required />
      <input type="password" name="confirm" placeholder="Confirm PIN" aria-label="Confirm vault PIN" className={`${fieldClass} w-28`}
        pattern="[0-9]{6,32}" inputMode="numeric" autoComplete="off" maxLength={32} required />
      <button type="submit" disabled={busy} className={buttonClass}>Set PIN</button>
    </form>}
    {error && <p role="alert" className="px-4 py-2 text-red-700 dark:text-red-300 text-xs">{error}</p>}
    <div className={rowClass}>
      <button type="button" className={buttonClass} onClick={settings.onOpenVault}>Open manual vault</button>
      <button type="button" className={buttonClass} onClick={settings.onOpenBackup}>Backup &amp; restore</button>
    </div>
  </>;
}
