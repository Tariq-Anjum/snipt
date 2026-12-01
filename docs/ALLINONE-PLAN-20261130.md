# Snipt All-in-One update — plan and contracts (2026-11-30)

Owner brief: falak-work/state/snipt-allinone-20261130/OWNER-BRIEF.md (verbatim copy of the owner request).
Branch: `allinone-20261130` (GitHub web update bed0f87 merged on top of local 1.1.3 at 7228582).
Team (owner: no Astra, no Fable): Opus-5.5 orchestrates/designs/merges; Sol-6.2 (Codex) implements three
parallel slices in separate git worktrees; Terra-6.1-High first review; Opus-5.5-High second review;
vault security: Terra-6.1-High + Opus-5.5-High separately; final review Opus-5.5 (highest effort).
Falak work space `snipt-allinone-20261130`: story journal + cheap advisory review bot.

## Ground rules for every implementer
- Read AGENTS/README, docs/ARCHITECTURE.md, docs/PARITY-NOTES.md first. Ponytail skill (full):
  /mnt/MD/AI-tools/local-policy/reference/ponytail/ebd8654/SKILL.md.
- **Never remove working functionality.** Additive changes; keep backup format ids (`.mysms.enc`,
  `mySMS-encrypted-backup-v1`) unchanged.
- Rule/classifier changes go into BOTH `src/engine/*.ts` and `crates/sms-engine` (parity), then regenerate fixtures:
  `TZ=Asia/Kolkata npx tsx scripts/gen-fixtures.ts`. Stored rows need a new migration step
  (pattern in crates/sms-store/src/migrate.rs).
- Builds: `CARGO_BUILD_JOBS=6` (OOM history). Never run two cargo builds at once on this machine: Rust builds take
  the lock file /mnt/MD/AI-tools/falak-work/state/snipt-allinone-20261130/cargo.lock via
  `flock /mnt/MD/AI-tools/falak-work/state/snipt-allinone-20261130/cargo.lock cargo ...`.
- Gates before you finish (report exact commands + results in your final message):
  `npx tsc --noEmit`, `npx tsx --test src/engine/*.test.ts src/components/*.test.mjs src/api/*.test.ts`,
  `flock … cargo test --workspace` (slices touching Rust), `npm run build`,
  `/mnt/MD/AI-tools/qcheck/bin/qcheck diff 7228582` (no new errors; list kept warnings with reasons).
- Private data: real SMS never leaves this machine. Use only fixtures and the redacted corpus if one is provided.
- Commit on your slice branch with clear messages ending
  `Co-Authored-By: GPT-6.2-Sol <noreply@openai.com>`. Do not push. Do not touch files owned by another slice
  except the shared contract files listed below, and there only add, never rename.

## Shared contracts (all slices code against these; add-only)

### C1 Inbox tabs (replaces the old filter chips in the UI; the stored `Category` enum stays for compatibility)
`InboxTab = 'All' | 'OTP' | 'Personal' | 'Banking' | 'Transactions' | 'Trading' | 'Loyalty' | 'Promotion' | 'Vault'`
Deterministic function in engine (TS `src/engine/inboxTab.ts`, Rust `crates/sms-engine/src/inbox_tab.rs`, parity fixtures):
`inboxTab(input: {sender, senderKind, body, classification, financeParsed?, isSavedContact, hasOtp}) -> InboxTab`
Order of rules: OTP (has OTP code) → Personal (saved contact, or a phone-number sender with human text, no DLT header)
→ Trading (broker/depository/RTA/AMC/exchange senders or trade/MF/SIP/allotment/contract-note/dividend text)
→ Banking (credit/debit/balance/UPI/wallet/card/EMI/loan/bank alerts incl. failed/reversed/refund to account)
→ Loyalty (account-specific earned/redeemed/expiring points, cashback credited, vouchers *issued to you*; NOT generic
"earn up to"/"get X% off"/"shop now" bait) → Transactions (orders, purchases, deliveries, bookings, bills/recharges/
utility payments, subscriptions, service alerts tied to the user) → Promotion (marketing, offers, spam, DLT `-P`
suffix, everything else from business senders).
Vault is never computed: it is the manual vault set.
OTP tab is hidden by default and visible only within 15 minutes of the newest OTP message's arrival (UI rule).
Every tab except All is hidden when it has zero messages. Counts come from a per-thread `inboxTab` of the latest message
(store column `inbox_tab`, migration + backfill on upgrade).

