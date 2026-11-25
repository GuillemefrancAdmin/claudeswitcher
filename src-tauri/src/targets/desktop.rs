//! Claude Desktop endpoint via its locally applied third-party
//! configuration (spec: claude-desktop-endpoint-config, design D6).
//!
//! Verified layout (docs/desktop-findings.md):
//! - `%LOCALAPPDATA%\Claude-3p\claude_desktop_config.json` holds
//!   `deploymentMode` (`1p` = claude.ai sign-in, `3p` = gateway).
//! - `configLibrary\<uuid>.json` entries, with `_meta.json`
//!   `{ "appliedId": "<uuid>", "entries": [{ "id", "name" }] }`.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::core::fsutil;
use crate::core::sys::PolicyReader;
use crate::core::target::{Ctx, Outcome, OutcomeKind, State, Target, TargetGroup, TargetStatus};
use crate::profile::{Profile, same_endpoint};

pub const ID: &str = "claude-desktop";
pub const ENTRY_NAME: &str = "Claude Switcher";

pub const DEPLOYMENT_MODE: &str = "deploymentMode";
pub const APPLIED_ID: &str = "appliedId";

pub const RESTART_FOLLOW_UP: &str = "Restart Claude Desktop for the change to take effect.";
pub const RUNNING_WARNING: &str =
    "Claude Desktop is running and may overwrite this change until it is restarted.";

pub const DESKTOP_URL_MESSAGE: &str = "Claude Desktop only accepts https:// gateway URLs (or http:// on localhost / 127.0.0.1). Use an https address for your gateway to switch Desktop.";

