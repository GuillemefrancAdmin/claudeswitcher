# Tasks

## 1. Scaffolding and Desktop behavior check

- [x] 1.1 Scaffold a Tauri v2 app (Rust backend in `src-tauri/`, vanilla TS + Vite frontend in `src/`) named "Claude Switcher" with the tray-icon feature enabled, and add a root `.gitignore`; verify `npm run tauri dev` opens an empty window and a tray icon appears
- [x] 1.2 Add Rust dependencies (`serde`, `serde_json` with `preserve_order`, `jsonc-parser` with CST, `keyring`, `windows-registry`, `sysinfo`, `reqwest` with rustls, `uuid`, `chrono`, `tempfile` for tests) and verify `cargo build` and `cargo test` succeed in `src-tauri/`
- [x] 1.3 Check Desktop mode switching by hand on this machine:
  - back up `%LOCALAPPDATA%\Claude-3p`
  - set `deploymentMode` to `1p` in `Claude-3p\claude_desktop_config.json`, restart Desktop, and confirm it shows claude.ai sign-in
  - set it back to `3p` and confirm the applied gateway entry is used
  - check whether a running Desktop rewrites the file
  - write the results in `docs/desktop-findings.md`

  Verify the doc records pass/fail for each step. If `1p` is not honored, stop and update the `claude-desktop-endpoint-config` spec before group 5.

## 2. Core infrastructure (paths, safe writes, backups, ledger)

