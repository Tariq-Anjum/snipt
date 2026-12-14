## Snipt 1.3.0

A security update. Install over 1.2.x; your messages carry over.

**New**
- **Quantum-safe Vault**: messages delivered into a locked Vault are now sealed with a two-layer lock: the existing X25519 lock plus ML-KEM-768, the new post-quantum standard (FIPS 203). Data copied today can't be opened later by a quantum computer.
- **Automatic switch**: the next time you unlock the Vault, it moves to a new two-layer key. Vault messages sealed before stay readable with the old key, which is kept only for reading.
- Backups carry the new key.

**Note**
- Backups made with 1.3.0 need Snipt 1.3.0 or newer to restore. Update the Linux app too.

**Install:** download `Snipt-arm64.apk` on your phone, or on Linux run
`curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash`.
