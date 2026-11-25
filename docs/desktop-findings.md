# Claude Desktop: verified behavior

These checks were run by hand on 2026-11-24 on Windows 11 with Claude Desktop **6.28899.6**, installed as the MSIX package `Claude_pzs8sxrjxfjjc`. They confirm how Claude Switcher can move Desktop between Anthropic sign-in and a third-party gateway.

## Data roots on this machine

| Mode | Data root |
|---|---|
| First-party (claude.ai sign-in) | `%LOCALAPPDATA%\Claude-Data\claude_pzs8sxrjxfjjc\` (MSIX) |
| Third-party (gateway) | `%LOCALAPPDATA%\Claude-3p\` |
| Logs (1p) | `%LOCALAPPDATA%\Claude\logs\main.log` |
| Logs (3p) | `%LOCALAPPDATA%\Claude-3p\logs\main.log` |

`%APPDATA%\Claude\claude_desktop_config.json` exists but is empty, and `%LOCALAPPDATA%\Packages\Claude_pzs8sxrjxfjjc` holds no config. The MSIX file system isn't virtualized (the 3p log says so).

The mode is chosen at launch from `deploymentMode` in `%LOCALAPPDATA%\Claude-3p\claude_desktop_config.json`. Desktop's own UI writes that key too; its log line reads `[custom-3p] deploymentMode written { mode: '3p' }`, followed by a relaunch.

## Task 1.3: mode switch through the local file

Backup taken first: `%APPDATA%\ClaudeSwitcher\backups\manual-task-1.3-20261124-190734\`.

| Step | Result |
|---|---|
| Quit Desktop, set `"deploymentMode": "1p"` in `Claude-3p\claude_desktop_config.json`, launch | **PASS.** Desktop booted in first-party mode: the 1p log shows `Loaded https://claude.ai` and `using cached token`, and the window showed the signed-in account (Pro plan, Opus 5.5). The 3p log got no new lines. |
| Does 1p need a fresh claude.ai sign-in after time in 3p? | **No.** The existing first-party OAuth token cache was reused. |
| Running 1p Desktop rewrites `Claude-3p\claude_desktop_config.json`? | **No.** The file's modified time stayed at the time of the manual edit while 1p Desktop ran. |
| Quit Desktop, set `"deploymentMode": "3p"`, launch | **PASS.** The 3p log shows `3P mode active { provider: 'gateway' }` and loads the model list from the applied `configLibrary` entry (`claudeLiteLmm`, 2 models). |
| Running 3p Desktop rewrites `Claude-3p\claude_desktop_config.json`? | **Yes, at startup.** The file was rewritten 1 s after launch with JSON identical to what it read. `configLibrary\_meta.json` and the entry files were not touched. |
| End state | The config is JSON-identical to the backup, and `_meta.json` plus the entry files are byte-identical. Desktop is back in 3p on the user's own entry. |

**Conclusion:** `1p` in the local file is honored, so the `claude-desktop-endpoint-config` spec stands as written.

## What this means for implementation

- **Write Desktop config while Desktop is stopped.** A running 3p Desktop keeps the config in memory and rewrites the file. An edit made while it runs may be overwritten when it next saves (at quit or the next launch). The restart flow is therefore: stop Desktop, apply or restore again (idempotent), then relaunch. If the user declines the restart, the change is written anyway, with a warning that Desktop may overwrite it until it is restarted.
- **Identify Desktop processes by image path, not by name.** The VS Code extension also runs a `claude.exe` (`...\.vscode\extensions\anthropic.claude-code-*\...\claude.exe`). Desktop is `...\WindowsApps\Claude_*\app\Claude.exe` (MSIX) or `%LOCALAPPDATA%\AnthropicClaude\...` (Squirrel).
- **Quitting needs force.** `taskkill /T` without `/F` is refused by some Desktop child processes. When minimized to the tray, Desktop has no top-level window to receive `WM_CLOSE`. Graceful `WM_CLOSE` is tried first, then force after a timeout.
- **Relaunch with the AUMID** `Claude_pzs8sxrjxfjjc!Claude`, via `explorer.exe shell:AppsFolder\<AUMID>`. The AUMID comes from `Get-AppxPackage`: package family name + `!Claude`.

## Gateway URL must be https (or loopback http)

On 2026-11-24 the installed switcher applied a profile with `http://localaitools:4000`. Desktop rejected it at launch:

> `Invalid custom3p managed config: inferenceGatewayBaseUrl (set but invalid: ... must use https (or http on loopback))`

Desktop then ran as `3P mode active (degraded — no valid credentials)` with an empty model picker. Since then the switcher refuses to write such a URL to Desktop and skips the target with an explanation.

## Task 5.4: confirmed restart

Run by the user from the installed app (release build), 2026-11-24. The switcher log shows:

| Time | Action | Result |
|---|---|---|
| 19:51:16 | Restore → Desktop `Changed` while running | Warning "may overwrite this change until it is restarted"; the restart prompt was offered |
| 19:51:19 | User confirmed **Restart Claude Desktop** | `restarting Claude Desktop via Aumid("Claude_pzs8sxrjxfjjc!Claude")`. Desktop stopped, the restore was written again (`AlreadyInState`, meaning Desktop had not overwritten it) and Desktop relaunched |
| 19:53:14 | Apply → Desktop `Changed` | Restart prompt offered |
| 19:53:16 | User confirmed restart | Stopped, written again, relaunched. A new Desktop process started at 19:53:27 and booted in 3p with the switcher's entry applied |

The restart happens only on confirmation. The VS Code extension's `claude.exe`, which runs this session, was not touched.

## Task 7.1: end-to-end

_Pending._
