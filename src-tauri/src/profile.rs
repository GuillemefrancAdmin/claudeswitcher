//! The single custom endpoint profile: model, validation, persistence and
//! connection test (spec: endpoint-profile).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::core::fsutil;
use crate::core::secrets::{ENDPOINT_KEY, SecretStore};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthScheme {
    #[default]
    #[serde(rename = "bearer")]
    Bearer,
    #[serde(rename = "x-api-key")]
    XApiKey,
}

impl AuthScheme {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthScheme::Bearer => "bearer",
            AuthScheme::XApiKey => "x-api-key",
        }
    }
}

/// Claude Code model overrides; each becomes an `ANTHROPIC_*` variable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCodeModels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sonnet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub haiku: Option<String>,
    /// `ANTHROPIC_MODEL`: the default model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
}

/// A model offered in Claude Desktop's picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopModel {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behaves_as: Option<String>,
}

/// A complete, validated profile including its secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub base_url: String,
    pub api_key: String,
    pub auth_scheme: AuthScheme,
    pub claude_code_models: ClaudeCodeModels,
    pub desktop_models: Vec<DesktopModel>,
}

/// Raw form input from the UI.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    pub base_url: String,
    /// `None` keeps the stored key (the UI does not round-trip secrets).
    pub api_key: Option<String>,
    #[serde(default)]
    pub auth_scheme: AuthScheme,
    #[serde(default)]
    pub claude_code_models: ClaudeCodeModels,
    #[serde(default)]
    pub desktop_models: Vec<DesktopModel>,
}

/// Non-secret profile fields as stored in the app's settings file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredProfile {
    pub base_url: String,
    #[serde(default)]
    pub auth_scheme: AuthScheme,
    #[serde(default)]
    pub claude_code_models: ClaudeCodeModels,
    #[serde(default)]
    pub desktop_models: Vec<DesktopModel>,
}

/// The app's own settings file (`%APPDATA%\ClaudeSwitcher\settings.json`).
/// It never holds a secret.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<StoredProfile>,
    /// Per-target enable flags; a target missing here is enabled.
    #[serde(default)]
    pub targets_enabled: BTreeMap<String, bool>,
}

impl AppSettings {
    pub fn is_enabled(&self, target_id: &str) -> bool {
        self.targets_enabled.get(target_id).copied().unwrap_or(true)
    }
}

/// Result of validating a base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedUrl {
    pub url: String,
    pub warnings: Vec<String>,
}

pub const INSECURE_HTTP_WARNING: &str =
    "This endpoint uses plain http://: the API key will travel unencrypted.";

/// Validate and normalize a base URL: absolute http(s) only; trailing `/`
/// and a trailing `/v1` segment are removed.
pub fn normalize_base_url(raw: &str) -> Result<NormalizedUrl, String> {
    const SCHEME_MSG: &str = "The URL must start with http:// or https:// (for example http://localhost:4000).";
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("Enter the endpoint base URL.".into());
    }
    let parsed = url::Url::parse(raw).map_err(|_| SCHEME_MSG.to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(SCHEME_MSG.into());
    }
    let Some(host) = parsed.host_str().filter(|h| !h.is_empty()) else {
        return Err("The URL must include a host name.".into());
    };
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("The base URL must not contain a query string or fragment.".into());
    }

    let mut url = parsed.as_str().trim_end_matches('/').to_owned();
    if url.to_ascii_lowercase().ends_with("/v1") {
        url.truncate(url.len() - 3);
        url = url.trim_end_matches('/').to_owned();
    }

    let mut warnings = Vec::new();
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1");
    if parsed.scheme() == "http" && !local {
        warnings.push(INSECURE_HTTP_WARNING.into());
    }
    Ok(NormalizedUrl { url, warnings })
}

/// Compare two base URLs ignoring trailing slashes and case of scheme/host.
pub fn same_endpoint(a: &str, b: &str) -> bool {
    let norm = |s: &str| normalize_base_url(s).map(|n| n.url).unwrap_or_else(|_| s.trim_end_matches('/').to_owned());
    norm(a).eq_ignore_ascii_case(&norm(b))
}