- [x] 2.1 Implement path resolution for the targets: `%USERPROFILE%\.claude\settings.json`, the VS Code-family `User\settings.json` files, `%LOCALAPPDATA%\Claude-3p\{claude_desktop_config.json, configLibrary\}`, and `%APPDATA%\ClaudeSwitcher\`. Verify with unit tests that inject a fake root directory.
- [x] 2.2 Implement atomic write (temp file in same dir + `MoveFileEx` replace) and timestamped backup with prune-to-20; verify unit tests cover: backup created before write, original intact when write fails mid-way, and pruning keeps the newest 20
- [x] 2.3 Implement the ownership ledger (`state.json`), recording originals only on the first transition to switched. Secret originals go to Credential Manager behind a mockable secret-store trait. Verify unit tests cover: first-switch capture, a repeat switch that does not overwrite originals, and missing-ledger fallback.
- [x] 2.4 Implement the `Target` adapter trait (`detect`/`apply`/`restore` returning `Status`/`Outcome`) and an orchestrator that runs enabled targets sequentially without aborting on failure; verify a unit test with one failing fake adapter still runs the others and returns per-target outcomes
- [x] 2.5 Implement a redacting logger that masks the configured secret; verify a unit test that logs a message containing the key and asserts the output has it masked

## 3. Endpoint profile

- [x] 3.1 Implement profile model and validation (absolute http/https only, strip trailing `/` and `/v1`, non-local `http` warning, auth scheme default `bearer`, optional Claude Code model mappings and Desktop model list); verify unit tests for each scenario in `specs/endpoint-profile/spec.md`
- [x] 3.2 Persist non-secret profile fields in `%APPDATA%\ClaudeSwitcher\settings.json` and the key in Credential Manager (`ClaudeSwitcher/endpoint`); verify a test that the settings file never contains the key and that save → load round-trips
- [x] 3.3 Implement connection test `GET {base}/v1/models` with 10 s timeout and auth header per scheme, mapping 200/401-403/connect-error/timeout to result kinds; verify tests against a local mock HTTP server for each outcome

## 4. Claude Code CLI and VS Code extension adapters

- [x] 4.1 Implement the `ClaudeCodeSettings` adapter:
  - apply sets `env.ANTHROPIC_BASE_URL` plus `ANTHROPIC_AUTH_TOKEN` (or `ANTHROPIC_API_KEY` for `x-api-key`) and the optional `ANTHROPIC_DEFAULT_*_MODEL` / `ANTHROPIC_MODEL` values
  - restore puts back the ledger originals and removes an empty `env`
  - detect reports Anthropic / Custom / Other

  Verify fixture-based tests: settings with unrelated keys left untouched, a missing file gets created, a pre-existing user value is put back, and invalid JSON is reported as Failed with the file unchanged.
- [x] 4.2 Add Windows env-var conflict detection (HKCU `Environment`, HKLM `Session Manager\Environment`) for `ANTHROPIC_BASE_URL`/`ANTHROPIC_AUTH_TOKEN`/`ANTHROPIC_API_KEY` as a status warning; verify with a test using an injectable env-var source
- [x] 4.3 Implement the `VsCodeFamily` adapter, with discovery of Code / Code - Insiders / Cursor / Windsurf / VSCodium. It does a JSONC CST edit of `claudeCode.disableLoginPrompt` only, and restore puts back the original value or removes the key. Verify fixture tests: comments and trailing commas preserved byte-for-byte outside the edited property, a missing editor reported as Not installed, and invalid JSONC left unchanged.
- [x] 4.4 Document the Claude Code/VS Code behavior (which keys are written, reload requirement, env-var warning) in `docs/targets.md`; verify the documented key names match the adapter constants

## 5. Claude Desktop adapter

- [x] 5.1 Implement policy detection (any value under `HKLM` or `HKCU` `SOFTWARE\Policies\Claude`) behind an injectable registry reader; verify tests that a present policy makes apply and restore return Skipped("Managed by policy") without touching files
- [x] 5.2 Implement Desktop apply. It upserts `configLibrary\<switcherId>.json` named `Claude Switcher` (gateway, static credential, base URL, key, auth scheme, optional `inferenceModels`), upserts `_meta.json` entries and `appliedId`, and sets `deploymentMode: "3p"`, preserving unknown fields. Verify fixture tests based on the observed real layout: other entries are unchanged, a repeat apply creates no duplicate, and an unrecognized shape returns Failed.
- [x] 5.3 Implement Desktop restore (set `deploymentMode: "1p"`, reinstate the original `appliedId` from the ledger, keep the switcher entry) and detect (Anthropic default / Custom / Other third-party config / Not set / Not installed); verify fixture tests for each status and that the `claudeLiteLmm`-style original is reinstated
- [x] 5.4 Implement Desktop process detection and confirmed restart (`WM_CLOSE` → 10 s wait → terminate → relaunch from the recorded exe path or MSIX AUMID); verify by hand that Desktop restarts only after confirmation and a declined prompt leaves it running, and record the result in `docs/desktop-findings.md`
- [x] 5.5 Document the Desktop behavior (files written, policy rule, restart flow, plaintext-key note) in `docs/targets.md`; verify it matches the 1.3 findings

## 6. UI, tray and app shell

- [x] 6.1 Expose Tauri commands: `get_status`, `save_profile`, `test_connection`, `switch_to_custom`, `restore_default`, `set_targets`, `open_backups`, `restart_desktop`. Verify a Rust test calls each command handler with fake adapters.
- [x] 6.2 Build the main window. It has a profile form (URL, masked key with reveal, auth scheme, model mappings, Test button) and per-target rows with an enable toggle, a status, the endpoint, and warnings. It has two primary buttons, with "Use custom endpoint" disabled until a valid profile exists, and a result summary with follow-up guidance. Verify by running the app and walking through every scenario in `specs/switcher-app/spec.md`.
- [x] 6.3 Implement the tray. Its menu has Use custom endpoint / Restore Anthropic default / Open / Quit, and the icon and tooltip show Anthropic, Custom or Mixed. Closing the window keeps the app in the tray, and there is an optional start-with-Windows setting (HKCU Run key). Verify by hand that the tray actions switch and restore, and that the icon changes.
- [x] 6.4 Confirm no elevation: the app manifest uses `asInvoker`; verify by launching as a standard user and completing switch and restore with no UAC prompt
- [x] 6.5 Write `README.md` covering install, first-run setup with a LiteLLM example URL, what each button changes, backups location, and how to recover manually from a backup; verify the steps by following them on a clean profile

## 7. End-to-end verification

- [ ] 7.1 On this machine, with backups taken, run switch → check Claude Code (`claude` then `/status` shows the gateway base URL), VS Code (reload window, the extension chats via the gateway with no login prompt) and Desktop (after restart it uses the gateway models) → run restore → check all three are back on Anthropic and that `git diff`-style comparison of each file against its pre-test backup shows only the expected owned keys differ (none after restore). Record the results in `docs/desktop-findings.md`.
- [ ] 7.2 Build the release installer (`npm run tauri build`, NSIS/MSI) and verify it installs per-user, launches, and uninstalls cleanly without touching client configs
