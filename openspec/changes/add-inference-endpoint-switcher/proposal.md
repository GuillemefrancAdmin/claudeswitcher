# Proposal

## Why

Pointing Claude Code (CLI), the Claude Code VS Code extension, and Claude Desktop at a self-hosted inference gateway such as LiteLLM means hand-editing three or four different config files: JSON, JSONC, and Desktop's third-party config library. Going back to Anthropic's default endpoint is just as error-prone. Users need one place that switches all three clients to a custom endpoint, and back to Anthropic, with one click, without corrupting their other settings.

## What Changes

- New Windows tray/desktop app ("Claude Switcher") with two primary actions: **Use custom endpoint** and **Restore Anthropic default**.
- Stores a single custom endpoint profile: a base URL, an API key or token, and optional model mappings. The secret is kept in the Windows Credential Manager.
- Configures Claude Code CLI and the VS Code extension through the shared `env` block in `%USERPROFILE%\.claude\settings.json` (`ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, optional model variables). In the VS Code user settings it also sets `claudeCode.disableLoginPrompt`.
- Configures Claude Desktop by writing and applying a gateway entry in `%LOCALAPPDATA%\Claude-3p\configLibrary` and setting `deploymentMode` to `3p`. Restore sets Desktop back to first-party (`1p`) sign-in.
- Restore removes only the keys the app added and leaves every unrelated setting unchanged. A timestamped backup is taken before every write.
- Shows the current state of each client: Anthropic default, custom endpoint, mixed/unknown, or managed by policy. It warns when a client must be restarted or reloaded for the change to take effect.
- Detects Claude Desktop registry policy (`HKLM`/`HKCU\SOFTWARE\Policies\Claude`). When a policy is present, the app reports Desktop as policy-managed and does not modify it.
- Out of scope: macOS and Linux, multiple named profiles, managing the LiteLLM server itself, and per-project `.claude/settings.json` files.

## Capabilities

### New Capabilities
- `endpoint-profile`: Storing, validating and testing the single custom inference endpoint (URL, secret, optional model mappings).
- `claude-code-endpoint-config`: Applying and reverting the endpoint for Claude Code CLI and the VS Code extension (user `settings.json` env block and VS Code user settings).
- `claude-desktop-endpoint-config`: Applying and reverting the endpoint for Claude Desktop (third-party config library, deployment mode, policy detection).
- `switcher-app`: The tray/desktop UI: one-click switch and restore, per-client status, backups and restart guidance.

### Modified Capabilities
<!-- None: no existing specs in this project. -->

## Impact

- New greenfield codebase in this repository: a Tauri v2 app with a Rust backend and a small web frontend, Windows-only.
- Writes to user-owned files: `%USERPROFILE%\.claude\settings.json`, `%APPDATA%\Code\User\settings.json` (plus Insiders/Cursor variants if present), and `%LOCALAPPDATA%\Claude-3p\configLibrary\*.json` and `claude_desktop_config.json`. It reads but never writes the `HKLM`/`HKCU\SOFTWARE\Policies\Claude` registry keys.
- The API key necessarily ends up in plaintext inside the target clients' config files, because those clients require it there. The app's own copy is stored in Windows Credential Manager.
- Dependencies: Tauri v2, `serde_json`, a JSONC-preserving editor crate, the `keyring` crate, `windows-registry`, and `reqwest` for the connection test.