/// Claude Desktop rejects gateway URLs that are not https, except plain
/// http on a loopback host (verified: "must use https (or http on
/// loopback)"). Writing such a URL leaves Desktop in a degraded state.
pub fn desktop_accepts_url(base_url: &str) -> bool {
    let Ok(url) = url::Url::parse(base_url) else { return false };
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

/// Whether Claude Desktop is currently running (injected for tests).
pub trait DesktopProbe: Send + Sync {
    fn is_running(&self) -> bool;
}

pub struct DesktopTarget {
    policy: Box<dyn PolicyReader>,
    probe: Box<dyn DesktopProbe>,
}

/// Loaded Desktop files.
struct DesktopFiles {
    config: Map<String, Value>,
    meta: Map<String, Value>,
}

fn read_object(path: &Path, missing: Map<String, Value>) -> Result<Map<String, Value>, String> {
    let text = fsutil::read_optional(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let Some(text) = text else { return Ok(missing) };
    if text.trim().is_empty() {
        return Ok(missing);
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(format!("unrecognized Desktop config format in {}: not a JSON object", path.display())),
        Err(e) => Err(format!("could not parse {}: {e}", path.display())),
    }
}

fn serialize(map: &Map<String, Value>) -> String {
    serde_json::to_string_pretty(map).expect("JSON map serializes")
}

/// Check `_meta.json` has the shape observed in Desktop 6.x.
fn validate_meta(meta: &Map<String, Value>, path: &Path) -> Result<(), String> {
    let bad = || format!("unrecognized Desktop config format in {}", path.display());
    match meta.get("entries") {
        None => {}
        Some(Value::Array(entries)) => {
            if !entries.iter().all(|e| e.get("id").is_some_and(Value::is_string)) {
                return Err(bad());
            }
        }
        Some(_) => return Err(bad()),
    }
    match meta.get(APPLIED_ID) {
        None | Some(Value::Null) | Some(Value::String(_)) => Ok(()),
        Some(_) => Err(bad()),
    }
}

fn entry_name(meta: &Map<String, Value>, id: &str) -> Option<String> {
    meta.get("entries")?
        .as_array()?
        .iter()
        .find(|e| e.get("id").and_then(Value::as_str) == Some(id))?
        .get("name")?
        .as_str()
        .map(str::to_owned)
}

impl DesktopTarget {
    pub fn new(policy: Box<dyn PolicyReader>, probe: Box<dyn DesktopProbe>) -> Self {
        Self { policy, probe }
    }

    fn policy_values(&self) -> Vec<String> {
        self.policy.claude_policy_values()
    }

    fn installed(ctx: &Ctx) -> bool {
        ctx.paths.desktop_3p_dir().is_dir() || ctx.paths.desktop_install_markers().iter().any(|p| p.exists())
    }

    fn load(ctx: &Ctx) -> Result<DesktopFiles, String> {
        let config = read_object(&ctx.paths.desktop_config(), Map::new())?;
        let meta_path = ctx.paths.desktop_meta();
        let meta = read_object(&meta_path, Map::new())?;
        validate_meta(&meta, &meta_path)?;
        Ok(DesktopFiles { config, meta })
    }

    /// Write `contents` to `path` only if it differs; returns whether written.
    fn write_if_changed(ctx: &Ctx, path: &Path, before: Option<&Map<String, Value>>, after: &Map<String, Value>) -> Result<bool, String> {
        if before == Some(after) {
            return Ok(false);
        }
        ctx.writer
            .write(ID, path, &serialize(after))
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(true)
    }

    fn changed_outcome(&self, message: Option<&str>) -> Outcome {
        let mut o = Outcome::new(self, OutcomeKind::Changed).follow_up(RESTART_FOLLOW_UP).desktop_restart();
        if self.probe.is_running() {
            o = o.message(message.map(|m| format!("{m} {RUNNING_WARNING}")).unwrap_or_else(|| RUNNING_WARNING.into()));
        } else if let Some(m) = message {
            o = o.message(m);
        }
        o
    }

    fn skip_reason(&self, ctx: &Ctx) -> Option<Outcome> {
        if !Self::installed(ctx) {
            return Some(Outcome::new(self, OutcomeKind::Skipped).message("Not installed"));
        }
        let policy = self.policy_values();
        if !policy.is_empty() {
            return Some(
                Outcome::new(self, OutcomeKind::Skipped)
                    .message(format!("Managed by policy ({}); not modified.", policy.join(", "))),
            );
        }
        None
    }
}

impl Target for DesktopTarget {
    fn id(&self) -> String {
        ID.into()
    }

    fn label(&self) -> String {
        "Claude Desktop".into()
    }

    fn group(&self) -> TargetGroup {
        TargetGroup::Desktop
    }

    fn detect(&self, ctx: &Ctx, profile: Option<&Profile>) -> TargetStatus {
        let mut status = TargetStatus {
            id: self.id(),
            label: self.label(),
            group: self.group(),
            state: State::NotSet,
            endpoint: None,
            detail: None,
            warnings: vec![],
        };
        if !Self::installed(ctx) {
            status.state = State::NotInstalled;
            return status;
        }
        let policy = self.policy_values();
        if !policy.is_empty() {
            status.state = State::ManagedByPolicy;
            status.detail = Some(format!("Registry policy present: {}", policy.join(", ")));
            return status;
        }
        if !ctx.paths.desktop_3p_dir().is_dir() {
            // Third-party mode has never been configured: Desktop signs in
            // with claude.ai.
            status.state = State::AnthropicDefault;
            return status;
        }
        let files = match Self::load(ctx) {
            Ok(f) => f,
            Err(e) => {
                status.state = State::Error;
                status.detail = Some(e);
                return status;
            }
        };
        let applied = files.meta.get(APPLIED_ID).and_then(Value::as_str).map(str::to_owned);
        let applied_entry = applied
            .as_deref()
            .and_then(|id| read_object(&ctx.paths.desktop_entry(id), Map::new()).ok());
        status.endpoint = applied_entry
            .as_ref()
            .and_then(|e| e.get("inferenceGatewayBaseUrl"))
            .and_then(Value::as_str)
            .map(str::to_owned);

        let mode = files.config.get(DEPLOYMENT_MODE).and_then(Value::as_str);
        status.state = match mode {
            Some("1p") => {
                status.endpoint = None;
                State::AnthropicDefault
            }
            None | Some("any") => State::NotSet,
            // Desktop treats any other value (including typos) as 3p.
            Some(_) => {
                let ours = applied.is_some() && applied.as_deref() == ctx.ledger.desktop_entry_id();
                if ours {
                    match (&status.endpoint, profile) {
                        (Some(url), Some(p)) if same_endpoint(url, &p.base_url) => State::Custom,
                        _ => State::OtherEndpoint,
                    }
                } else {
                    let name = applied
                        .as_deref()
                        .map(|id| entry_name(&files.meta, id).unwrap_or_else(|| id.to_owned()));
                    status.detail = name.map(|n| format!("Applied configuration: {n}"));
                    State::OtherThirdParty
                }
            }
        };
        if let Some(v) = read_object(&ctx.paths.desktop_app_config(), Map::new())
            .ok()
            .and_then(|c| c.get("updaterLastSeenVersion").and_then(Value::as_str).map(str::to_owned))
        {
            let version = format!("Desktop {v}");
            status.detail = Some(match status.detail.take() {
                Some(d) => format!("{d} · {version}"),
                None => version,
            });
        }
        status
    }

    fn apply(&self, ctx: &mut Ctx, profile: &Profile) -> Result<Outcome, String> {
        if let Some(skip) = self.skip_reason(ctx) {
            return Ok(skip);
        }
        if !ctx.paths.desktop_3p_dir().is_dir() {
            return Ok(Outcome::new(self, OutcomeKind::Skipped).message(
                "Third-party mode has never been opened in Claude Desktop. Open Help → Troubleshooting → Enable Developer Mode, then Developer → Configure Third-Party Inference once, and switch again.",
            ));
        }
        if !desktop_accepts_url(&profile.base_url) {
            return Ok(Outcome::new(self, OutcomeKind::Skipped).message(DESKTOP_URL_MESSAGE));
        }
        let files = Self::load(ctx)?;
        let entry_id = match ctx.ledger.desktop_entry_id() {
            Some(id) => id.to_owned(),
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                ctx.ledger.set_desktop_entry_id(id.clone());
                id
            }
        };

        // 1. The switcher's library entry (unknown fields preserved).
        let entry_path = ctx.paths.desktop_entry(&entry_id);
        let entry_before = if entry_path.is_file() { Some(read_object(&entry_path, Map::new())?) } else { None };
        let mut entry = entry_before.clone().unwrap_or_default();
        entry.insert("inferenceProvider".into(), json!("gateway"));
        entry.insert("inferenceCredentialKind".into(), json!("static"));
        entry.insert("inferenceGatewayBaseUrl".into(), json!(profile.base_url));
        entry.insert("inferenceGatewayApiKey".into(), json!(profile.api_key));
        entry.insert("inferenceGatewayAuthScheme".into(), json!(profile.auth_scheme.as_str()));
        if profile.desktop_models.is_empty() {
            entry.remove("inferenceModels");
        } else {
            entry.insert("inferenceModels".into(), serde_json::to_value(&profile.desktop_models).unwrap());
        }

        // 2. _meta.json: list the entry and apply it.
        let meta_before = files.meta.clone();
        let mut meta = files.meta;
        let entries = meta.entry("entries").or_insert_with(|| json!([])).as_array_mut().expect("validated");
        match entries.iter_mut().find(|e| e.get("id").and_then(Value::as_str) == Some(entry_id.as_str())) {
            Some(e) => {
                e["name"] = json!(ENTRY_NAME);
            }
            None => entries.push(json!({ "id": entry_id, "name": ENTRY_NAME })),
        }
        let applied_before = meta.get(APPLIED_ID).cloned().filter(|v| !v.is_null());
        if applied_before.as_ref().and_then(Value::as_str) != Some(entry_id.as_str()) {
            ctx.ledger.record_original(ID, APPLIED_ID, applied_before, false, ctx.secrets)?;
            meta.insert(APPLIED_ID.into(), json!(entry_id));
        }

        // 3. deploymentMode = 3p.
        let config_before = files.config.clone();
        let mut config = files.config;
        let mode_before = config.get(DEPLOYMENT_MODE).cloned();
        if mode_before.as_ref().and_then(Value::as_str) != Some("3p") {
            ctx.ledger.record_original(ID, DEPLOYMENT_MODE, mode_before, false, ctx.secrets)?;
            config.insert(DEPLOYMENT_MODE.into(), json!("3p"));
        }

        let mut changed = false;
        changed |= Self::write_if_changed(ctx, &entry_path, entry_before.as_ref(), &entry)?;
        changed |= Self::write_if_changed(ctx, &ctx.paths.desktop_meta(), Some(&meta_before), &meta)?;
        changed |= Self::write_if_changed(ctx, &ctx.paths.desktop_config(), Some(&config_before), &config)?;

        if !changed {
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        ctx.ledger.mark_switched(ID);
        Ok(self.changed_outcome(None))
    }

    fn restore(&self, ctx: &mut Ctx) -> Result<Outcome, String> {
        if let Some(skip) = self.skip_reason(ctx) {
            return Ok(skip);
        }
        if !ctx.paths.desktop_3p_dir().is_dir() {
            ctx.ledger.clear(ID, ctx.secrets)?;
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        let files = Self::load(ctx)?;
        let originals = ctx.ledger.originals(ID, ctx.secrets)?;

        // Reinstate the entry that was applied before the first switch. The
        // switcher's own entry stays in the library for re-use.
        let meta_before = files.meta.clone();
        let mut meta = files.meta;
        if let Some(orig) = originals.as_ref().and_then(|o| o.get(APPLIED_ID)) {
            match orig {
                Some(v) => meta.insert(APPLIED_ID.into(), v.clone()),
                None => meta.remove(APPLIED_ID),
            };
        }

        let config_before = files.config.clone();
        let mut config = files.config;
        config.insert(DEPLOYMENT_MODE.into(), json!("1p"));

        let mut changed = false;
        changed |= Self::write_if_changed(ctx, &ctx.paths.desktop_meta(), Some(&meta_before), &meta)?;
        changed |= Self::write_if_changed(ctx, &ctx.paths.desktop_config(), Some(&config_before), &config)?;
        ctx.ledger.clear(ID, ctx.secrets)?;

        if !changed {
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        Ok(self.changed_outcome(None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::fsutil::SafeWriter;
    use crate::core::ledger::Ledger;
    use crate::core::paths::Paths;
    use crate::core::secrets::MemoryStore;
    use crate::core::sys::fakes::FakePolicy;
    use crate::profile::DesktopModel;
    use crate::profile::tests::sample_profile;
    use std::fs;

    struct Probe(bool);
    impl DesktopProbe for Probe {
        fn is_running(&self) -> bool {
            self.0
        }
    }

    const USER_ENTRY: &str = "f09cac12-3069-4ba0-a7e6-d6d62d38e071";
    const DEFAULT_ENTRY: &str = "042c0e0c-eeeb-474f-99ea-c44d9963c7c7";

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

        /// The layout observed on the real machine (docs/desktop-findings.md),
        /// with the user's own `claudeLiteLmm` entry applied.
        fn real_layout(self) -> Self {
            let lib = self.paths.desktop_library_dir();
            fs::create_dir_all(&lib).unwrap();
            fs::write(
                self.paths.desktop_config(),
                r#"{
  "deploymentMode": "3p",
  "coworkUserFilesPath": "C:\\Users\\me\\Claude",
  "preferences": { "sidebarMode": "chat", "coworkWebSearchEnabled": true }
}"#,
            )
            .unwrap();
            fs::write(
                self.paths.desktop_meta(),
                format!(
                    r#"{{"appliedId":"{USER_ENTRY}","entries":[{{"id":"{DEFAULT_ENTRY}","name":"Default"}},{{"id":"{USER_ENTRY}","name":"claudeLiteLmm"}}]}}"#
                ),
            )
            .unwrap();
            fs::write(lib.join(format!("{DEFAULT_ENTRY}.json")), r#"{"inferenceProvider":"gateway","inferenceCredentialKind":"interactive"}"#).unwrap();
            fs::write(
                lib.join(format!("{USER_ENTRY}.json")),
                r#"{"inferenceGatewayBaseUrl":"https://user-gateway.example","inferenceGatewayApiKey":"user-key","inferenceProvider":"gateway","inferenceCredentialKind":"static"}"#,
            )
            .unwrap();
            fs::write(self.paths.desktop_app_config(), r#"{"updaterLastSeenVersion":"6.28899.6"}"#).unwrap();
            self
        }

        fn run<R>(&mut self, f: impl FnOnce(&mut Ctx) -> R) -> R {
            let mut ctx = Ctx { paths: &self.paths, writer: &self.writer, ledger: &mut self.ledger, secrets: &self.secrets };
            f(&mut ctx)
        }

        fn json(&self, p: &Path) -> Value {
            serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
        }

        fn mode(&self) -> Value {
            self.json(&self.paths.desktop_config())[DEPLOYMENT_MODE].clone()
        }

        fn meta(&self) -> Value {
            self.json(&self.paths.desktop_meta())
        }
    }

    fn target(policy: Vec<String>, running: bool) -> DesktopTarget {
        DesktopTarget::new(Box::new(FakePolicy(policy)), Box::new(Probe(running)))
    }

    #[test]
    fn first_switch_creates_and_applies_entry() {
        let mut f = Fixture::new().real_layout();
        let t = target(vec![], false);
        let p = sample_profile();
        let o = f.run(|ctx| t.apply(ctx, &p)).unwrap();
        assert_eq!(o.kind, OutcomeKind::Changed);
        assert!(o.desktop_restart);

        let id = f.ledger.desktop_entry_id().unwrap().to_owned();
        let entry = f.json(&f.paths.desktop_entry(&id));
        assert_eq!(entry["inferenceProvider"], json!("gateway"));
        assert_eq!(entry["inferenceCredentialKind"], json!("static"));
        assert_eq!(entry["inferenceGatewayBaseUrl"], json!("https://litellm.example.com"));
        assert_eq!(entry["inferenceGatewayApiKey"], json!("sk-litellm-test-key"));
        assert_eq!(entry["inferenceGatewayAuthScheme"], json!("bearer"));
        assert!(entry.get("inferenceModels").is_none(), "omitted so Desktop discovers models");

        let meta = f.meta();
        assert_eq!(meta[APPLIED_ID], json!(id));
        assert_eq!(meta["entries"].as_array().unwrap().len(), 3);
        assert_eq!(f.mode(), json!("3p"));
        // Other config keys preserved.
        assert_eq!(f.json(&f.paths.desktop_config())["preferences"]["sidebarMode"], json!("chat"));
        assert_eq!(f.run(|ctx| t.detect(ctx, Some(&p))).state, State::Custom);
    }

    #[test]
    fn other_library_entries_untouched() {
        let mut f = Fixture::new().real_layout();
        let lib = f.paths.desktop_library_dir();
        let user_before = fs::read(lib.join(format!("{USER_ENTRY}.json"))).unwrap();
        let default_before = fs::read(lib.join(format!("{DEFAULT_ENTRY}.json"))).unwrap();
        let t = target(vec![], false);
        f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        f.run(|ctx| t.restore(ctx)).unwrap();
        assert_eq!(fs::read(lib.join(format!("{USER_ENTRY}.json"))).unwrap(), user_before);
        assert_eq!(fs::read(lib.join(format!("{DEFAULT_ENTRY}.json"))).unwrap(), default_before);
        let names: Vec<_> = f.meta()["entries"].as_array().unwrap().iter().map(|e| e["name"].clone()).collect();
        assert_eq!(names, vec![json!("Default"), json!("claudeLiteLmm"), json!(ENTRY_NAME)]);
    }

    #[test]
    fn repeat_switch_updates_entry_in_place() {
        let mut f = Fixture::new().real_layout();
        let t = target(vec![], false);
        let mut p = sample_profile();
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        let id = f.ledger.desktop_entry_id().unwrap().to_owned();
        assert_eq!(f.run(|ctx| t.apply(ctx, &p)).unwrap().kind, OutcomeKind::AlreadyInState);

        p.base_url = "https://new-gateway.example".into();
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        assert_eq!(f.ledger.desktop_entry_id(), Some(id.as_str()));
        assert_eq!(f.meta()["entries"].as_array().unwrap().len(), 3, "no duplicate entry");
        assert_eq!(f.json(&f.paths.desktop_entry(&id))["inferenceGatewayBaseUrl"], json!("https://new-gateway.example"));
    }

    #[test]
    fn desktop_models_written() {
        let mut f = Fixture::new().real_layout();
        let t = target(vec![], false);
        let mut p = sample_profile();
        p.desktop_models = vec![DesktopModel { name: "claude-complex-local".into(), behaves_as: Some("claude-sonnet-5".into()) }];
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        let id = f.ledger.desktop_entry_id().unwrap().to_owned();
        assert_eq!(
            f.json(&f.paths.desktop_entry(&id))["inferenceModels"],
            json!([{ "name": "claude-complex-local", "behavesAs": "claude-sonnet-5" }])
        );
    }

    #[test]
    fn restore_sets_1p_and_reinstates_user_entry() {
        let mut f = Fixture::new().real_layout();
        let t = target(vec![], false);
        let p = sample_profile();
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        let id = f.ledger.desktop_entry_id().unwrap().to_owned();

        let o = f.run(|ctx| t.restore(ctx)).unwrap();
        assert_eq!(o.kind, OutcomeKind::Changed);
        assert!(o.desktop_restart);
        assert_eq!(f.mode(), json!("1p"));
        assert_eq!(f.meta()[APPLIED_ID], json!(USER_ENTRY));
        assert!(f.paths.desktop_entry(&id).is_file(), "switcher entry kept for re-use");
        assert_eq!(f.ledger.desktop_entry_id(), Some(id.as_str()), "entry id kept across restore");
        assert_eq!(f.run(|ctx| t.detect(ctx, Some(&p))).state, State::AnthropicDefault);

        // Switching again reuses the same entry.
        f.run(|ctx| t.apply(ctx, &p)).unwrap();
        assert_eq!(f.meta()[APPLIED_ID], json!(id));
        assert_eq!(f.meta()["entries"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn restore_without_ledger_sets_1p_and_leaves_applied_id() {
        let mut f = Fixture::new().real_layout();
        let t = target(vec![], false);
        f.run(|ctx| t.restore(ctx)).unwrap();
        assert_eq!(f.mode(), json!("1p"));
        assert_eq!(f.meta()[APPLIED_ID], json!(USER_ENTRY));
    }

    #[test]
    fn policy_blocks_all_changes() {
        let mut f = Fixture::new().real_layout();
        let config_before = fs::read(f.paths.desktop_config()).unwrap();
        let meta_before = fs::read(f.paths.desktop_meta()).unwrap();
        let t = target(vec!["HKLM:deploymentMode".into()], false);

        for o in [f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap(), f.run(|ctx| t.restore(ctx)).unwrap()] {
            assert_eq!(o.kind, OutcomeKind::Skipped);
            assert!(o.message.unwrap().contains("Managed by policy"));
        }
        assert_eq!(fs::read(f.paths.desktop_config()).unwrap(), config_before);
        assert_eq!(fs::read(f.paths.desktop_meta()).unwrap(), meta_before);
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::ManagedByPolicy);
    }

    #[test]
    fn not_installed_is_skipped() {
        let mut f = Fixture::new();
        let t = target(vec![], false);
        let o = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        assert_eq!((o.kind, o.message.as_deref()), (OutcomeKind::Skipped, Some("Not installed")));
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::NotInstalled);
    }

    #[test]
    fn installed_but_3p_never_opened() {
        let mut f = Fixture::new();
        fs::create_dir_all(f.paths.local_appdata.join("AnthropicClaude")).unwrap();
        let t = target(vec![], false);
        let o = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        assert_eq!(o.kind, OutcomeKind::Skipped);
        assert!(o.message.unwrap().contains("Configure Third-Party Inference"));
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::AnthropicDefault);
        assert_eq!(f.run(|ctx| t.restore(ctx)).unwrap().kind, OutcomeKind::AlreadyInState);
    }

    #[test]
    fn unrecognized_meta_shape_fails_without_writing() {
        let mut f = Fixture::new().real_layout();
        fs::write(f.paths.desktop_meta(), r#"{"appliedId":42,"entries":"nope"}"#).unwrap();
        let config_before = fs::read(f.paths.desktop_config()).unwrap();
        let t = target(vec![], false);
        let err = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap_err();
        assert!(err.contains("unrecognized Desktop config format"), "{err}");
        assert_eq!(fs::read(f.paths.desktop_config()).unwrap(), config_before);
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::Error);
    }

    #[test]
    fn detect_statuses() {
        let mut f = Fixture::new().real_layout();
        let t = target(vec![], false);
        // The user's own entry applied in 3p.
        let st = f.run(|ctx| t.detect(ctx, Some(&sample_profile())));
        assert_eq!(st.state, State::OtherThirdParty);
        assert!(st.detail.as_deref().unwrap().contains("claudeLiteLmm"), "{:?}", st.detail);
        assert!(st.detail.as_deref().unwrap().contains("6.28899.6"));
        assert_eq!(st.endpoint.as_deref(), Some("https://user-gateway.example"));

        for (mode, state) in [(Some("any"), State::NotSet), (None, State::NotSet), (Some("1p"), State::AnthropicDefault)] {
            let mut cfg: Map<String, Value> = serde_json::from_str(&fs::read_to_string(f.paths.desktop_config()).unwrap()).unwrap();
            match mode {
                Some(m) => cfg.insert(DEPLOYMENT_MODE.into(), json!(m)),
                None => cfg.remove(DEPLOYMENT_MODE),
            };
            fs::write(f.paths.desktop_config(), serde_json::to_string(&cfg).unwrap()).unwrap();
            assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, state, "mode {mode:?}");
        }
    }

    #[test]
    fn non_loopback_http_url_skipped_without_writing() {
        assert!(desktop_accepts_url("https://gw.example"));
        assert!(desktop_accepts_url("http://localhost:4000"));
        assert!(desktop_accepts_url("http://127.0.0.1:4000"));
        assert!(desktop_accepts_url("http://[::1]:4000"));
        assert!(!desktop_accepts_url("http://localaitools:4000"));
        assert!(!desktop_accepts_url("http://10.0.0.5:4000"));

        let mut f = Fixture::new().real_layout();
        let meta_before = fs::read(f.paths.desktop_meta()).unwrap();
        let t = target(vec![], false);
        let mut p = sample_profile();
        p.base_url = "http://localaitools:4000".into();
        let o = f.run(|ctx| t.apply(ctx, &p)).unwrap();
        assert_eq!(o.kind, OutcomeKind::Skipped);
        assert!(o.message.unwrap().contains("https://"));
        assert_eq!(fs::read(f.paths.desktop_meta()).unwrap(), meta_before);
    }

    #[test]
    fn running_desktop_warns_on_change() {
        let mut f = Fixture::new().real_layout();
        let t = target(vec![], true);
        let o = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        assert!(o.desktop_restart);
        assert_eq!(o.message.as_deref(), Some(RUNNING_WARNING));
    }
}
