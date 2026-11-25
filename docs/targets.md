# What Claude Switcher changes

Claude Switcher edits only the keys listed here. It never touches anything else in these files. Before any write it saves a timestamped backup in `%APPDATA%\ClaudeSwitcher\backups\<target>\` and keeps the 20 most recent backups per file. Each write replaces the whole file at once (written to a temp file, then renamed over the original).

The first time a key is changed, the value it had before is recorded in `%APPDATA%\ClaudeSwitcher\state.json`, including the fact that it was absent. **Restore Anthropic default** writes those recorded values back. If a recorded original was a credential, it is stored in Windows Credential Manager (`ClaudeSwitcher/ledger/...`), not in `state.json`.

## Claude Code (CLI and VS Code extension)

Target id: `claude-code`. File: `%USERPROFILE%\.claude\settings.json`, the user settings shared by the `claude` CLI and the VS Code extension.

**Use custom endpoint** writes these keys inside the `env` object. The file and the `env` object are created if they don't exist.

| Key | Value |
|---|---|
| `ANTHROPIC_BASE_URL` | Profile base URL, without a trailing `/v1` |
| `ANTHROPIC_AUTH_TOKEN` | Profile API key, when the auth scheme is `bearer` (the default) |
| `ANTHROPIC_API_KEY` | Profile API key, when the auth scheme is `x-api-key` |
| `ANTHROPIC_DEFAULT_OPUS_MODEL` | Opus mapping, only if set |
| `ANTHROPIC_DEFAULT_SONNET_MODEL` | Sonnet mapping, only if set |
| `ANTHROPIC_DEFAULT_HAIKU_MODEL` | Haiku mapping, only if set |
| `ANTHROPIC_MODEL` | Default model, only if set |

Only one of the two credential variables is used. The other one is removed while switched and its old value is recorded. This means an Anthropic API key you had configured is never sent to the gateway. Restore puts it back.

**Restore Anthropic default** returns every key above to its recorded original value. If the `env` object ends up empty, it is removed. If there is no record (for example, the switcher was never used, or `state.json` was deleted), restore removes all of the keys above.

**Status:**
- `Anthropic default` when `env.ANTHROPIC_BASE_URL` is not set.
- `Custom endpoint` when it equals the profile URL.
- `Other endpoint` when it is set to anything else.

**Warning:** if `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY` is set as a Windows user environment variable (`HKCU\Environment`) or system environment variable, the status shows a warning naming the variable. The switcher never changes these variables, because other tools may rely on them.

**To make the change take effect:** start a new Claude Code session. Sessions that are already running keep the endpoint they started with.

## VS Code extension login prompt

Target id: `vscode:<folder>`. One target exists for each editor folder found under `%APPDATA%`: `Code`, `Code - Insiders`, `Cursor`, `Windsurf` and `VSCodium`. File: `%APPDATA%\<folder>\User\settings.json`.

**Use custom endpoint** sets `claudeCode.disableLoginPrompt` to `true`, so the extension doesn't ask for an Anthropic sign-in. The file is JSONC: it is edited in place, and comments, trailing commas and formatting are kept. If the editor folder doesn't exist, the target is reported as `Not installed` and skipped.

**Restore Anthropic default** puts back the value the setting had before the first switch, or removes it if it wasn't there. If the switcher never changed the setting (there's no record of it), the value is yours and restore leaves it alone. A `true` you set yourself shows as `Anthropic default`, with a note that the login prompt is disabled by your own setting.

**To make the change take effect:** reload the editor's windows with **Developer: Reload Window**.

## Claude Desktop

Target id: `claude-desktop`. Folder: `%LOCALAPPDATA%\Claude-3p\`, Desktop's third-party data root. The behavior below was verified on Desktop 6.28899.6; see [desktop-findings.md](desktop-findings.md).

**Use custom endpoint** makes three changes:

1. Creates or updates a library entry named `Claude Switcher` at `configLibrary\<id>.json`. The id is generated once and kept in `state.json`. The entry contains:
   - `inferenceProvider`: `gateway`
   - `inferenceCredentialKind`: `static`
   - `inferenceGatewayBaseUrl`
   - `inferenceGatewayApiKey`
   - `inferenceGatewayAuthScheme`
   - `inferenceModels`, only if Desktop models are set in the profile; otherwise Desktop asks the gateway for `/v1/models`

   Fields the switcher doesn't know about are kept. Repeated switches update the same entry and never create a duplicate.
2. Adds the entry to `configLibrary\_meta.json` `entries` and sets `appliedId` to it. The previously applied id is recorded.
3. Sets `deploymentMode` to `3p` in `claude_desktop_config.json`. All other keys in that file (preferences and so on) are kept.

**Restore Anthropic default:**
- Sets `deploymentMode` to `1p`, so Desktop starts with the normal claude.ai sign-in. The existing first-party sign-in is reused.
- Sets `appliedId` back to the entry that was applied before the first switch (for example, your own `claudeLiteLmm`).
- Leaves the `Claude Switcher` entry in the library, so switching again reuses it. Other library entries are never modified.

**Administrator policy:** if any value exists directly under `HKLM\SOFTWARE\Policies\Claude` or `HKCU\SOFTWARE\Policies\Claude`, Desktop is reported as `Managed by policy` and none of its files are touched. The switcher never writes registry policy.

**Secure URLs only:** Desktop accepts only `https://` gateway URLs, or plain `http://` on `localhost`, `127.0.0.1` or `::1`. Any other `http://` URL makes Desktop start in a degraded state with no models (`must use https (or http on loopback)`). For such a profile the switcher skips Desktop and explains why. Claude Code and VS Code are still switched.

**Not set up:** if Desktop is installed but `Claude-3p` doesn't exist yet (third-party mode has never been opened), apply is skipped with instructions. In that case enable Developer Mode, open **Developer → Configure Third-Party Inference** once, then switch again.

**Status:**
- `Anthropic default` when the mode is `1p`.
- `Custom endpoint` when the mode is `3p` with the switcher's entry applied and pointing at the profile URL.
- `Other third-party config` when another entry is applied.
- `Not set (chooser)` when the mode is unset or `any`.
- `Not installed` or `Managed by policy` when those apply.

**Restart:** Desktop reads `deploymentMode` only at launch, and a running third-party Desktop rewrites its config file. After a change the switcher asks **Restart Claude Desktop now?** and only acts on confirmation. The restart works like this:

1. Close Desktop's windows, waiting up to 10 s.
2. Stop the remaining Desktop processes. Only `...\WindowsApps\Claude_*\app\Claude.exe` and `...\AnthropicClaude\...` are matched, never the VS Code extension's `claude.exe`.
3. Write the change again.
4. Relaunch Desktop through its package id (for example `Claude_pzs8sxrjxfjjc!Claude`).

If you decline, the change stays written, but a running Desktop may overwrite it until you restart Desktop.

**API key in plain text:** Desktop reads `inferenceGatewayApiKey` from its library entry, so the key is stored there in plain text, as it is in Claude Code's `settings.json`. The switcher's own copy is in Windows Credential Manager (`ClaudeSwitcher/endpoint`). Backups of these files can also contain the key, and they are pruned to the 20 most recent.

## Files that can't be read

If a target file isn't valid JSON or JSONC, it is never written. That target reports the parse error, and the other targets are still switched.