### C2 Settings keys (UI owns storage; native reads the ones it needs through the existing settings/prefs bridge)
`messaging.notifications` (bool; follows default-SMS role: ON when Snipt holds the role, OFF when not, user can override
while default), `messaging.sms.deliveryReports`, `messaging.mms.autoDownload`, `messaging.mms.maxSizeKb`,
`messaging.groupMms`, `messaging.charCounter`, `messaging.signature`, `messaging.sendOnEnter`,
`messaging.rcs.companion` (bool), `finance.notifications` (default ON regardless of role),
`budget.notifications` (default ON), `reminders.payment` (default ON), `inbox.searchPosition` ('bottom'|'top', default bottom),
`inbox.swipeLeftToRight` (default 'delete'), `inbox.swipeRightToLeft` (default 'reply'), values
'delete'|'reply'|'vault'|'forward'|'none', `vault.lock` ('biometric'|'pin'), `ui.theme`, `ui.mode`.

### C3 Native commands (plugin `telephony`, Kotlin; TS wrappers in src/api/telephony.ts)
- `status` gains: `contactsGranted`, `notificationListenerEnabled`, `phoneGranted`, `notificationsGranted`.
- `requestPermissions({set: ['sms','contacts','phone','notifications']}) -> status` (works when not default SMS:
  READ_SMS/RECEIVE_SMS/SEND_SMS, READ_CONTACTS, READ_PHONE_STATE/READ_PHONE_NUMBERS, POST_NOTIFICATIONS).
- `listContacts() -> {contacts: [{name, numbers: string[], starred}]}`; `openNotificationListenerSettings()`;
  `companionReply({conversationKey, address, body}) -> {sent: boolean, reason?}`;
  `openDefaultSmsAppSettings()`, `openAppNotificationSettings({package})` (for turning off Google Messages notifications);
  `biometricUnlock({reason}) -> {ok, error?}` (BiometricPrompt, DEVICE_CREDENTIAL fallback);
  `vaultKey()` reports vault status. Native code unwraps the data key after authentication.
- Event `companion-message` → ingested through the same core ingest path with `protocol: 'RCS'|'SMS'` and
  `source: 'companion'`, de-duplicated against provider rows (address + body + 2-minute window).
- Role change (`onResume` / role result): emit `default-role-changed {held}`; UI applies C2 messaging defaults.

### C4 Vault (owner decision on 2026-12-01)

- Moving a conversation into the vault encrypts its bodies, MMS content, extracted codes and copied transaction text with AES-256-GCM. Each sealed record has a fresh nonce and authenticates its original message and thread IDs. Snipt removes the searchable text and keeps the amounts, dates and directions that finance totals need.
- Android Keystore protects the data key through the configured PIN or device authentication. The core receives it only during an unlocked session and clears it on lock or expiry. New arrivals use the vault's X25519 public key for delivery while locked. The private key is wrapped with the data key.
- Opening the vault decrypts in memory. Moving a conversation out after unlock restores the stored text and search index. The first unlock after upgrading also encrypts older vault conversations. Until then, older vault messages stay hidden and the screen shows the migration notice.
- A backup contains the sealed vault records and wrapped keys under the backup passphrase. Restore preserves the ciphertext and original authenticated IDs, including when local IDs change. Reading those records still requires the original Snipt installation and Vault key. Re-authenticating to reset destroys that key and the local vault records.
- Restore matches messages by sender/time/direction/SIM/transport plus content; a sealed copy is compared only with the vault key. Restoring an ordinary backup (or a re-sealed vault backup) into a locked vault asks to unlock first; the same vault backup restores locked.
- Android and Google Messages can keep their own copies. The vault screen links to the default SMS app so the user can open the conversation and delete those copies.
- Snipt removes legacy portfolio copies from WebView localStorage on a best-effort basis. Android's WebView manages compaction of its storage files, so app code cannot guarantee erasure of older bytes from those files.
- The upgrade removes a legacy SMS trade only when a rebuilt SMS trade has the same stored message ID. Other linked trades follow their source messages into the vault.
- An importer used only in pre-release test builds could save SMS trades as manual entries without a message ID. These entries may still appear while the vault is locked. On an affected test install, delete those manual trades from the portfolio or clear Snipt's app data to start fresh. This importer never shipped in a release.
- A stock trade whose source message is not on this device (deleted, or a legacy trade whose message is missing) is an ordinary portfolio entry and stays visible while the vault is locked; trades linked to vault messages are sealed with them.
- Pre-release test builds r7–r8 could keep unlinked trades in a separate vault table; the upgrade keeps the unsealed ones as ordinary trades and drops sealed ones, and backups from those builds that contain them are refused.
- The vault suppresses message contents in Snipt notifications and clears existing notifications and widget previews after a move. Search supports an optional offset so select-all can page through every match.
- R11: Android restore unlocks after file selection (held backup, 5 min, locks after); matched vaulted MMS gets missing attachments; ambiguous trade source refuses the restore and lets the user pick a duplicate to delete before retrying.

