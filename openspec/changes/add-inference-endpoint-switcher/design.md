# Design

## Context

Greenfield repository: only OpenSpec scaffolding exists today. See proposal.md (Why) for the motivation and the specs for the requirements.

The following was observed on the target machine (Windows 11, current Claude clients), and the plan is grounded in it:

- **Claude Code CLI**: `%USERPROFILE%\.claude\settings.json` is plain JSON. It has no `env` block today; its other keys are `theme`, `enableWorkflows`, `modelSettings` and similar. The Claude Code LLM-gateway docs use `env.ANTHROPIC_BASE_URL` plus `env.ANTHROPIC_AUTH_TOKEN` in this file, and LiteLLM's Claude Code guide uses the same variables.
- **VS Code extension**: the extension shares `~/.claude/settings.json` with the CLI. It also exposes `claudeCode.disableLoginPrompt` ("Skip authentication prompts (for third-party provider setups)") and `claudeCode.environmentVariables` in VS Code's user `settings.json`. That file is JSONC: it can contain comments and trailing commas.
- **Claude Desktop** has two data roots:
  - `%APPDATA%\Claude\` is the first-party root. Its `claude_desktop_config.json` is empty here.
  - `%LOCALAPPDATA%\Claude-3p\` is the third-party root. Its `claude_desktop_config.json` contains `"deploymentMode": "3p"` plus app preferences. `configLibrary\` holds `<uuid>.json` entries and a `_meta.json` of the form `{ "appliedId": "<uuid>", "entries": [{ "id", "name" }] }`.
  - A gateway entry has these keys: `inferenceProvider: "gateway"`, `inferenceCredentialKind: "static"`, `inferenceGatewayBaseUrl`, `inferenceGatewayApiKey`, `inferenceModels: [{ name, behavesAs }]`, and optionally `inferenceGatewayAuthScheme`.
  - Per Anthropic's docs, `deploymentMode` accepts `any` (the default, which shows the chooser), `3p` and `1p`. `1p` forces claude.ai sign-in and ignores provider keys. Policy precedence is HKLM over HKCU over the local `configLibrary`.
- The user already has a hand-made library entry, `claudeLiteLmm`, pointing at a LiteLLM gateway. The switcher must coexist with entries like this.

## Goals / Non-Goals

**Goals:**
- Reversible and minimal edits. The switcher owns a fixed set of keys and touches nothing else, and restore returns every key it owns to its pre-switcher value.
- No elevation, no services, no background daemons beyond the tray process.
- Each target is independent: a failure in one never blocks or corrupts another.

**Non-Goals:**
- Writing registry policy (HKLM/HKCU `Policies\Claude`). That belongs to administrators; the switcher only reads it.
- Using `claudeCode.environmentVariables` in VS Code. The shared `settings.json` `env` covers both the CLI and the extension, and setting both would create two sources of truth.
- Project-level `.claude/settings*.json`, `apiKeyHelper` scripts, OIDC/SSO gateway auth.

## Decisions

### D1. Tauri v2 (Rust backend + small HTML/TS frontend)
- **Chosen**: Tauri v2 with its tray-icon plugin. It produces a small binary (about 10 MB), uses the native WebView2 that Windows 11 already has, and puts file and registry work in Rust, which is safe and testable.
- **Alternatives considered**:
  - Electron: about 150 MB, which is too heavy for a toggle.
  - .NET WinForms: a viable Windows-only option, but the UI is dated and it adds a runtime dependency.
  - PowerShell + WinForms: fragile JSONC handling and hard to test.

### D2. Target adapters behind one trait
Each client is an adapter with `detect() -> Status`, `apply(profile) -> Outcome` and `restore() -> Outcome`. The adapters are `ClaudeCodeSettings`, `VsCodeFamily` (one instance per detected editor) and `ClaudeDesktop`. The orchestrator runs the enabled adapters sequentially, collects one `Outcome` per adapter (Changed / AlreadyInState / Skipped(reason) / Failed(reason)) and never aborts early. This maps directly onto the per-target status, selection and summary requirements.

### D3. Ownership ledger for exact restore
`%APPDATA%\ClaudeSwitcher\state.json` records, per target and per owned key, the value that existed before the switcher first wrote it, including "absent".
- Restore writes those originals back instead of blindly deleting keys. This satisfies "Pre-existing user value preserved" and "Previously applied entry is reinstated".
- The ledger is captured only on the transition from "not switched" to "switched". Repeated switches don't overwrite the originals.
- Secret originals, such as a pre-existing `ANTHROPIC_AUTH_TOKEN` or an `inferenceGatewayApiKey`, are stored in Credential Manager, never in `state.json`.
- If the ledger is missing (for example after a reinstall), restore falls back to removing the owned keys and setting `deploymentMode: 1p`.

### D4. Format-preserving edits
- `~/.claude/settings.json` and the Desktop JSON files are plain JSON. They are read with `serde_json` using `preserve_order`, so key order survives, and written pretty-printed with 2-space indentation, matching what Claude writes.
- VS Code-family `settings.json` is JSONC. It is edited with `jsonc-parser`'s CST API, so comments, trailing commas and formatting survive. Only the `claudeCode.disableLoginPrompt` property node is inserted, changed or removed.
- A file that fails to parse is never written. The adapter returns Failed("could not parse …").

### D5. Atomic write + backup
For every write: copy the current file to `%APPDATA%\ClaudeSwitcher\backups\<target>\<file>.<yyyyMMdd-HHmmss>.bak`, write the new content to `<file>.tmp` in the same directory, then rename it over the original with `MoveFileEx` and `MOVEFILE_REPLACE_EXISTING`. Backups are pruned to the newest 20 per file. Backups can contain secrets, because the target files do, so the backup folder inherits the user-profile ACL. That is the same exposure as the originals.

### D6. Claude Desktop switching mechanics
- **Apply**:
  1. Upsert `configLibrary\<switcherId>.json`. The `switcherId` is a UUID generated once and kept in `state.json`; the entry is named `Claude Switcher`.
  2. Upsert the matching item in `_meta.json` `entries` and set `appliedId` to `switcherId`.
  3. Set `deploymentMode: "3p"` in `%LOCALAPPDATA%\Claude-3p\claude_desktop_config.json`, preserving all its other keys.
- **Restore**:
  1. Set `deploymentMode: "1p"`.
  2. Set `appliedId` back to the ledger's original value, or leave it if there is none.
  3. Keep the switcher's entry file, so re-applying is idempotent and visible in Desktop's own config UI.
- **Policy guard**: before any Desktop action, enumerate the values under `HKLM\SOFTWARE\Policies\Claude` and `HKCU\SOFTWARE\Policies\Claude` with `windows-registry`. If either contains any value, the result is Skipped("Managed by policy").
- **Restart**: detect running `claude.exe` processes whose image path is in a Claude install with `sysinfo`, and record the executable path. Match on the path, never the bare process name: the VS Code extension also runs a `claude.exe`. If the user confirms, send `WM_CLOSE` to the top-level windows, wait up to 10 s, then terminate the remaining processes. Then re-run the last Desktop apply or restore, because a running 3p Desktop rewrites its config (see `docs/desktop-findings.md`), and relaunch. MSIX/Store installs are relaunched through their AppUserModelID with `explorer shell:AppsFolder\<AUMID>`; other installs from the recorded path.

### D7. VS Code family discovery
Probe `%APPDATA%\{Code, Code - Insiders, Cursor, Windsurf, VSCodium}\User\`. Each directory that exists becomes one `VsCodeFamily` target, shown grouped under "VS Code extension" with sub-rows per editor. If a directory exists but `settings.json` does not, create the file with only the managed key.

### D8. Secrets and connection test
- The profile's key is stored with the `keyring` crate (Windows Credential Manager, target `ClaudeSwitcher/endpoint`).
- `reqwest` with rustls calls `GET {base}/v1/models` with a 10 s timeout. It sends `Authorization: Bearer <key>` or `x-api-key: <key>` according to the auth scheme, plus `anthropic-version: 2023-06-01`.
- Logs go through a redacting formatter that masks any configured secret.

### D9. Status derivation
Status is always re-derived from the files on disk. The ledger is never trusted for status, so external edits are reflected. The overall tray state is:
- **Custom** when every enabled, installed, non-policy target is Custom.
- **Anthropic** when every such target is Anthropic default.
- **Mixed** otherwise.

## Risks / Trade-offs

- **[Desktop may not honor `deploymentMode` from the local `Claude-3p\claude_desktop_config.json`]** It was observed there as `3p`, but the docs describe it mainly as a managed or policy key. → Mitigation: task 1.3 verifies the exact behavior on the real machine before the Desktop adapter is built. If the local file does not control the mode, update the `claude-desktop-endpoint-config` spec (via openspec-update-change) before implementing. Do not silently write HKCU policy.
- **[Undocumented Desktop file formats (`_meta.json`, library entries) can change between Desktop versions]** → Mitigation: unknown fields are preserved verbatim. The adapter checks for the expected shape and returns Failed("unrecognized Desktop config format") rather than guessing. The Desktop version from `config.json` `updaterLastSeenVersion` is shown in diagnostics.
- **[Desktop rewrites its own config while running and may clobber our edit]** → Mitigation: recommend or perform a restart, and re-detect status after relaunch.
- **[API key in plaintext in target config files]** This is inherent to how the clients read credentials. → Mitigation: document it in the UI. The switcher never adds copies beyond the targets and its backups, and backups are pruned.
- **[Windows env vars `ANTHROPIC_*` silently conflict]** → Mitigation: the Claude Code adapter's detect step reads HKCU `Environment` and HKLM `...\Session Manager\Environment` and surfaces a warning. It never modifies them.
- **[VS Code extension needs a window reload; existing CLI sessions keep their old endpoint]** → Mitigation: explicit follow-up guidance in the result summary.

## Migration Plan

- First run: nothing is modified until the user clicks an action. The initial status is shown from disk.
- If the user already has a hand-made Desktop entry, such as `claudeLiteLmm`, it is left alone. The first switch records it as the original `appliedId`, so restore reinstates it.
- Rollback: every write has a backup. Choosing "Restore Anthropic default" followed by uninstalling the app leaves the clients in first-party mode. Uninstall leaves `%APPDATA%\ClaudeSwitcher` in place unless the user deletes it.

## Open Questions

- Whether Desktop's `1p` mode needs a fresh claude.ai sign-in after a period in `3p`. This only affects the wording of the post-restore hint.
- Exact AUMID of the Claude Desktop MSIX package for relaunch. It will be discovered at runtime with `Get-AppxPackage`, and the fallback is asking the user to start Desktop manually.
