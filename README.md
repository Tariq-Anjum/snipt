<div align="center">

# Snipt

**Snip the noise.** An offline-first SMS app for Android with an encrypted conversation and OTP vault, built-in money tracker, monthly budget planner and stock-trade tracker, plus a Linux reader for your encrypted backups.

[Download for Android](https://github.com/Tariq-Anjum/snipt/releases/latest/download/Snipt-arm64.apk) · [Install on Linux](#linux-desktop) · [Features](#features) · [Privacy](#privacy) · [Build from source](#build-from-source)

![Android 10+](https://img.shields.io/badge/Android-10%2B%20arm64-3DDC84) ![Linux](https://img.shields.io/badge/Linux-x86__64-FCC624) ![No internet permission](https://img.shields.io/badge/internet-not%20required-2563EB) ![License](https://img.shields.io/badge/license-proprietary%2C%20source--available-lightgrey)

</div>

> **Status (`allinone-20261130` branch):** This branch holds the upcoming **v1.2.0** work (not yet released). Pre-built download links above point to the latest published release (**v1.1.3**); build from source below to try v1.2.0 features.

---

## Why Snipt

Most of the SMS on an Indian phone is noise: OTPs, promotions, bank alerts, broker fills and delivery updates. Snipt sorts your inbox automatically, locks sensitive conversations and one-time codes in an encrypted vault, turns bank, UPI and broker alerts into a spending ledger, monthly budget and stock portfolio, and clears out junk every week. It does all of this **on the phone, without an internet connection**: the Android app does not even request the internet permission.

## Install

### Android (one tap)

1. On your phone, download **[Snipt-arm64.apk](https://github.com/Tariq-Anjum/snipt/releases/latest/download/Snipt-arm64.apk)** and open it. Allow "Install unknown apps" for your browser or file manager when Android asks.
2. Choose how you want to run Snipt:
   - **Companion Mode** (v1.2.0): keep your existing default SMS app (such as Google Messages with RCS) and grant SMS/Contacts/Notification Access so Snipt reads and organizes messages and can reply through notifications.
   - **Default SMS app**: tap **Set as default** to let Snipt directly receive, send and delete SMS from Android's system store. Snipt warns you before switching that leaving Google Messages pauses RCS for that number.
3. If Android shows **"Restricted setting"**: Settings → Apps → Snipt → ⋮ (top right) → **Allow restricted settings**, then try again.

Play Protect may warn that the app comes from an unregistered developer. That is a warning about the distribution channel, not a malware finding; tap *More details → Install anyway*.

**From a computer over USB** (adb, USB debugging on):

```bash
curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash -s -- --android
```

Updates install over the old version and keep your messages. To go back to your previous SMS app, pick it as the default SMS app again; your messages stay in Android's SMS store.

### Linux desktop

```bash
curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash
```

User-scoped (no sudo): installs `~/.local/bin/snipt`, a launcher and icons. Add `--dry-run` to preview, `--uninstall` to remove (your data in `~/.local/share/app.snipt.sms` is kept). Needs `webkit2gtk-4.1` and `gtk3`. The Linux app opens and searches your encrypted Snipt backups; sending SMS and unlocking the Android Vault require the phone.

The installer downloads the release assets from GitHub and checks them against the release's `SHA256SUMS` before installing anything.

## Features

### Inbox that sorts itself
- Dynamic inbox tabs: **All, OTP, Personal, Banking, Transactions, Trading, Loyalty, Promotion, Vault**. Empty tabs stay hidden; the **OTP** tab appears for 15 minutes after the newest code arrives, and bank threads return to Banking after an OTP.
- Understands Indian **DLT sender headers** (`-S` service, `-T` transactional, `-P` promotional, `-G` government) combined with an on-device classifier and rules for OTPs, bills, autopay/due reminders, card repayments and service notices.
- Optional **Contacts** access (`READ_CONTACTS`) resolves saved names onto threads and powers the new-SMS contact picker.
- Dual-SIM dropdown filter, floating search bar across 10,000+ messages, configurable swipe and multi-select actions (Reply, Forward, Delete, Save to Vault), pinned reminders with actions and allow-listed biller links, and business-sender detection for non-replyable IDs.
- **Offline translation** of Hindi, Urdu, Hinglish, Marathi, Tamil, Telugu and Bengali SMS to English.

### Companion Mode (Android)
- Use Snipt alongside Google Messages (or Samsung Messages) without replacing your default SMS app, keeping native RCS active.
- Captures incoming SMS/RCS notifications via `NotificationListenerService` and supports inline replies via notification `RemoteInput`.
- Messaging notifications follow your default-SMS role by default (finance, budget and payment-reminder notifications stay on).
- **Companion Mode notices**: when Snipt is not the default SMS app, the Vault and delete actions clearly explain that Android and your default SMS app still keep their own copies of those messages (and deleting in Snipt removes only Snipt's copy), with an option to switch to Default SMS after an explicit RCS-off confirmation.

### Encrypted Vault & OTP protection
- **Conversation Vault**: move sensitive conversations out of the inbox into an encrypted Vault. Message bodies, MMS content and thumbnails, extracted codes, and copied finance/trade text are encrypted at rest with **AES-256-GCM** and removed from the search index, while finance totals stay aggregated while locked. New messages arriving for a vaulted conversation are sealed while locked using the vault's **X25519** public key.
- **PIN or biometric unlock with auto-lock**: backed by **Android Keystore**, supporting device screen lock / biometrics or a 6–32 digit Vault PIN (PBKDF2-HMAC-SHA256 with attempt back-off that persists across reboots). Locks again when Snipt leaves the foreground.
- **OTP vault**: one-time codes are encrypted with AES-256-GCM (Android Keystore-wrapped key), masked until Reveal, marked sensitive on the clipboard and wiped after 30 seconds. Notification actions: **Copy code, Reply, Mark read, Delete**.
- The Vault screen blocks screenshots and screen recording (`FLAG_SECURE`); optionally every screen does. Unlocking is Android-only; resetting requires re-authentication and permanently erases the vault key and local vaulted records.

### Money: UPI, cards, bank accounts & budget
- Reads bank, card and UPI alerts into a **ledger** with merchant, 3/4-digit account mask matching, reference and balance.
- Handles the hard cases: card **available-limit** amounts are not spending, **bill-due/autopay reminders** and **card repayments** are separated cleanly, transfers between your own accounts are not counted twice (including in budget history), credit-card spends made through UPI land in the card's cycle, and foreign-currency spends keep their currency.
- **Duplicate alerts count once**: identical SMS delivered twice, or a bank alert plus the merchant's SMS for the same purchase.
- Per-method **billing cycles** (UPI, credit card, savings account) with editable statement/due days and card credit limits, Active Cycle vs All History, **manual expenses/income**, **transaction overrides** (category, notes, flags), **savings goals**, and privacy-masked **EPF balance** — stored in SQLite and included in backups.
- **Monthly budget planner**: automatic spending categories with editable limits, **monthly reset day** (1–28), **Start fresh now** (undoable) and **Restore default limits**.

### Stock-trade tracking from SMS
- Automatically parses Indian broker, exchange and depository alerts (**Zerodha, Groww, Upstox, Angel One, NSE/BSE, CDSL/NSDL**) for Buy, Sell and Dividend events, ignoring rejected, cancelled or promotional alerts.
- Supports manual trade entry, an SMS quick-parser, and editable last-traded prices (LTP).
- Computes a **FIFO portfolio** with holdings, average buy cost, unrealized and realized P&L, dividends, and Indian **STCG (20%) / LTCG (12.5% above ₹1.25L)** tax estimates.
- Trades linked to vaulted conversations are sealed alongside their source messages while the Vault is locked.

### Redesigned animated home-screen widgets
- **Snipt messages widget**: Liquid-Glass translucent card (small, medium and large sizes) with tabbed chips (**All, Personal, OTP, Banking, Transactions**), one-shot page-flip animations on tab switch and new arrivals, inbox-matched contact names (even when Snipt is closed), an inline **Copy** button for active OTPs (auto-hidden when the 15-minute window expires; codes themselves are never displayed), and **tap-to-open** that jumps directly to that conversation. Vaulted conversations are excluded and previews clear immediately on move; message text can be hidden in Settings.
- **Monthly budget widget**: Liquid-Glass card with a progress ring, spent vs limit, remaining daily allowance and top categories; tapping opens the Budget tab.

### Cleanup and encrypted backup / restore
- **Weekly useless-SMS scan**: expired OTPs, old promotions, spam/phishing and finished deliveries. Never touches personal messages, transactions, starred messages or active reminders.
- **Encrypted backup** (`.mysms.enc`, PBKDF2-HMAC-SHA256 + AES-256-GCM) to any folder or cloud app through the system file picker (Drive, OneDrive, Dropbox, local storage), covering messages, settings, stocks, manual transactions, overrides, savings goals and sealed Vault records.
- **Deduplicated restore with safe ambiguity refusal**: merges atomically without creating duplicates (matching by sender, timestamp, direction, SIM, transport and content) and keeps vaulted records encrypted under the original installation's Vault key (prompting to unlock inside restore when existing vaulted messages must be compared). If a backup matches multiple ambiguous copies of a trade-linked message (or splits a thread across multiple local threads), Snipt refuses the restore without writing anything and reports how many copies and which day to clean up before retrying.

### Look and feel
- **7 color palettes** (Glass OS, Emerald, Warm Sand, Midnight, Ink Mono, Rosewood, Lagoon), **Liquid Glass** or **Crisp Solid** surfaces, and **System / Light / Dark** + **Pure black** OLED mode.
- **Pinch to resize message text** (the page itself never zooms) or use the Text size slider; keyboard-aware layout shrinks by the IME inset and hides the bottom menu while typing.
- Built for 90/120 Hz screens: compositor-only animations, native scrolling, zero idle frame ticks, and an automatic drop to Crisp Solid when power saver is on.

## Privacy

Full policy: [PRIVACY.md](PRIVACY.md).

- **No internet permission** on Android. No accounts, analytics, ads or trackers.
- Optional **Contacts** (`READ_CONTACTS`), **Biometric** (`USE_BIOMETRIC`) and **Notification Access** permissions on Android are used strictly on-device for contact names, Vault unlock and Companion Mode.
- Messages are stored in an app-private SQLite database. Android cloud backup of app data is disabled; the only backup is the encrypted `.mysms.enc` file you create yourself.
- Vault messages remain encrypted inside backups and require the original Snipt installation and Vault key to decrypt; OTP codes never appear in notifications or widget text.

## What it does not do (yet)

- **Native RCS**: Google does not let third-party apps run Google Jibe RCS; setting Snipt as the default SMS app pauses RCS for that number. Use **Companion Mode** to keep Google Messages as default with RCS active while Snipt organizes messages and replies via notifications.
- **MMS**: receive only. Pictures are shown once Android has checked their size; very large images are not displayed. Sending MMS is not supported.
- Real-carrier coverage so far has focused on Indian banks, UPI apps and brokers on arm64 Android; dual-SIM routing and delivery reports have had limited real-world testing.
- **Apple (iOS / iPadOS / macOS)**: multiplatform SwiftUI + shared Rust core architecture is planned in [docs/APPLE-ARCHITECTURE.md](docs/APPLE-ARCHITECTURE.md) (paused until Apple build hardware is available).

## Build from source

Requirements: Rust (see `rust-toolchain.toml`), Node 22+, JDK 21, Android SDK + NDK (for the APK), `webkit2gtk-4.1` (for Linux).

```bash
npm ci
cargo test --workspace --release --locked           # Rust core, store, crypto, MMS (+ TS parity fixtures)
TZ=Asia/Kolkata npx tsx --test src/engine/*.test.ts # TypeScript engine oracle & feature tests
npm run lint                                         # type check

# Linux binary
bash scripts/build-linux.sh

# Android APK (arm64); release signing reads ~/.config/mysms-signing/keystore.properties
source scripts/env.sh   # adjust paths for your machine
npx tauri android build --apk --target aarch64
```

### How it is built

| Layer | Technology |
|---|---|
| Core | Rust workspace: `sms-engine` (classifier, inbox tabs, DLT, OTP, finance, budget, stocks, translation), `sms-store` (bundled SQLite + FTS5, migrations, vault, portfolio, dedup restore), `sms-crypto` (OTP & conversation vault, backups), `sms-mms` (WAP/MMS decoder) |
| App shell | Tauri 2: one core shared by the Android WebView UI and the JNI receivers |
| Android | Kotlin plugin: default-SMS role, Companion Mode `NotificationListenerService`, receivers, sending, MMS download, contacts, notifications, Keystore biometric/PIN vault, animated widgets |
| UI | React 19, Tailwind CSS 4, Motion, TanStack Virtual |

The TypeScript engine in `src/engine` is the reference ("oracle"): `scripts/gen-fixtures.ts` generates fixtures from it, and the Rust port must reproduce them exactly.

## License

Snipt is **proprietary, source-available software**. Copyright © 2026 Tariq Anjum. All rights reserved.

You may read the code, and build and install it on your own devices for personal, non-commercial use. Redistribution, modified versions and commercial use need written permission. See [LICENSE](LICENSE) for the full terms. Third-party libraries and fonts remain under their own licenses.
