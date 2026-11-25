//! Claude Code CLI and VS Code extension endpoint, via the shared
//! `env` block of `%USERPROFILE%\.claude\settings.json`
//! (spec: claude-code-endpoint-config).

use serde_json::{Map, Value};

use crate::core::fsutil;
use crate::core::sys::EnvVarSource;
use crate::core::target::{Ctx, Outcome, OutcomeKind, State, Target, TargetGroup, TargetStatus};
use crate::profile::{AuthScheme, Profile, same_endpoint};

pub const ID: &str = "claude-code";

pub const BASE_URL: &str = "ANTHROPIC_BASE_URL";
pub const AUTH_TOKEN: &str = "ANTHROPIC_AUTH_TOKEN";
pub const API_KEY: &str = "ANTHROPIC_API_KEY";
pub const OPUS: &str = "ANTHROPIC_DEFAULT_OPUS_MODEL";
pub const SONNET: &str = "ANTHROPIC_DEFAULT_SONNET_MODEL";
pub const HAIKU: &str = "ANTHROPIC_DEFAULT_HAIKU_MODEL";
pub const MODEL: &str = "ANTHROPIC_MODEL";

/// Every `env` key the switcher owns, in write order.
pub const OWNED_KEYS: &[&str] = &[BASE_URL, AUTH_TOKEN, API_KEY, OPUS, SONNET, HAIKU, MODEL];
const SECRET_KEYS: &[&str] = &[AUTH_TOKEN, API_KEY];
/// Windows environment variables that can conflict with these settings.
pub const CONFLICTING_ENV_VARS: &[&str] = &[BASE_URL, AUTH_TOKEN, API_KEY];

pub const FOLLOW_UP: &str =
    "Start a new Claude Code session (running sessions keep the endpoint they started with).";

pub struct ClaudeCodeTarget {
    env: Box<dyn EnvVarSource>,
}

/// What to do with one owned key on apply.
enum Desired {
    Set(String),
    /// Remove the key now, recording its original (the alternate credential
    /// variable, so a real Anthropic key is never sent to the gateway).
    Remove,
    /// Not configured: put back the original if the switcher changed it,
    /// otherwise leave the user's value alone.
    Untouched,
}

impl ClaudeCodeTarget {
    pub fn new(env: Box<dyn EnvVarSource>) -> Self {
        Self { env }
    }

    fn desired(profile: &Profile) -> Vec<(&'static str, Desired)> {
        let m = &profile.claude_code_models;
        let opt = |v: &Option<String>| v.clone().map(Desired::Set).unwrap_or(Desired::Untouched);
        let (token_key, other_key) = match profile.auth_scheme {
            AuthScheme::Bearer => (AUTH_TOKEN, API_KEY),
            AuthScheme::XApiKey => (API_KEY, AUTH_TOKEN),
        };
        vec![
            (BASE_URL, Desired::Set(profile.base_url.clone())),
            (token_key, Desired::Set(profile.api_key.clone())),
            (other_key, Desired::Remove),
            (OPUS, opt(&m.opus)),
            (SONNET, opt(&m.sonnet)),
            (HAIKU, opt(&m.haiku)),
            (MODEL, opt(&m.default_model)),
        ]
    }

    fn env_warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for name in CONFLICTING_ENV_VARS {
            if self.env.user_var(name).is_some() {
                out.push(format!("Windows user environment variable {name} is set and may conflict with these settings."));
            }
            if self.env.system_var(name).is_some() {
                out.push(format!("Windows system environment variable {name} is set and may conflict with these settings."));
            }
        }
        out
    }
}

