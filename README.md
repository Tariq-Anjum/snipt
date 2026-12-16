<div align="center">

<img src="store/play/feature-graphic-1024x500.png" alt="Snipt banner with a blue message icon" width="640">

### Your text messages, sorted and private. Now it updates itself.

![Release 1.5.0](https://img.shields.io/badge/release-1.5.0-2563EB?style=for-the-badge)
![Quantum-safe Vault](https://img.shields.io/badge/vault-quantum--safe-06B6D4?style=for-the-badge)
![Messages stay on your phone](https://img.shields.io/badge/messages-stay%20on%20your%20phone-12805C?style=for-the-badge)
![Android 10+](https://img.shields.io/badge/Android-10%2B-6366F1?style=for-the-badge&logo=android&logoColor=white)
![Linux](https://img.shields.io/badge/Linux-x86--64-D946EF?style=for-the-badge&logo=linux&logoColor=white)
![Personal use](https://img.shields.io/badge/license-personal%20use-FB7185?style=for-the-badge)

[**⬇️ Download for Android**](https://github.com/Tariq-Anjum/snipt/releases/latest/download/Snipt-arm64.apk) · [**🐧 Install on Linux**](#-linux-computer) · [**🆕 What's new**](#-whats-new)

<img src="store/play/screenshots/01-inbox.png" alt="Snipt inbox with tabs for OTP, Personal, Banking and more" width="260"> <img src="store/play/screenshots/02-otp-vault.png" alt="Sign-in codes and the locked Vault" width="260"> <img src="store/play/screenshots/04-finance-budget.png" alt="Monthly budget ring and spending" width="260">

</div>

## 💬 What is this?

Snipt is a texting app for Android. It sorts your text messages into tidy tabs (codes, personal, bank, shopping) so the important ones are easy to find. On a Linux computer, Snipt opens the backups you make on your phone so you can read and search them there.

Everything happens **on your phone**. Snipt has no account, no ads and no tracking. It uses the internet for one thing only: asking GitHub whether a newer Snipt exists, and downloading it when you say so. Your messages never leave your phone.

## 👋 Who is it for?

For anyone whose inbox is full of codes, bank alerts and offers, and who just wants to find the messages that matter. The money and stock tools are made for text alerts from Indian banks, payment apps and brokers.

## 🆕 What's new

| | |
| --- | --- |
| 🐧 **Linux updates itself** (1.5) | When you open it, the Linux app checks GitHub. If a newer Snipt exists, click **Install now**, then **Restart now**. It installs for your user only (no password), checks the download first and keeps your data. |
| ⬆️ **Android updates itself** (1.4) | Each time you open Snipt, it asks GitHub whether a newer version exists, shows what's new and offers **Install now**. Or look yourself: **Settings → Updates → Check now**. |
| 🔐 **Checked before install** | The new version downloads only after you tap Install, and is checked to be complete and really Snipt. Android asks once more, and refuses any copy we did not sign. |
| 🌐 **Internet for updates only** | Snipt talks only to GitHub, and sends nothing about you or your messages. |
| 🛡️ **Quantum-safe Vault** (1.3) | Locked chats use encryption made to resist future quantum computers. See the [1.3.0 notes](docs/RELEASE-1.3.0.md). Backups made with 1.3.0 or newer need Snipt 1.3.0 or newer to restore. |

> [!NOTE]
> The first time, Android asks you to allow Snipt to **install unknown apps**. Allow it, go back, and tap **Install now** again. Your messages and settings stay. After an update, tap the notice **Snipt is installed** to open it again.

Self-updating lasts until Snipt is in an app store; then the store does the updating.

## ✨ What can it do?

| | |
| --- | --- |
| 🗂️ **Smart tabs** | OTP, Personal, Banking, Transactions, Trading, Loyalty and Promotion. Empty tabs hide themselves. |
| 🔢 **Sign-in codes** | New codes show at the top for 15 minutes, with a Copy button. |
| 🔒 **Private Vault** | Lock private chats away. Open them with your screen lock, fingerprint or a Snipt PIN. Vault messages are hidden from search and widgets, and now quantum-safe. |
| 🤝 **Companion Mode** | Keep Google Messages (and its RCS chats) as your main app. Snipt sorts and replies through notifications. |
| 💳 **Money** | Bank, card and UPI alerts become a spending list, with a monthly budget, card limits and savings goals. |
| 📈 **Stocks** | Buy, sell and dividend alerts from brokers become a portfolio with profit, loss and tax estimates. |
| ⏰ **Reminders** | Bill and due-date reminders pinned above your messages. |
| 🌐 **Translate** | Turn supported languages into English, without the internet. |
| 🧹 **Clean-up** | A weekly sweep finds old codes and promotions. |
| 🏠 **Widgets** | A glass message widget with tabs, and a budget ring. |
| 💾 **Backups** | Password-protected backups, saved wherever you choose. Read them on Linux. |

## 🚀 How to start

### 📱 Android

1. On an Android 10 or newer phone, [**download Snipt**](https://github.com/Tariq-Anjum/snipt/releases/latest/download/Snipt-arm64.apk).
2. Open the file. If Android asks, allow **Install unknown apps** (you can turn it off again afterwards).
3. Open Snipt and pick how to use it:
   - **🤝 Companion Mode**: your current texting app stays in charge and keeps RCS. Give Snipt **Notification Access** when asked.
   - **⭐ Set as default**: Snipt becomes your main texting app. This pauses Google Messages' RCS chats.

Already have Snipt? From 1.4.0 on, Snipt offers new versions by itself (**Settings → Updates**). On older versions, install the new one over the old one. Your messages stay.

> [!TIP]
> If you see **Restricted setting**, open **Settings → Apps → Snipt**, tap **⋮** and choose **Allow restricted settings**, then try again.

> [!WARNING]
> In Companion Mode, your usual texting app can still keep its own copy of messages you lock or delete in Snipt.

### 🐧 Linux computer

```mermaid
flowchart LR
    A["📱 Save a backup on your phone"] --> B["📂 Copy it to your computer"]
    B --> C["🔓 Restore it in Snipt"]
    C --> D["🔎 Read and search"]
```

1. You need a 64-bit Intel or AMD computer with the `webkit2gtk-4.1` and `gtk3` packages.
2. Open Terminal, paste this line and press Enter. It downloads, checks and installs Snipt for your user:

   ```bash
   curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash
   ```

3. Open **Snipt** from your apps menu and click **Open Vault & Backup**.
4. Type your backup password, click **Restore Backup** and pick the file.

From 1.5.0 the Linux app offers new versions by itself (**Settings → Updates**). Older Linux versions: run the line in step 2 again.

### 🤖 Let an AI agent do it

Turn on **USB debugging** on your phone, plug it into your computer, then paste this into an AI agent that can run commands there, such as Claude Code or Codex. It needs `adb` (Android platform-tools) on the computer:

```text
Install Snipt on my Android phone over USB.
Follow https://github.com/Tariq-Anjum/snipt: run its install.sh with --android, then tell me when it is done.
```

## 🔄 Update or remove

Snipt offers new versions by itself (**Settings → Updates**) on both Android and Linux. To remove the Linux app (your data stays):

```bash
curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash -s -- --uninstall
```

On Android, remove it like any app. If Snipt was your default texting app, pick your old one again first.

## 📦 Status

[Snipt 1.5.0](https://github.com/Tariq-Anjum/snipt/releases/latest) is out for Android and Linux. See the [release notes](docs/RELEASE-1.5.0.md) and the [known issues](docs/PENDING-ISSUES.md).

## 🧭 More help

- [📱 Android install notes](docs/INSTALL-ANDROID.md)
- [🔐 Privacy and backups](PRIVACY.md)

<details>
<summary>🛠️ For developers</summary>

Snipt shares one Rust core between Android and Linux using Tauri. The screens use React; Android messaging uses a Kotlin plugin. See the [architecture notes](docs/ARCHITECTURE.md) and [Android notes](docs/ANDROID-NOTES.md).

**Vault encryption:** locked delivery seals each record to a hybrid drop key: X25519 + ML-KEM-768 (FIPS 203), both secrets combined in HKDF-SHA256, then AES-256-GCM. X25519-only keys from 1.2.x still open; unlocking replaces the active key with a hybrid one.

You need [Rust](rust-toolchain.toml) and Node.js 22 or newer. Linux also needs `webkit2gtk-4.1`; Android needs JDK 21 and the Android SDK and NDK.

```bash
npm ci
cargo test --workspace --release --locked
TZ=Asia/Kolkata npx tsx --test src/engine/*.test.ts
npm run lint
bash scripts/build-linux.sh                       # Linux
source scripts/env.sh && npx tauri android build --apk --target aarch64   # Android
```

Install on a phone with USB debugging on:

```bash
curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash -s -- --android
```

</details>

## 💬 Questions, ideas or problems?

[Open an issue](https://github.com/Tariq-Anjum/snipt/issues) to report a problem or ask for a feature. snipt is made and looked after by one person, so only the owner changes the code; pull requests are switched off, and good ideas from issues are added with credit.

## 📄 License

You can read the code and install Snipt on your own devices for personal use. Sharing copies, publishing changed versions or commercial use needs written permission. See the [license](LICENSE).
