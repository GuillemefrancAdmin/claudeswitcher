# Spec Delta

## Purpose

Switches Claude Desktop between the custom gateway (third-party inference mode) and the standard Anthropic sign-in (first-party mode), using Desktop's locally applied configuration and never overriding administrator policy.

## ADDED Requirements

### Requirement: Apply custom endpoint to Claude Desktop
When switching to the custom endpoint, the system SHALL write a gateway configuration entry named `Claude Switcher` to `%LOCALAPPDATA%\Claude-3p\configLibrary`, mark it as the applied entry in `_meta.json`, and set `deploymentMode` to `3p` in Desktop's local configuration.

#### Scenario: First switch
- **WHEN** the user switches to the custom endpoint and no `Claude Switcher` entry exists
- **THEN** a new entry is created with `inferenceProvider` `gateway`, `inferenceCredentialKind` `static`, `inferenceGatewayBaseUrl` set to the profile base URL, `inferenceGatewayApiKey` set to the profile key and `inferenceGatewayAuthScheme` set to the profile auth scheme, and it becomes the applied entry

#### Scenario: Subsequent switch reuses entry
- **GIVEN** a `Claude Switcher` entry already exists
- **WHEN** the user switches again after changing the profile
- **THEN** that same entry is updated in place and no duplicate entry is created

#### Scenario: Other library entries untouched
- **GIVEN** the library contains other user-created entries such as `Default`
- **WHEN** the user switches or restores
- **THEN** those entries' files and names are left unchanged

### Requirement: Desktop accepts only secure gateway URLs
The system SHALL NOT write the Desktop gateway entry when the profile URL is not `https`, unless it is plain `http` on a loopback host (`localhost`, `127.0.0.0/8`, `::1`). In that case it SHALL skip Desktop with an explanation, because Desktop rejects such URLs and would start in a degraded state.

#### Scenario: Plain http on a LAN host
- **WHEN** the profile URL is `http://localaitools:4000` and the user switches
- **THEN** Desktop is skipped with a message that it requires https (or http on localhost), its files are unchanged, and the other clients are still switched

### Requirement: Desktop model list
When the profile defines Desktop models, the system SHALL write them as `inferenceModels` (each with `name` and optional `behavesAs`) in the switcher's entry, and SHALL omit `inferenceModels` when none are defined so that Desktop discovers models from the gateway.

#### Scenario: Models defined
- **WHEN** the profile lists model `claude-complex-local` behaving as `claude-sonnet-5`
- **THEN** the entry's `inferenceModels` contains `{ "name": "claude-complex-local", "behavesAs": "claude-sonnet-5" }`

### Requirement: Restore Anthropic default for Claude Desktop
When restoring the Anthropic default, the system SHALL set Desktop's `deploymentMode` to `1p` so Desktop starts with the standard claude.ai sign-in, and SHALL leave the switcher's library entry in place (not applied) so it can be re-applied later.

#### Scenario: Restore after switch
- **GIVEN** Desktop is running on the switcher's gateway entry
- **WHEN** the user clicks Restore Anthropic default
- **THEN** `deploymentMode` is `1p`, and after Desktop restarts it uses Anthropic first-party sign-in

#### Scenario: Previously applied entry is reinstated
- **GIVEN** the user's own entry `claudeLiteLmm` was applied before the switcher first switched
- **WHEN** the user restores the Anthropic default
- **THEN** `_meta.json` names `claudeLiteLmm` as the applied entry again (inactive while `deploymentMode` is `1p`), and every original entry is still listed

### Requirement: Respect administrator policy
The system MUST NOT modify Desktop configuration when any value exists directly under `HKLM\SOFTWARE\Policies\Claude` or `HKCU\SOFTWARE\Policies\Claude`, and SHALL report Desktop as `Managed by policy`.

#### Scenario: Machine policy present
- **WHEN** `HKLM\SOFTWARE\Policies\Claude` contains a `deploymentMode` value
- **THEN** switching and restoring skip Desktop, the Desktop status shows `Managed by policy`, and the other clients are still switched

### Requirement: Desktop restart handling
After changing Desktop configuration, the system SHALL detect whether Claude Desktop is running and offer to restart it. It MUST NOT terminate Desktop without the user's confirmation.

#### Scenario: Desktop running
- **WHEN** a switch or restore changes Desktop configuration while Desktop is running
- **THEN** the app asks "Restart Claude Desktop now?", and only on confirmation closes and relaunches it

#### Scenario: Desktop not installed
- **WHEN** neither `%LOCALAPPDATA%\Claude-3p` nor a Claude Desktop installation is found
- **THEN** the Desktop target is reported as `Not installed` and is skipped without error

### Requirement: Claude Desktop status detection
The system SHALL report Desktop as `Anthropic default` when `deploymentMode` is `1p`, as `Custom endpoint` when it is `3p` and the applied entry is the switcher's entry with the current profile URL, as `Other third-party config` when another entry is applied, and as `Not set (chooser)` when the mode is unset or `any`.

#### Scenario: User applied a different entry in Desktop
- **WHEN** `deploymentMode` is `3p` and `_meta.json` names an entry other than the switcher's
- **THEN** the status shows `Other third-party config` with that entry's name
