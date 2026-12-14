## Snipt 1.5.0

The Linux app now updates itself, like the phone app. Install over 1.4.x; your messages carry over.

**New**
- **Linux updates**: when you open Snipt on Linux, it checks GitHub for a newer version. Click **Install now**: it downloads the Linux app, checks it against the release's checksum and installs it for your user only (no password). Then click **Restart now**. Settings → Updates checks by hand.

**Note**
- This works for Snipt installed with the install command (in ~/.local/bin). Linux 1.4.x and older: run the install command once more to get 1.5.0.
- Phone: no changes besides the version number.

**Install:** Snipt on your phone offers this update by itself. Otherwise download `Snipt-arm64.apk` on your phone, or on Linux run
`curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash`.
