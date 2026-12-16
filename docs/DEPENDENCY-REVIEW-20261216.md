# Dependency review — 2026-12-16

Scope: owner-approved watcher job, limited to this folder. The owner clarified
that `npm outdated` is the update list and requested newest stable versions,
with Motion, Lucide and Node types tried separately. No push, publication,
release, installation of the app or live updater test was performed.

## Changes

Updated package.json and package-lock.json. Existing exact pins and caret range
styles were retained. No application source or Rust dependency was changed.

| Package | Installed before | Installed after |
| --- | --- | --- |
| @fontsource-variable/dm-sans | 5.3.0 | 5.3.1 |
| @fontsource-variable/plus-jakarta-sans | 5.3.0 | 5.3.1 |
| @tanstack/react-virtual | 3.14.26 | 3.15.1 |
| @tauri-apps/api | 2.12.5 | 2.13.0 |
| @tauri-apps/cli | 2.12.6 | 2.13.1 |
| @types/node | 22.20.5 | 26.6.12 |
| @types/react | 19.3.0 | 19.3.4 |
| @vitejs/plugin-react | 6.3.0 | 6.3.1 |
| autoprefixer | 10.7.0 | 10.7.1 |
| lucide-react | 0.546.0 | 1.93.0 |
| motion | 12.43.0 | 15.0.3 |
| tsx | 4.23.15 | 4.23.16 |
| vite | 8.3.8 | 8.4.4 |

The smaller updates passed first. Motion, Lucide and Node types were then
installed in that order, one at a time. Each stage separately passed
`npm run lint`, `npm run build`, and
`TZ=Asia/Kolkata ./node_modules/.bin/tsx --test src/engine/*.test.ts`
(70 passed, zero failed at each stage). All three major updates were kept.
Registry peer metadata for Motion and Lucide includes React 19.
Node types do not change the Node runtime; checks ran on Node 26.15.0.

## Verification

- Before updates: type check, production frontend build and 70 JavaScript tests passed.
- Final JavaScript stage: type check, production frontend build and 70 tests passed.
- `cargo test --workspace --release --locked --offline`: 275 passed,
  zero failed, one ignored (the opt-in live updater test). Passed both during
  the update work and after the final dependency set was installed.
- `npm outdated --json`: `{}` after updates.
- `npm ls --depth=0`: passed. Manifest and lockfile root dependency entries agree.
- npm install audit: zero reported vulnerabilities. npm blocked the esbuild
  postinstall script under its existing allowScripts policy; builds and tests
  passed without changing that policy.
- QCheck pre-audit: 201 existing findings. Final diff check: zero new findings,
  exit 0, complete changed-file scope. Full coverage remains limited by the
  checker's unsupported inline script in index.html (outside the change).
- `git diff --check`: passed.

The untracked `docs/research/FOLD-REVIEW-20261206.md` was left untracked and
unchanged. Its SHA-256 before and after is
`4b5645a7c2de97ce7e281563c6d3bebc23555d2ecd787a0bc2c813f9060bb2ca`.

Detailed stage logs and local tool/cache state are under the ignored
`target/update-review/` folder. QCheck's usual state directory is read-only in
this session, so its state was redirected there. The first redirected diff
included temporary npm-cache files and returned incomplete scope; moving those
generated files under ignored target resolved it, and the final diff passed.

## Owner check before publication

Open Snipt on Linux and Android. Check animations and gestures, icon appearance,
scrolling through a long message list, and native save/open dialogs. Automated
engine tests do not establish visual or device compatibility. Android packaging,
device execution, and the documented minimum Node 22 runtime were not tested.
The production build retains its existing large-chunk and future Vite native
config-loader warnings.

Shared-memory bootstrap was read, but shared-memory closeout and the global
prompt/context logs were not written because the owner restricted work to this
folder and those paths are read-only here: MEMORY_SYNC_FAILED. The shared Snipt
anchor is stale relative to the local project version; no authority or project
status was inferred from it.

## Final local verification — 2026-12-16

Re-ran the checks against the existing dependency changes before the local commit:

- `npm run lint`: passed (TypeScript check).
- `npm run build`: passed; existing config-loader and large-chunk warnings remain.
- `TZ=Asia/Kolkata ./node_modules/.bin/tsx --test src/engine/*.test.ts src/api/*.test.ts src/components/*.test.mjs plugins/tauri-plugin-telephony/android/tests/*.test.mjs`:
  all 144 tests passed, zero skipped or failed.
- `cargo test --workspace --release --locked --offline`: 275 passed, zero failed,
  one intentionally ignored live updater test.
- `bash scripts/test-install-linux.sh`: passed in temporary test homes.
- `npm outdated --json --cache target/update-review/npm-cache`: empty result,
  exit 0. `npm ls --depth=0`: passed.

Safe choice: retain the already prepared dependency set, with no additional
updates, installs, device changes or live updater execution. The final logs are
in ignored `target/update-review/final/`. The requested local commit contains
only package.json, package-lock.json and this review. No push or merge.

Final quality audit: 201 existing findings in the full pre-scan; the final
`qcheck diff HEAD` passed with zero new findings and complete changed-file
scope. Its existing unsupported index.html inline script remains outside this
change. `git diff --check` passed. The excluded research file still matches the
SHA-256 recorded above. Shared-memory and global logging writes remain excluded
by the folder-only restriction (MEMORY_SYNC_FAILED).