## Slices

### S-NATIVE (worktree ../snipt-wt-native, branch slice/native) — Sol-6.2 High
Owns: plugins/tauri-plugin-telephony/**, src-tauri/src/jni_bridge.rs, src-tauri/gen/android/** manifest bits,
src/api/telephony.ts (+ types it needs in src/api/types.ts, add-only).
1. Companion Mode: `SniptNotificationListenerService` (Google Messages + Samsung Messages + the device's default SMS
   package), MessagingStyle extraction, RemoteInput reply cache per conversation, `companionReply`. RCS messages
   captured this way get protocol RCS. Works fully when Snipt is NOT the default SMS app.
2. READ_CONTACTS + listContacts + PhoneLookup name resolution feed (src/engine/contacts.ts is the matcher).
3. Permissions when not default (C3 requestPermissions); status fields.
4. Default-role change event + messaging notification gating: Snipt's SMS/MMS notifications only post when
   `messaging.notifications` is ON (default follows role). Finance/budget/payment-reminder notifications post
   regardless of role when their toggles are ON (default ON).
5. **Bug #32**: notification Mark read / Delete removes the notification but the app later shows the message
   unread/undeleted. Diagnose with evidence first (fault-loop): suspects — open UI holds a stale in-memory list and is not
   refreshed (no event emitted after the receiver writes), provider write silently ignored when not default SMS, or a
   later reconcile/import re-reads provider state. Fix the root cause; add a test where possible; the open UI must refresh.
6. Biometric/PIN vault key support (C3). PIN: never stored in clear; PBKDF2/Argon2-style KDF with salt, key wrapped by
   Android Keystore; constant-time compare; attempt back-off.
7. Widgets (#33): more transparent Liquid-Glass look (translucent rounded background, subtle border/gradient, readable
   text in light and dark), keep current data and taps.
Device checks need `adb` (/mnt/MD/AI-tools/android-sdk/platform-tools/adb, serial 10BE4K2BRB000CK). If the device is not
attached, finish the code + unit tests and list the device checks as pending in your final message.

### S-ENGINE (worktree ../snipt-wt-engine, branch slice/engine) — Sol-6.2 Medium
Owns: crates/sms-engine/**, crates/sms-store/** (migrations), crates/sms-types/** (add-only), src/engine/** (except UI),
scripts/gen-fixtures.ts, fixtures.
1. C1 `inboxTab` in TS + Rust with parity fixtures; store column + migration + backfill; counts per tab per SIM;
   query by tab. Expose through the existing Tauri commands/devFallback (add `tab` to the inbox query + counts).
2. **Bug #30** accounts: a card/account transaction falls into a generic "Main card/account" although the SMS carries
   the last 3 (or 4) digits. Support masks like `XX123`, `xx3628`, `****123`, `A/c no. XXXXXXX123`, `ending 123`,
   `a/c *123`, `Card no. XX1234`, `ac x123`, `A/c ...123`; match a 3-digit mask to an existing 4-digit account when
   the last 3 digits agree for the same bank; never create a phantom generic account when digits are present.
   Migration re-parses stored finance rows so the extra account disappears.
3. Rule fine-tuning (#2, #31): deterministic classifier + finance parser quality. Build a labelled fixture set
   (at least 150 synthetic-but-realistic Indian SMS across all C1 tabs incl. tricky cases: OTP for a purchase, bank
   promo vs bank alert, "points credited" vs "earn points", refund, failed txn, credit-card bill due/statement,
   UPI collect request, mandate/autopay, MF SIP/redemption/CAS, CDSL/NSDL demat debit, contract note, IPO allotment,
   dividend, recharge, electricity bill, delivery, booking, loan EMI, salary credit). Report per-tab precision/recall
   before and after. Incorporate the APK research when it lands (docs/research/APK-FEATURES-20261130.md) — sender lists
   and keyword tables only, no copied code.
4. PENDING §3 parity port: `stocks.rs` (parse + FIFO portfolio, mirror src/engine/stocks.ts), SQLite tables
   stock_trades, stock_ltp, manual_transactions, txn_overrides, savings_goals; include in backup (schemaVersion 2, v1 still
   imports); Tauri commands + src/api wrappers with devFallback kept.
5. Finance model for the UI (#28b): payment methods list (account/card, bank, last digits, type), billing cycle per
   credit card (statement day / due day, parsed from statement SMS, manually editable), latest balance per account and
   available/total credit limit (parsed + manual override).

### S-UI (worktree ../snipt-wt-ui, branch slice/ui) — Sol-6.2 Medium
Owns: src/App.tsx, src/components/**, src/index.css, index.html, src/hooks/**, src/api/* except telephony.ts.
Code against C1–C3 with feature detection (fallback when a native command/engine field is missing, e.g. devFallback).
1. Top bar (#22): left: logo + "snipt" wordmark in a beautiful italic display font (theme-aware), right: SIM dropdown
   (default "All SIMs") + settings gear. Selection mode (#27): a contextual bar slides down over it with Reply, Forward,
   Delete (bin), Vault icons + select-all checkbox + count + close.
2. Inbox (#20, #21, #29): chips All + C1 tabs, each hidden when empty; OTP chip only for 15 min after newest OTP; Personal
   shows RCS threads with a distinct accent. Reminders pinned above the first thread in a distinct shade card with actions
   (mark paid/done, snooze, dismiss, open related app/website when known).
3. Search (#23): floating glass search bar, bottom above the nav by default; Settings → Inbox → position top/bottom.
4. Swipe (#25): per-row swipe both directions, configurable actions (C2), default L→R delete, R→L reply; undo toast for delete.
5. Long-press (#26): Reply, Forward, Delete, Save to Vault, Select, Select all (current tab).
6. Bottom nav (#28): Inbox, Finance, Budget, Stocks (auto-hidden when there are no trading messages/trades), Settings.
   Finance has inner tabs: Payment methods, Billing cycles, Balances & limits (manual credit-limit edit in finance
   settings), Transactions. Budget: budget planner (monthly + per category + default budget, history, recommended budget),
   goals (see owner screenshots). Each page has its own settings section.
7. Settings (#14–#19, #24, #28e): organised groups — General, Inbox & Messaging (SMS/MMS/RCS settings from C2, enabled when
   default, greyed with explanation when not), Notifications (messaging follows role; finance/budget/payment reminders
   default ON with toggles), Permissions (SMS, Contacts, Phone, Notifications, Notification access — status + grant),
   Themes, Vault & Backup (lock type biometric/PIN), Reminders (payment reminders toggle default ON).
   Default-SMS switch keeps the RCS-off warning and adds (#18): explains native RCS is not supported as default, recommends
   staying non-default (companion), and urges: allow all permissions + notification access, and turn off notifications in
   Google Messages (button opens that app's notification settings).
8. Themes (#1): review the 5 themes; light mode text darker/bolder (WCAG AA ≥ 4.5:1 body, ≥ 3:1 large), add 2–3 more
   themes; more Liquid-Glass surfaces without idle frame cost (keep 1.1.2 zero-idle-burn rule: no infinite animations).
9. New message (#4): compose to saved contact or new number (contacts from listContacts when granted).
10. Vault (#20g, #24): manual add/remove, locked view behind biometric or app PIN (C3), auto-lock on background.

## Integration (orchestrator)
Merge order: S-ENGINE → S-NATIVE → S-UI into `allinone-20261130`; resolve contract drift; full gates; qcheck diff; APK build;
device install + checks; reviews; final review. Owner gates: push to GitHub, release publication.
