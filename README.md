<div align="center">

<img src="store/play/feature-graphic-1024x500.png" alt="Snipt banner with a blue message icon" width="640">

# Snipt

Snipt sorts your text messages on Android and lets you read saved copies on Linux.

![Release 1.2.0](https://img.shields.io/badge/release-1.2.0-2563EB?style=for-the-badge)
![Android 10 or newer](https://img.shields.io/badge/Android-10%2B-12805C?style=for-the-badge&logo=android&logoColor=white)
![Linux x86-64](https://img.shields.io/badge/Linux-x86--64-7C3AED?style=for-the-badge&logo=linux&logoColor=white)
![License for personal use](https://img.shields.io/badge/license-personal%20use-B45309?style=for-the-badge)

[Download for Android](https://github.com/Tariq-Anjum/snipt/releases/latest/download/Snipt-arm64.apk) · [Install on Linux](#linux-desktop)

</div>

## 💬 What is this?

Snipt is an app for SMS, the regular text messages you get on your phone. On Android, it can work alongside your usual texting app or become your main texting app. On Linux, Snipt opens and searches backups you made on your phone. Use your phone to send texts and unlock your Vault.

The Android app sorts messages on your phone without using the internet. It has no accounts, ads or trackers.

## 👋 Who is it for?

Snipt is for people who want to find personal messages and sign-in codes in a busy inbox. Its spending and stock tools are designed around text alerts from Indian banks, payment apps and brokers.

## ✨ What can it do?

| Feature | What you can do |
| --- | --- |
| 🔎 Sort and search | Sort and search texts, including personal messages, bank alerts and promotions. |
| 🔒 Private Vault | Lock private conversations and one-time sign-in codes in a Vault. Open it with your phone's screen lock, a fingerprint or a PIN you choose. |
| 💳 Spending and stocks | Turn bank, card and UPI payment alerts into a spending list. Set a monthly budget and track stock trades from broker alerts. |
| 🌐 Translation | Translate supported languages into English without an internet connection. |
| 🧹 Clean-up and shortcuts | Find expired codes and old promotions in a weekly clean-up. Add shortcuts for messages and your budget to your Android home screen. |
| 💾 Backups | Save and restore a password-protected backup. Choose where to save it. |

> [!NOTE]
> Messages in the Vault still need the original Snipt installation to unlock.

## 🚀 How to start

### Android

1. On a phone running Android 10 or newer with a 64-bit ARM processor (arm64), [download the Android installer][android-download].
2. Open the downloaded file. If Android asks, allow your browser or Files app to **Install unknown apps**. You can turn that permission off after installing Snipt.
3. Open Snipt and choose how you want to use it.
   - **Companion Mode** keeps your current texting app in charge. Allow Snipt to read texts and give it **Notification Access** so it can organize messages and reply through notifications that offer a reply. This keeps RCS, the chat features in apps such as Google Messages, active.
   - **Set as default** makes Snipt your main texting app for sending, receiving and deleting regular texts. Switching from Google Messages pauses its RCS chats. Snipt can receive picture messages (MMS) in this mode.

> [!WARNING]
> In Companion Mode, your usual texting app can still keep its own copies of messages you lock or delete in Snipt.

> [!TIP]
> If you see **Restricted setting** when granting access, open **Settings → Apps → Snipt**. Tap the three-dot menu and choose **Allow restricted settings**, then try again.

[android-download]: https://github.com/Tariq-Anjum/snipt/releases/latest/download/Snipt-arm64.apk

### Linux desktop

```mermaid
flowchart LR
    A["Save a backup on Android"] --> B["Copy it to your computer"]
    B --> C["Restore it in Snipt on Linux"]
    C --> D["Read and search your texts"]
```

1. Use a 64-bit Intel or AMD Linux computer (x86-64) with the `webkit2gtk-4.1` and `gtk3` packages. These packages help Snipt display its window.
2. Open Terminal, paste this line and press Enter. It downloads and checks the release files, then installs Snipt for your user account.

   ```bash
   curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash
   ```

3. Open **Snipt** from your apps menu. In the empty inbox, click **Open Vault & Backup**.
4. Enter the password you chose when you made the backup on your phone. Click **Restore Backup** and select the backup file you copied to your computer.

## 📦 Current status

[Snipt 1.2.0](https://github.com/Tariq-Anjum/snipt/releases/latest) is available for Android and Linux. Testing on Android phones is ongoing. The [release notes](docs/RELEASE-1.2.0.md) list what changed, and the [known issues](docs/PENDING-ISSUES.md) cover features still being tested.

## 🧭 Need more detail?

- [Android installation notes](docs/INSTALL-ANDROID.md)
- [Privacy policy and backup details](PRIVACY.md)

<a id="for-developers"></a>

<details>
<summary>For developers</summary>

Snipt shares a Rust core across Android and Linux using Tauri. The interface uses React, and Android messaging uses a Kotlin plugin. Tests compare the Rust message engine with fixtures generated from the TypeScript engine. See the [architecture notes](docs/ARCHITECTURE.md) and [Android development notes](docs/ANDROID-NOTES.md).

Building from source requires [Rust](rust-toolchain.toml) and Node.js 22 or newer. Linux also needs `webkit2gtk-4.1`. Android needs JDK 21 and the Android SDK and NDK.

```bash
npm ci
cargo test --workspace --release --locked
TZ=Asia/Kolkata npx tsx --test src/engine/*.test.ts
npm run lint
```

Build for Linux with [the build script](scripts/build-linux.sh).

```bash
bash scripts/build-linux.sh
```

For the Android build, adjust [the environment script](scripts/env.sh) for your machine first.

```bash
source scripts/env.sh
npx tauri android build --apk --target aarch64
```

To install on a phone over USB, enable USB debugging and use the Android command-line tool `adb`.

```bash
curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash -s -- --android
```

</details>

## 📄 License

You can read the code and install Snipt on your own devices for personal use. Sharing copies, publishing modified versions or using it commercially requires written permission. See the [license](LICENSE) for the full terms.
