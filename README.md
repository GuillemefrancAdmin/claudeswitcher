# Claude Switcher

A small Windows tray app that points **Claude Code** (CLI), the **Claude Code VS Code extension** and **Claude Desktop** at your own inference endpoint, such as a LiteLLM proxy. One click switches all three. A second click puts them back on Anthropic's default.

- **Use custom endpoint**: all enabled clients use your gateway.
- **Restore Anthropic default**: every setting goes back to what it was before you switched.

It runs with normal user rights (no administrator prompt) and only edits the settings listed in [docs/targets.md](docs/targets.md).

## Install

1. Download and run the installer (`Claude Switcher_<version>_x64-setup.exe`). It installs for your Windows account only.
2. Start **Claude Switcher** from the Start menu. A window opens and an icon appears in the notification area. The icon's colour shows the current state:
   - orange: Anthropic default
   - green: custom endpoint
   - amber: mixed

Closing or minimizing the window keeps the app in the tray. Use **Quit** in the tray menu to exit.

## First-run setup

Under **Custom endpoint**, fill in:

1. **Base URL**: your gateway's address, for example `http://localhost:4000` for LiteLLM running locally. A trailing `/v1` is removed automatically.
2. **API key or token**: for LiteLLM, a virtual key (`sk-...`).
3. **Auth header**: leave it on *Authorization: Bearer* unless your gateway expects `x-api-key`.
4. Optionally, open **Model mappings**:
   - *Claude Code*: the gateway model name to use for Opus, Sonnet, Haiku, or as the default.
   - *Claude Desktop*: models to show in Desktop's picker, each with the Claude model it behaves as. Leave this empty and Desktop asks the gateway for its model list.

Click **Test connection**. It calls `GET <base>/v1/models` and reports how many models came back, or whether the key was rejected or the gateway couldn't be reached. Then click **Save**. **Use custom endpoint** becomes available once a URL and key are saved.

The key is stored in Windows Credential Manager under `ClaudeSwitcher/endpoint`. Note that the clients themselves read the key from their own config files, so it is also written there in plain text.

## What each button changes

The full list, with exact keys, is in [docs/targets.md](docs/targets.md).

| Client | Use custom endpoint | Restore Anthropic default |
|---|---|---|
| Claude Code CLI + VS Code extension | Sets `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` and any model mappings in the `env` block of `%USERPROFILE%\.claude\settings.json` | Puts back exactly what was there before (if the switcher created the file, an empty `{}` is left) |
| VS Code extension (and Insiders, Cursor, Windsurf, VSCodium if installed) | Sets `claudeCode.disableLoginPrompt: true` in the editor's user settings; comments are kept | Puts back the previous value |
| Claude Desktop | Adds and applies a **Claude Switcher** gateway entry in `%LOCALAPPDATA%\Claude-3p\configLibrary` and sets `deploymentMode: 3p` | Sets `deploymentMode: 1p` (claude.ai sign-in) and re-applies the entry you had before |

Use the checkboxes under **Clients** to leave a client out. If Claude Desktop is controlled by your organization's policy (`HKLM` or `HKCU\SOFTWARE\Policies\Claude`), the app shows it as *Managed by policy* and never touches it.

**After switching:**
- **Claude Code CLI:** start a new session. Sessions that are already running keep their endpoint.
- **VS Code:** run **Developer: Reload Window**.
- **Claude Desktop:** it must restart. The app asks *Restart Claude Desktop now?* and restarts it only if you confirm.

The first time you switch Desktop, third-party mode must already have been opened once in Desktop. To do that, choose **Help → Troubleshooting → Enable Developer Mode**, then **Developer → Configure Third-Party Inference**.

## Backups and manual recovery

Before every change, the app copies the file it is about to edit to `%APPDATA%\ClaudeSwitcher\backups\<client>\<file>.<date-time>.bak`. It keeps the 20 most recent copies per file. **Open backup folder** at the bottom of the window opens this folder.

To undo a change by hand:

1. Quit the client concerned. For Claude Desktop, quit it from its tray icon.
2. In the backup folder, open the client's subfolder and find the newest `.bak` file from before the change.
3. Copy it over the original file, removing the `.<date-time>.bak` suffix. The original locations are:
   - `claude-code\settings.json...` goes to `%USERPROFILE%\.claude\settings.json`
   - `vscode_Code\settings.json...` goes to `%APPDATA%\Code\User\settings.json` (likewise `vscode_Cursor` to `%APPDATA%\Cursor\User\settings.json`, and so on for other editors)
   - `claude-desktop\claude_desktop_config.json...` goes to `%LOCALAPPDATA%\Claude-3p\claude_desktop_config.json`
   - `claude-desktop\_meta.json...` goes to `%LOCALAPPDATA%\Claude-3p\configLibrary\_meta.json`
   - `claude-desktop\<id>.json...` goes to `%LOCALAPPDATA%\Claude-3p\configLibrary\<id>.json` (the Claude Switcher entry)
4. Start the client again.

The app's own state is in `%APPDATA%\ClaudeSwitcher\`:
- `settings.json`: the profile, without the key.
- `state.json`: the values that existed before you switched.
- `claude-switcher.log`: the log. Keys are masked in it.

If you delete `state.json`, **Restore Anthropic default** still works. It removes the switcher's keys instead of putting back earlier values.

## Start with Windows

Tick **Start with Windows** to start the app hidden in the tray when you sign in. This adds a `ClaudeSwitcher` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Untick it to remove the value.

## Building from source

Requirements:
- Node.js 20+
- Rust (stable, MSVC toolchain)
- Visual Studio Build Tools with the C++ workload
- WebView2 (included with Windows 11)

```powershell
npm install
npm run tauri dev      # run in development
npm run tauri build    # installers in src-tauri\target\release\bundle\{nsis,msi}
cd src-tauri; cargo test
```

To try the app without touching your real configuration, set `CLAUDE_SWITCHER_ROOT` to an empty folder before `npm run tauri dev`. In this sandbox mode:
- All paths resolve inside that folder, laid out like a Windows profile (`UserProfile\`, `AppData\Roaming\`, `AppData\Local\`).
- The key is kept in memory only.
- Claude Desktop is never restarted.

Windows only.
