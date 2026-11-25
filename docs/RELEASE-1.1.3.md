## Snipt 1.1.3

**Fixes**
- **Honest RCS labels**: imported RCS threads now say "Imported RCS · Replies via SMS" (and "SMS fallback (RCS unavailable to 3rd-party apps)" in the Engine Inspector) when SMS replies are available. The read-only viewer and business sender threads just say "Imported RCS".
- **RCS Chats filter**: shown only when native RCS is available or you actually have RCS threads.
- **Default-SMS banner**: now says MMS receive is supported (MMS send is not supported yet).
- **Delete failures**: delete screens show a notice if Snipt could not confirm a message was deleted.

**Install:** download `Snipt-arm64.apk` on your phone, or on Linux run
`curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash`.
