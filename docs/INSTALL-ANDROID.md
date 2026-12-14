# Installing Snipt on Android (arm64)

Artifact: `dist/release/Snipt-arm64.apk` (app.snipt.sms, versionName 1.5.0, versionCode 12, minSdk 29, arm64-v8a only, v2-signed with the owner's release key). Check the checksum first: `(cd dist/release && sha256sum -c SHA256SUMS)`.

## Install
Option A (USB, adb): enable Developer options and USB debugging on the phone, then
`adb install -r dist/release/Snipt-arm64.apk`

Option B (copy): copy the APK to the phone (USB, Syncthing, etc.), open it in the Files app, and allow "Install unknown apps" for that file manager when Android asks (Settings > Apps > Special access > Install unknown apps). Turn it off again afterwards.

From 1.4.0, Snipt offers newer GitHub releases itself (Settings → Updates). Each release needs `Snipt-arm64.apk`, `SHA256SUMS` and a `vX.Y.Z` tag, and a higher versionCode.
Updates must be signed with the same key (`~/.config/mysms-signing/`). Back that directory up: if it is lost, the app cannot be updated in place (uninstall loses local data).

## Make Snipt the default SMS app
1. Open Snipt. A banner offers to set it as the default SMS app; tap it and choose Snipt (or Settings > Apps > Default apps > SMS app > Snipt).
2. Granting the role grants SMS, notification and phone-state permissions. Allow notifications if asked.
3. First run imports your existing inbox from the system SMS provider.

## Caveats
- RCS: leaving Google Messages as the default SMS app ends RCS chats for this number (Snipt does plain SMS and MMS receive only; MMS send is not supported). Switching back to Google Messages restores it.
- Snipt has INTERNET (since 1.4.0) only to update itself from its GitHub releases; the screens have no network access and no message data is sent. Settings → Updates checks on request; the first install asks to allow "Install unknown apps" for Snipt.
- Not verified on a real phone/carrier: dual-SIM, delivery reports, MMS, OEM battery limits. Keep a backup (Vault & Backup tab) before switching.
- To revert: set Google Messages (or another app) as default SMS app; messages stay in the system provider.
