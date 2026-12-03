# Snipt — pending issues (parked after 1.2.0)

Status on 2026-12-03: **1.2.0 is public** (GitHub release v1.2.0, marked Latest; phone APK, Linux app and checksums).
Work is **paused on purpose**: the owner and other users will test and use 1.2.0 for a while first.
The next round (1.2.1 or later) starts from this list plus whatever the testers report.

When resuming: read this file first, then collect tester feedback, then plan the round.

## 1. Known bugs (code)
1. **Widget: OTP row can leave the OTP tab early** (rare, display only, no privacy leak).
   The UI rewrites the widget snapshot without the thread's OTP time (`src/api/widgetSnapshot.ts` ~line 77),
   so a later ordinary SMS can move a thread with a still-fresh OTP out of the OTP tab.
   Fix idea: the UI snapshot carries each thread's latest OTP timestamp.
2. **Widget: a just-vaulted message preview can show** (rare, needs a database read fault).
   If the vault-id lookup fails during a restore while an SMS arrives, the widget can show a preview of a newly vaulted thread.
   Fix idea: on lookup failure set a native "previews suspended until next good sync" flag.
3. **Smaller items from the last verification** (re-check each still happens before fixing):
   - in-app mark-as-read race window;
   - locked Vault finance row shows debits only;
   - vaulted amounts from earlier months missing from the chart;
   - PIN back-off: 5-second tolerance edge, and an old stored wait time is not migrated.
4. **Vault: legacy stock-trade import edge cases** flagged by the security review (core vault encryption itself was judged sound).

## 2. Not yet checked on a real phone
Companion Mode (RCS capture and reply through Google Messages), notification actions, Vault flows,
widgets, swipe and long-press, theme screenshots. Testers' reports will cover most of these.

## 3. Needs outside input
- **Stocks:** real broker/trading SMS are needed to tune the parser (from the owner's other phone; masked shapes only).
- **Play Store:** check Google's SMS-permission policy before any Play submission.
- **Second-family vault review** (Gemini) was blocked by harness permissions; retry when available.

## 4. Housekeeping
- Owner's phone does not have the final 1.2.0 build yet: install `Snipt-arm64.apk` from the GitHub release over the old version (messages stay).
- Phone USB link to the laptop drops often (cable, port or USB mode) — check before the next device-testing round.

## 5. Where the history is
- Release notes: `docs/RELEASE-1.2.0.md`; plan and contracts: `docs/ALLINONE-PLAN-20261130.md`.
- Full work record (local workspace, not in this repo): `docs/way-forward/I/RESULT-SNIPT-120-ALLINONE-20261201.md`.