/// Parsed settings file: root object (empty if the file is missing).
fn load(path: &std::path::Path) -> Result<(Map<String, Value>, bool), String> {
    let text = fsutil::read_optional(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let Some(text) = text else { return Ok((Map::new(), false)) };
    if text.trim().is_empty() {
        return Ok((Map::new(), true));
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Ok((m, true)),
        Ok(_) => Err(format!("could not parse {}: the top level is not a JSON object", path.display())),
        Err(e) => Err(format!("could not parse {}: {e}", path.display())),
    }
}

fn serialize(root: &Map<String, Value>) -> String {
    serde_json::to_string_pretty(root).expect("JSON map serializes") + "\n"
}

fn env_mut(root: &mut Map<String, Value>) -> Result<&mut Map<String, Value>, String> {
    let env = root.entry("env").or_insert_with(|| Value::Object(Map::new()));
    env.as_object_mut().ok_or_else(|| "\"env\" in settings.json is not an object".to_owned())
}

fn drop_empty_env(root: &mut Map<String, Value>) {
    if root.get("env").and_then(Value::as_object).is_some_and(Map::is_empty) {
        root.remove("env");
    }
}

impl Target for ClaudeCodeTarget {
    fn id(&self) -> String {
        ID.into()
    }

    fn label(&self) -> String {
        "Claude Code (CLI and VS Code extension)".into()
    }

    fn group(&self) -> TargetGroup {
        TargetGroup::ClaudeCode
    }

    fn detect(&self, ctx: &Ctx, profile: Option<&Profile>) -> TargetStatus {
        let mut status = TargetStatus {
            id: self.id(),
            label: self.label(),
            group: self.group(),
            state: State::AnthropicDefault,
            endpoint: None,
            detail: None,
            warnings: self.env_warnings(),
        };
        match load(&ctx.paths.claude_settings()) {
            Err(e) => {
                status.state = State::Error;
                status.detail = Some(e);
            }
            Ok((root, _)) => {
                let url = root.get("env").and_then(|e| e.get(BASE_URL)).and_then(Value::as_str);
                if let Some(url) = url.filter(|u| !u.trim().is_empty()) {
                    status.endpoint = Some(url.to_owned());
                    status.state = match profile {
                        Some(p) if same_endpoint(url, &p.base_url) => State::Custom,
                        _ => State::OtherEndpoint,
                    };
                }
            }
        }
        status
    }

    fn apply(&self, ctx: &mut Ctx, profile: &Profile) -> Result<Outcome, String> {
        let path = ctx.paths.claude_settings();
        let (mut root, _) = load(&path)?;
        let before = root.clone();
        let originals = ctx.ledger.originals(ID, ctx.secrets)?.unwrap_or_default();

        let env = env_mut(&mut root)?;
        for (key, desired) in Self::desired(profile) {
            let current = env.get(key).cloned();
            let target: Option<Value> = match desired {
                Desired::Set(v) => Some(Value::String(v)),
                Desired::Remove => None,
                Desired::Untouched => match originals.get(key) {
                    // The switcher wrote this key earlier: put the original back.
                    Some(orig) => orig.clone(),
                    None => continue,
                },
            };
            if current == target {
                continue;
            }
            ctx.ledger.record_original(ID, key, current, SECRET_KEYS.contains(&key), ctx.secrets)?;
            match target {
                Some(v) => env.insert(key.to_owned(), v),
                None => env.remove(key),
            };
        }
        drop_empty_env(&mut root);

        if root == before {
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        ctx.ledger.mark_switched(ID);
        ctx.writer.write(ID, &path, &serialize(&root)).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(Outcome::new(self, OutcomeKind::Changed).follow_up(FOLLOW_UP))
    }

    fn restore(&self, ctx: &mut Ctx) -> Result<Outcome, String> {
        let path = ctx.paths.claude_settings();
        let (mut root, exists) = load(&path)?;
        let originals = ctx.ledger.originals(ID, ctx.secrets)?;
        if !exists {
            ctx.ledger.clear(ID, ctx.secrets)?;
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        let before = root.clone();

        if root.get("env").is_some_and(|e| !e.is_object()) {
            return Err("\"env\" in settings.json is not an object".into());
        }
        let env = env_mut(&mut root)?;
        match &originals {
            Some(orig) => {
                for (key, value) in orig {
                    match value {
                        Some(v) => env.insert(key.clone(), v.clone()),
                        None => env.remove(key),
                    };
                }
            }
            // No ledger (never switched here, or state lost): remove every
            // owned key so Claude Code uses Anthropic's default.
            None => {
                for key in OWNED_KEYS {
                    env.remove(*key);
                }
            }
        }
        drop_empty_env(&mut root);

        if root == before {
            ctx.ledger.clear(ID, ctx.secrets)?;
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        ctx.writer.write(ID, &path, &serialize(&root)).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        ctx.ledger.clear(ID, ctx.secrets)?;
        Ok(Outcome::new(self, OutcomeKind::Changed).follow_up(FOLLOW_UP))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::fsutil::SafeWriter;
    use crate::core::ledger::Ledger;
    use crate::core::paths::Paths;
    use crate::core::secrets::MemoryStore;
    use crate::core::sys::fakes::FakeEnv;
    use crate::profile::tests::sample_profile;
    use serde_json::json;
    use std::fs;

    struct Fixture {
        _t: tempfile::TempDir,
        paths: Paths,
        writer: SafeWriter,
        ledger: Ledger,
        secrets: MemoryStore,
    }

    impl Fixture {
        fn new() -> Self {
            let t = tempfile::tempdir().unwrap();
            let paths = Paths::with_root(t.path());
            let writer = SafeWriter::new(paths.backups_dir());
            let ledger = Ledger::load(&paths.app_state()).unwrap();
            Self { _t: t, paths, writer, ledger, secrets: MemoryStore::new() }
        }
        fn write_settings(&self, v: &str) {
            let p = self.paths.claude_settings();
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, v).unwrap();
        }
        fn settings(&self) -> Value {
            serde_json::from_str(&fs::read_to_string(self.paths.claude_settings()).unwrap()).unwrap()
        }
        fn run<R>(&mut self, f: impl FnOnce(&mut Ctx) -> R) -> R {
            let mut ctx = Ctx { paths: &self.paths, writer: &self.writer, ledger: &mut self.ledger, secrets: &self.secrets };
            f(&mut ctx)
        }
        fn detect(&mut self, t: &ClaudeCodeTarget, p: Option<&Profile>) -> TargetStatus {
            self.run(|ctx| t.detect(ctx, p))
        }
    }

    fn target() -> ClaudeCodeTarget {
        ClaudeCodeTarget::new(Box::new(FakeEnv::default()))
    }

    const EXISTING: &str = r#"{
  "enableWorkflows": true,
  "modelSettings": { "claude-opus-5-5": { "effortLevel": "medium" } },
  "theme": "dark"
}"#;

    #[test]
    fn switch_keeps_unrelated_settings() {
        let mut f = Fixture::new();
        f.write_settings(EXISTING);
        let t = target();
        let p = sample_profile();

        let o = f.run(|ctx| t.apply(ctx, &p)).unwrap();
        assert_eq!(o.kind, OutcomeKind::Changed);
        assert!(o.follow_up.is_some());

        let s = f.settings();
        assert_eq!(s["env"][BASE_URL], json!("https://litellm.example.com"));
        assert_eq!(s["env"][AUTH_TOKEN], json!("sk-litellm-test-key"));
        assert_eq!(s["theme"], json!("dark"));
        assert_eq!(s["enableWorkflows"], json!(true));
        assert_eq!(s["modelSettings"]["claude-opus-5-5"]["effortLevel"], json!("medium"));
        // Key order preserved: original keys first, env appended.
        let keys: Vec<_> = s.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["enableWorkflows", "modelSettings", "theme", "env"]);
        assert_eq!(f.detect(&t, Some(&p)).state, State::Custom);
    }

    #[test]
    fn missing_file_is_created_with_only_env() {
        let mut f = Fixture::new();
        let t = target();
        f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        let s = f.settings();
        assert_eq!(s.as_object().unwrap().keys().collect::<Vec<_>>(), ["env"]);
        assert_eq!(s["env"].as_object().unwrap().len(), 2);
    }

    #[test]
    fn x_api_key_scheme_writes_api_key() {
        let mut f = Fixture::new();
        let t = target();
        let mut p = sample_profile();
        p.auth_scheme = AuthScheme::XApiKey;
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        let s = f.settings();
        assert_eq!(s["env"][API_KEY], json!("sk-litellm-test-key"));
        assert!(s["env"].get(AUTH_TOKEN).is_none());
    }

    #[test]
    fn sonnet_mapping_written_and_unset_mappings_omitted() {
        let mut f = Fixture::new();
        let t = target();
        let mut p = sample_profile();
        p.claude_code_models.sonnet = Some("claude-complex-local".into());
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        let s = f.settings();
        assert_eq!(s["env"][SONNET], json!("claude-complex-local"));
        for k in [OPUS, HAIKU, MODEL] {
            assert!(s["env"].get(k).is_none(), "{k} must not be written");
        }
    }

    #[test]
    fn restore_after_switch_returns_file_to_original() {
        let mut f = Fixture::new();
        f.write_settings(EXISTING);
        let t = target();
        let mut p = sample_profile();
        p.claude_code_models.opus = Some("big".into());
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        let o = f.run(|ctx| t.restore(ctx)).unwrap();
        assert_eq!(o.kind, OutcomeKind::Changed);

        let s = f.settings();
        assert!(s.get("env").is_none(), "empty env removed: {s}");
        assert_eq!(s, serde_json::from_str::<Value>(EXISTING).unwrap());
        assert_eq!(f.detect(&t, Some(&p)).state, State::AnthropicDefault);
        assert!(!f.ledger.has_record(ID));
    }

    #[test]
    fn pre_existing_user_value_is_put_back() {
        let mut f = Fixture::new();
        f.write_settings(r#"{"env":{"ANTHROPIC_BASE_URL":"https://my-own.example","ANTHROPIC_API_KEY":"sk-ant-real","OTHER":"1"}}"#);
        let t = target();
        let p = sample_profile();

        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        let s = f.settings();
        assert_eq!(s["env"][BASE_URL], json!("https://litellm.example.com"));
        assert!(s["env"].get(API_KEY).is_none(), "real Anthropic key must not go to the gateway");
        // The secret original is not stored in state.json.
        assert!(!fs::read_to_string(f.paths.app_state()).unwrap_or_default().contains("sk-ant-real"));

        // A second switch must not overwrite the recorded originals.
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        f.run(|ctx| t.restore(ctx)).unwrap();
        let s = f.settings();
        assert_eq!(s["env"][BASE_URL], json!("https://my-own.example"));
        assert_eq!(s["env"][API_KEY], json!("sk-ant-real"));
        assert!(s["env"].get(AUTH_TOKEN).is_none());
        assert_eq!(s["env"]["OTHER"], json!("1"));
        assert!(f.secrets.is_empty(), "secret original deleted after restore");
    }

    #[test]
    fn dropped_mapping_reverts_on_next_switch() {
        let mut f = Fixture::new();
        let t = target();
        let mut p = sample_profile();
        p.claude_code_models.haiku = Some("small".into());
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        p.claude_code_models.haiku = None;
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        assert!(f.settings()["env"].get(HAIKU).is_none());
    }

    #[test]
    fn repeat_switch_is_already_in_state() {
        let mut f = Fixture::new();
        let t = target();
        let p = sample_profile();
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        assert_eq!(f.run(|ctx| t.apply(ctx, &p)).unwrap().kind, OutcomeKind::AlreadyInState);
    }

    #[test]
    fn restore_without_ledger_removes_owned_keys() {
        let mut f = Fixture::new();
        f.write_settings(r#"{"env":{"ANTHROPIC_BASE_URL":"https://x.example","ANTHROPIC_AUTH_TOKEN":"t","KEEP":"y"}}"#);
        let t = target();
        f.run(|ctx| t.restore(ctx)).unwrap();
        assert_eq!(f.settings(), json!({"env":{"KEEP":"y"}}));
    }

    #[test]
    fn invalid_json_reported_and_file_unchanged() {
        let mut f = Fixture::new();
        f.write_settings("{ invalid json");
        let t = target();
        let err = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap_err();
        assert!(err.contains("could not parse"), "{err}");
        assert_eq!(fs::read_to_string(f.paths.claude_settings()).unwrap(), "{ invalid json");
        assert!(f.run(|ctx| t.restore(ctx)).is_err());
        assert_eq!(f.detect(&t, None).state, State::Error);
    }

    #[test]
    fn other_endpoint_detected() {
        let mut f = Fixture::new();
        f.write_settings(r#"{"env":{"ANTHROPIC_BASE_URL":"https://elsewhere.example"}}"#);
        let st = f.detect(&target(), Some(&sample_profile()));
        assert_eq!(st.state, State::OtherEndpoint);
        assert_eq!(st.endpoint.as_deref(), Some("https://elsewhere.example"));
    }

    #[test]
    fn docs_list_every_owned_key() {
        let doc = include_str!("../../../docs/targets.md");
        for key in OWNED_KEYS {
            assert!(doc.contains(&format!("`{key}`")), "docs/targets.md does not mention {key}");
        }
        assert!(doc.contains(&format!("`{}`", crate::targets::vscode::LOGIN_PROMPT_KEY)));
        assert!(doc.contains(&format!("`{ID}`")));
    }

    #[test]
    fn windows_env_var_conflict_warns() {
        let mut f = Fixture::new();
        let mut env = FakeEnv::default();
        env.user.insert(BASE_URL.into(), "https://x".into());
        env.system.insert(API_KEY.into(), "k".into());
        let t = ClaudeCodeTarget::new(Box::new(env));
        let st = f.detect(&t, None);
        assert_eq!(st.warnings.len(), 2);
        assert!(st.warnings[0].contains("user environment variable ANTHROPIC_BASE_URL"));
        assert!(st.warnings[1].contains("system environment variable ANTHROPIC_API_KEY"));
    }
}