fn clean(opt: Option<String>) -> Option<String> {
    opt.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn clean_models(m: ClaudeCodeModels) -> ClaudeCodeModels {
    ClaudeCodeModels {
        opus: clean(m.opus),
        sonnet: clean(m.sonnet),
        haiku: clean(m.haiku),
        default_model: clean(m.default_model),
    }
}

fn clean_desktop_models(models: Vec<DesktopModel>) -> Vec<DesktopModel> {
    models
        .into_iter()
        .filter_map(|m| {
            let name = m.name.trim().to_owned();
            (!name.is_empty()).then(|| DesktopModel { name, behaves_as: clean(m.behaves_as) })
        })
        .collect()
}

/// Loads and saves [`AppSettings`] and the profile secret.
pub struct ProfileStore<'a> {
    settings_path: PathBuf,
    secrets: &'a dyn SecretStore,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub base_url: String,
    pub warnings: Vec<String>,
}

impl<'a> ProfileStore<'a> {
    pub fn new(settings_path: &Path, secrets: &'a dyn SecretStore) -> Self {
        Self { settings_path: settings_path.to_owned(), secrets }
    }

    pub fn load_settings(&self) -> Result<AppSettings, String> {
        match fsutil::read_optional(&self.settings_path).map_err(|e| e.to_string())? {
            None => Ok(AppSettings::default()),
            Some(text) => serde_json::from_str(&text)
                .map_err(|e| format!("cannot parse {}: {e}", self.settings_path.display())),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
        fsutil::atomic_write(&self.settings_path, &(text + "\n")).map_err(|e| e.to_string())
    }

    pub fn api_key(&self) -> Result<Option<String>, String> {
        Ok(self.secrets.get(ENDPOINT_KEY)?.filter(|k| !k.is_empty()))
    }

    /// Validate and save the profile, replacing any previous one.
    pub fn save(&self, input: ProfileInput) -> Result<SaveResult, String> {
        let normalized = normalize_base_url(&input.base_url)?;
        let new_key = input.api_key.map(|k| k.trim().to_owned());
        let has_key = match &new_key {
            Some(k) => !k.is_empty(),
            None => self.api_key()?.is_some(),
        };
        if !has_key {
            return Err("Enter the API key or token for this endpoint.".into());
        }
        if let Some(k) = &new_key {
            self.secrets.set(ENDPOINT_KEY, k)?;
        }
        let mut settings = self.load_settings()?;
        settings.profile = Some(StoredProfile {
            base_url: normalized.url.clone(),
            auth_scheme: input.auth_scheme,
            claude_code_models: clean_models(input.claude_code_models),
            desktop_models: clean_desktop_models(input.desktop_models),
        });
        self.save_settings(&settings)?;
        Ok(SaveResult { base_url: normalized.url, warnings: normalized.warnings })
    }

    /// The complete profile, or `None` if no valid profile with a key is
    /// saved (the "Use custom endpoint" action is disabled in that case).
    pub fn load(&self) -> Result<Option<Profile>, String> {
        let settings = self.load_settings()?;
        let Some(stored) = settings.profile else { return Ok(None) };
        let Some(api_key) = self.api_key()? else { return Ok(None) };
        let Ok(normalized) = normalize_base_url(&stored.base_url) else { return Ok(None) };
        Ok(Some(Profile {
            base_url: normalized.url,
            api_key,
            auth_scheme: stored.auth_scheme,
            claude_code_models: stored.claude_code_models,
            desktop_models: stored.desktop_models,
        }))
    }
}

// ---------------------------------------------------------------------------
// Connection test
// ---------------------------------------------------------------------------

pub const TEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum TestResult {
    Success { models: usize },
    AuthRejected { status: u16 },
    Unreachable { reason: String },
    HttpError { status: u16 },
}

impl TestResult {
    pub fn message(&self) -> String {
        match self {
            TestResult::Success { models } => format!("Connected. The endpoint returned {models} model(s)."),
            TestResult::AuthRejected { status } => format!("The API key was rejected (HTTP {status})."),
            TestResult::Unreachable { reason } => format!("The endpoint is unreachable: {reason}"),
            TestResult::HttpError { status } => format!("The endpoint answered with HTTP {status}."),
        }
    }
}

/// `GET {base}/v1/models` with the profile's auth scheme.
pub async fn test_connection(base_url: &str, api_key: &str, scheme: AuthScheme, timeout: Duration) -> TestResult {
    let client = match reqwest::Client::builder().timeout(timeout).build() {
        Ok(c) => c,
        Err(e) => return TestResult::Unreachable { reason: e.to_string() },
    };
    let url = format!("{}/v1/models", base_url.trim_end_matches('/'));
    let req = client.get(&url).header("anthropic-version", "2023-06-01");
    let req = match scheme {
        AuthScheme::Bearer => req.bearer_auth(api_key),
        AuthScheme::XApiKey => req.header("x-api-key", api_key),
    };
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) if e.is_timeout() => {
            return TestResult::Unreachable { reason: format!("no answer within {} seconds", timeout.as_secs()) };
        }
        Err(e) => return TestResult::Unreachable { reason: connect_reason(&e) },
    };
    let status = resp.status().as_u16();
    match status {
        200 => {
            let models = resp
                .json::<serde_json::Value>()
                .await
                .ok()
                .and_then(|v| v.get("data").and_then(|d| d.as_array()).map(Vec::len))
                .unwrap_or(0);
            TestResult::Success { models }
        }
        401 | 403 => TestResult::AuthRejected { status },
        _ => TestResult::HttpError { status },
    }
}

