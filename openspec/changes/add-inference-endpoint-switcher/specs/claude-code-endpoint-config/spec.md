# Spec Delta

## Purpose

Points Claude Code (the CLI and the VS Code extension, which share user settings) at the custom endpoint or back to Anthropic's default, by editing only the user-level settings the switcher owns.

## ADDED Requirements

### Requirement: Apply custom endpoint to Claude Code
When switching to the custom endpoint, the system SHALL set `ANTHROPIC_BASE_URL` and `ANTHROPIC_AUTH_TOKEN` (or `ANTHROPIC_API_KEY` when the auth scheme is `x-api-key`) in the `env` object of `%USERPROFILE%\.claude\settings.json`, creating the file or the `env` object if missing.

#### Scenario: Switch with existing settings
- **GIVEN** `settings.json` contains unrelated keys such as `theme` and `enableWorkflows`
- **WHEN** the user switches to the custom endpoint
- **THEN** `env.ANTHROPIC_BASE_URL` equals the profile base URL, `env.ANTHROPIC_AUTH_TOKEN` equals the profile key, and all unrelated keys and values are unchanged

#### Scenario: No settings file
- **WHEN** `%USERPROFILE%\.claude\settings.json` does not exist and the user switches
- **THEN** the file is created containing only the `env` entries written by the switcher

### Requirement: Model mappings for Claude Code
When the profile defines Claude Code model mappings, the system SHALL write them as `ANTHROPIC_DEFAULT_OPUS_MODEL`, `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL` and/or `ANTHROPIC_MODEL` in the same `env` object, and SHALL write none of them when no mapping is set.

#### Scenario: Sonnet mapping set
- **WHEN** the profile maps Sonnet to `claude-complex-local` and the user switches
- **THEN** `env.ANTHROPIC_DEFAULT_SONNET_MODEL` equals `claude-complex-local`

### Requirement: Configure VS Code extension login prompt
When switching to the custom endpoint, the system SHALL set `claudeCode.disableLoginPrompt` to `true` in each detected VS Code-family user settings file, preserving comments, formatting and all other settings in that file.

#### Scenario: VS Code settings with comments
- **GIVEN** `%APPDATA%\Code\User\settings.json` contains comments and trailing commas
- **WHEN** the user switches to the custom endpoint
- **THEN** `claudeCode.disableLoginPrompt` is `true` and the existing comments and other settings remain intact

#### Scenario: VS Code not installed
- **WHEN** no VS Code-family user settings directory exists
- **THEN** the switch succeeds for the other clients and the VS Code target is reported as "not installed"

### Requirement: Restore Anthropic default for Claude Code
When restoring the Anthropic default, the system SHALL remove from `env` every key it manages (base URL, auth token/API key, model variables) and SHALL return `claudeCode.disableLoginPrompt` to the value it had before the switcher first changed it (removing the key if it was absent).

#### Scenario: Restore after switch
- **GIVEN** the user previously switched to the custom endpoint
- **WHEN** the user clicks Restore Anthropic default
- **THEN** none of the managed `ANTHROPIC_*` keys remain in `env`, an `env` object left empty is removed, and unrelated settings are unchanged

#### Scenario: Pre-existing user value preserved
- **GIVEN** the user had `env.ANTHROPIC_BASE_URL` set before ever using the switcher
- **WHEN** the user switches and later restores
- **THEN** the original pre-switcher value is put back rather than deleted

### Requirement: Claude Code status detection
The system SHALL report the Claude Code target as `Anthropic default` when no `ANTHROPIC_BASE_URL` is set in user settings, as `Custom endpoint` when it equals the profile base URL, and as `Other endpoint` otherwise.

#### Scenario: Externally edited endpoint
- **WHEN** `env.ANTHROPIC_BASE_URL` is set to a URL that differs from the profile
- **THEN** the status shows `Other endpoint` with that URL

### Requirement: Claude Code environment override warning
The system SHALL warn when `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY` is set as a Windows user or system environment variable, because such variables can conflict with the switcher's settings and with other tools that read them.

#### Scenario: User env var present
- **WHEN** a Windows user environment variable `ANTHROPIC_BASE_URL` exists
- **THEN** the Claude Code status shows a warning naming the variable, and the switcher does not modify it
