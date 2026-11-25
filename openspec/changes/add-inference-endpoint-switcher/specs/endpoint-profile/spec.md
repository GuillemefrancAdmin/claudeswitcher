# Spec Delta

## Purpose

Holds the single custom inference endpoint (for example a LiteLLM proxy) that the switcher applies to Claude clients: its URL, its secret, and optional model mappings, kept safely and validated before use.

## ADDED Requirements

### Requirement: Single custom endpoint profile
The system SHALL store exactly one custom endpoint profile made of a base URL, an API key or token, an auth scheme (`bearer` or `x-api-key`, default `bearer`), and optional model mappings for Claude Code and Claude Desktop.

#### Scenario: Save a profile
- **WHEN** the user enters a base URL and API key and saves
- **THEN** the profile is persisted and is shown pre-filled the next time the app starts

#### Scenario: Replace a profile
- **WHEN** a profile already exists and the user saves different values
- **THEN** the previous values are replaced and no second profile is created

### Requirement: Base URL validation
The system SHALL accept only absolute `http` or `https` URLs as the base URL and SHALL normalize it by removing a trailing slash and any trailing `/v1` path segment.

#### Scenario: Invalid URL rejected
- **WHEN** the user enters `localhost:4000` (no scheme) and saves
- **THEN** the save is refused with a message explaining that the URL must start with `http://` or `https://`

#### Scenario: Trailing v1 normalized
- **WHEN** the user enters `https://litellm.example.com/v1/`
- **THEN** the stored base URL is `https://litellm.example.com`

#### Scenario: Plain http warning
- **WHEN** the user saves an `http://` URL whose host is not `localhost` or `127.0.0.1`
- **THEN** the profile is saved and a warning is shown that the API key will travel unencrypted

### Requirement: Secret storage
The system MUST store its own copy of the API key in the Windows Credential Manager under the current user and MUST NOT write it to the app's own settings file or to logs.

#### Scenario: Key not in app settings
- **WHEN** a profile with an API key is saved
- **THEN** the app's settings file contains no API key value and the Credential Manager holds a credential for the app

#### Scenario: Key masked in UI
- **WHEN** the profile form is shown with a saved key
- **THEN** the key is masked by default and is revealed only when the user chooses to show it

### Requirement: Connection test
The system SHALL let the user test the profile by calling the endpoint's model list (`GET <base>/v1/models`) with the configured auth scheme, and SHALL report success, an authentication failure, or an unreachable endpoint.

#### Scenario: Successful test
- **WHEN** the user clicks Test and the endpoint returns HTTP 200
- **THEN** a success message is shown with the number of models returned

#### Scenario: Auth failure
- **WHEN** the endpoint returns HTTP 401 or 403
- **THEN** the app reports that the API key was rejected

#### Scenario: Unreachable endpoint
- **WHEN** the request fails to connect or times out after 10 seconds
- **THEN** the app reports that the endpoint is unreachable and the profile remains saved

### Requirement: Apply requires a complete profile
The system SHALL disable the "Use custom endpoint" action until a profile with a valid base URL and a non-empty API key is saved.

#### Scenario: No profile yet
- **WHEN** the app starts with no saved profile
- **THEN** the "Use custom endpoint" action is disabled and the user is prompted to configure the endpoint
