# Spec Delta

## Purpose

The Windows tray/desktop application that lets a user switch all Claude clients to the custom endpoint or back to Anthropic's default with one click, see each client's state, and recover safely from any change.

## ADDED Requirements

### Requirement: One-click switch to custom endpoint
The system SHALL provide a single "Use custom endpoint" action, available in the main window and the tray menu, that applies the saved profile to every enabled and installed client in one operation.

#### Scenario: Switch all clients
- **GIVEN** a valid profile is saved and Claude Code, VS Code and Claude Desktop are installed
- **WHEN** the user clicks "Use custom endpoint"
- **THEN** all three targets are configured for the custom endpoint and each shows `Custom endpoint`

### Requirement: One-click restore to Anthropic default
The system SHALL provide a single "Restore Anthropic default" action, available in the main window and the tray menu, that reverts every enabled and installed client to Anthropic's default endpoint in one operation.

#### Scenario: Restore all clients
- **GIVEN** the clients are using the custom endpoint
- **WHEN** the user clicks "Restore Anthropic default"
- **THEN** every target reverts and each shows `Anthropic default` (Desktop after restart)

### Requirement: Per-client target selection
The system SHALL let the user enable or disable each target (Claude Code CLI, VS Code extension, Claude Desktop) for switching, with all detected targets enabled by default, and SHALL persist the selection.

#### Scenario: Desktop excluded
- **WHEN** the user disables Claude Desktop and clicks "Use custom endpoint"
- **THEN** only Claude Code and VS Code are changed and Desktop's configuration is untouched

### Requirement: Status display
The system SHALL show, for each target, its detected state and the endpoint it points to, refresh the state when the window opens or the user clicks Refresh, and reflect the overall state in the tray icon (Anthropic, custom, or mixed).

#### Scenario: Mixed state
- **WHEN** Claude Code points to the custom endpoint and Desktop is on Anthropic default
- **THEN** the tray icon shows the mixed state and its tooltip lists each target's state

### Requirement: Backup before every write
Before modifying any target file, the system MUST save a timestamped copy of that file in the app's backup folder and SHALL keep at least the 20 most recent backups per file.

#### Scenario: Backup created
- **WHEN** a switch modifies `%USERPROFILE%\.claude\settings.json`
- **THEN** a copy of the previous file content exists in the backup folder with a timestamp in its name

#### Scenario: Open backups
- **WHEN** the user chooses "Open backup folder"
- **THEN** the backup folder opens in File Explorer

### Requirement: Safe, atomic writes
The system MUST write target files atomically and MUST NOT write a target file whose current content it cannot parse; such a target SHALL be reported as failed with the reason, and the other targets SHALL still be processed.

#### Scenario: Corrupt settings file
- **GIVEN** `%USERPROFILE%\.claude\settings.json` contains invalid JSON
- **WHEN** the user switches
- **THEN** that file is left unchanged, the Claude Code target shows an error explaining the file could not be parsed, and the VS Code and Desktop targets are still switched

### Requirement: Operation result summary
After each switch or restore, the system SHALL show a per-target summary (changed, already in state, skipped, failed) and list required follow-up actions such as reloading VS Code windows or starting a new Claude Code session.

#### Scenario: Follow-up guidance
- **WHEN** a switch changes the VS Code settings
- **THEN** the summary tells the user to reload VS Code windows (Developer: Reload Window) for the extension to pick up the change

### Requirement: Tray presence
The system SHALL run as a Windows tray application with a menu containing "Use custom endpoint", "Restore Anthropic default", "Open", and "Quit", and SHALL optionally start with Windows when the user enables it.

#### Scenario: Close to tray
- **WHEN** the user closes the main window
- **THEN** the app keeps running in the tray until "Quit" is chosen

### Requirement: No elevation required
The system SHALL perform all operations with standard user rights and MUST NOT request administrator elevation.

#### Scenario: Standard user
- **WHEN** a non-administrator user switches or restores
- **THEN** the operation completes without a UAC prompt