fn connect_reason(e: &reqwest::Error) -> String {
    use std::error::Error;
    let mut msg = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        msg = s.to_string();
        src = s.source();
    }
    msg
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::secrets::MemoryStore;

    pub fn sample_profile() -> Profile {
        Profile {
            base_url: "https://litellm.example.com".into(),
            api_key: "sk-litellm-test-key".into(),
            auth_scheme: AuthScheme::Bearer,
            claude_code_models: ClaudeCodeModels::default(),
            desktop_models: vec![],
        }
    }

    fn input(url: &str, key: Option<&str>) -> ProfileInput {
        ProfileInput { base_url: url.into(), api_key: key.map(Into::into), ..Default::default() }
    }

    // ---- validation ----

    #[test]
    fn url_without_scheme_rejected() {
        let err = normalize_base_url("localhost:4000").unwrap_err();
        assert!(err.contains("http://") && err.contains("https://"), "{err}");
        assert!(normalize_base_url("ftp://x.example").is_err());
        assert!(normalize_base_url("").is_err());
    }

    #[test]
    fn trailing_v1_and_slash_normalized() {
        assert_eq!(normalize_base_url("https://litellm.example.com/v1/").unwrap().url, "https://litellm.example.com");
        assert_eq!(normalize_base_url("https://litellm.example.com/").unwrap().url, "https://litellm.example.com");
        assert_eq!(normalize_base_url("https://gw.example.com/anthropic/v1").unwrap().url, "https://gw.example.com/anthropic");
        assert_eq!(normalize_base_url("http://localhost:4000").unwrap().url, "http://localhost:4000");
    }

    #[test]
    fn plain_http_warning_only_for_remote_hosts() {
        assert_eq!(normalize_base_url("http://10.0.0.5:4000").unwrap().warnings, vec![INSECURE_HTTP_WARNING.to_owned()]);
        assert!(normalize_base_url("http://localhost:4000").unwrap().warnings.is_empty());
        assert!(normalize_base_url("http://127.0.0.1:4000").unwrap().warnings.is_empty());
        assert!(normalize_base_url("https://remote.example").unwrap().warnings.is_empty());
    }

    #[test]
    fn same_endpoint_ignores_trailing_parts() {
        assert!(same_endpoint("https://a.example/", "https://a.example/v1"));
        assert!(!same_endpoint("https://a.example", "https://b.example"));
    }

    // ---- persistence ----

    #[test]
    fn save_and_load_round_trip_without_key_in_settings() {
        let t = tempfile::tempdir().unwrap();
        let secrets = MemoryStore::new();
        let path = t.path().join("settings.json");
        let store = ProfileStore::new(&path, &secrets);

        let mut i = input("https://litellm.example.com/v1", Some("sk-secret-value"));
        i.claude_code_models.sonnet = Some(" claude-complex-local ".into());
        i.desktop_models = vec![
            DesktopModel { name: "claude-complex-local".into(), behaves_as: Some("claude-sonnet-5".into()) },
            DesktopModel { name: "  ".into(), behaves_as: None },
        ];
        let res = store.save(i).unwrap();
        assert_eq!(res.base_url, "https://litellm.example.com");

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("sk-secret-value"), "settings file must not hold the key: {text}");
        assert_eq!(secrets.get(ENDPOINT_KEY).unwrap().as_deref(), Some("sk-secret-value"));

        let p = store.load().unwrap().unwrap();
        assert_eq!(p.base_url, "https://litellm.example.com");
        assert_eq!(p.api_key, "sk-secret-value");
        assert_eq!(p.claude_code_models.sonnet.as_deref(), Some("claude-complex-local"));
        assert_eq!(p.desktop_models.len(), 1, "blank model rows dropped");
    }

    #[test]
    fn saving_replaces_previous_profile() {
        let t = tempfile::tempdir().unwrap();
        let secrets = MemoryStore::new();
        let store = ProfileStore::new(&t.path().join("settings.json"), &secrets);
        store.save(input("https://one.example", Some("k1-key"))).unwrap();
        store.save(input("https://two.example", Some("k2-key"))).unwrap();
        let p = store.load().unwrap().unwrap();
        assert_eq!(p.base_url, "https://two.example");
        assert_eq!(p.api_key, "k2-key");
        assert_eq!(secrets.len(), 1);
    }

    #[test]
    fn omitted_key_keeps_stored_key_and_missing_key_refused() {
        let t = tempfile::tempdir().unwrap();
        let secrets = MemoryStore::new();
        let store = ProfileStore::new(&t.path().join("settings.json"), &secrets);
        assert!(store.save(input("https://one.example", None)).is_err(), "no key at all");
        assert!(store.save(input("https://one.example", Some("  "))).is_err(), "blank key");
        store.save(input("https://one.example", Some("k1-key"))).unwrap();
        store.save(input("https://two.example", None)).unwrap();
        assert_eq!(store.load().unwrap().unwrap().api_key, "k1-key");
    }

    #[test]
    fn invalid_url_not_saved() {
        let t = tempfile::tempdir().unwrap();
        let secrets = MemoryStore::new();
        let store = ProfileStore::new(&t.path().join("settings.json"), &secrets);
        assert!(store.save(input("localhost:4000", Some("k"))).is_err());
        assert_eq!(store.load().unwrap(), None);
        assert!(secrets.is_empty());
    }

    #[test]
    fn no_profile_means_incomplete() {
        let t = tempfile::tempdir().unwrap();
        let secrets = MemoryStore::new();
        let store = ProfileStore::new(&t.path().join("settings.json"), &secrets);
        assert_eq!(store.load().unwrap(), None);
    }

    // ---- connection test against a local mock server ----

    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// Serve one request with `status` and `body`; returns the base URL and a
    /// handle yielding the raw request head.
    fn mock_server(status: u16, body: &'static str, delay: Duration) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            std::thread::sleep(delay);
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            head
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn success_counts_models_and_sends_bearer() {
        let (base, h) = mock_server(200, r#"{"data":[{"id":"a"},{"id":"b"}]}"#, Duration::ZERO);
        let r = test_connection(&base, "sk-abc", AuthScheme::Bearer, TEST_TIMEOUT).await;
        assert_eq!(r, TestResult::Success { models: 2 });
        let head = h.join().unwrap().to_ascii_lowercase();
        assert!(head.starts_with("get /v1/models "), "{head}");
        assert!(head.contains("authorization: bearer sk-abc"), "{head}");
    }

    #[tokio::test]
    async fn x_api_key_scheme_header() {
        let (base, h) = mock_server(200, r#"{"data":[]}"#, Duration::ZERO);
        test_connection(&base, "sk-abc", AuthScheme::XApiKey, TEST_TIMEOUT).await;
        let head = h.join().unwrap().to_ascii_lowercase();
        assert!(head.contains("x-api-key: sk-abc") && !head.contains("authorization:"), "{head}");
    }

    #[tokio::test]
    async fn auth_failure_reported() {
        for status in [401, 403] {
            let (base, _h) = mock_server(status, "{}", Duration::ZERO);
            let r = test_connection(&base, "bad", AuthScheme::Bearer, TEST_TIMEOUT).await;
            assert_eq!(r, TestResult::AuthRejected { status });
        }
    }

    #[tokio::test]
    async fn other_status_reported() {
        let (base, _h) = mock_server(500, "{}", Duration::ZERO);
        assert_eq!(test_connection(&base, "k", AuthScheme::Bearer, TEST_TIMEOUT).await, TestResult::HttpError { status: 500 });
    }

    #[tokio::test]
    async fn connect_error_is_unreachable() {
        // Bind then drop to get a port with nothing listening.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let r = test_connection(&format!("http://127.0.0.1:{port}"), "k", AuthScheme::Bearer, TEST_TIMEOUT).await;
        assert!(matches!(r, TestResult::Unreachable { .. }), "{r:?}");
    }

    #[tokio::test]
    async fn timeout_is_unreachable() {
        let (base, _h) = mock_server(200, "{}", Duration::from_millis(1500));
        let r = test_connection(&base, "k", AuthScheme::Bearer, Duration::from_millis(300)).await;
        match r {
            TestResult::Unreachable { reason } => assert!(reason.contains("no answer"), "{reason}"),
            other => panic!("expected unreachable, got {other:?}"),
        }
    }
}
