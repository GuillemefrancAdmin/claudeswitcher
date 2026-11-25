//! Application service: the operations behind every UI command and tray
//! action. Tauri commands are thin wrappers around this (see `commands.rs`),
//! so the logic is testable with fake adapters.

use std::sync::Mutex;

use serde::Serialize;

use crate::core::fsutil::SafeWriter;
use crate::core::ledger::Ledger;
use crate::core::paths::{EDITORS, Paths};
use crate::core::redact::RedactingLogger;
use crate::core::secrets::SecretStore;
use crate::core::sys::WindowsRegistry;
use crate::core::target::{Ctx, Operation, Outcome, OutcomeKind, State, Target, TargetGroup, TargetStatus, run_all};
use crate::profile::{
    AppSettings, AuthScheme, ClaudeCodeModels, DesktopModel, Profile, ProfileInput, ProfileStore, SaveResult, TEST_TIMEOUT,
    TestResult, normalize_base_url, test_connection,
};
use crate::targets::claude_code::ClaudeCodeTarget;
use crate::targets::desktop::{self, DesktopTarget};
use crate::targets::desktop_process::{self, SystemProbe};
use crate::targets::vscode::VsCodeTarget;

/// Overall state shown by the tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Overall {
    Anthropic,
    Custom,
    Mixed,
}

/// Profile as shown in the form (never includes the key itself).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub base_url: String,
    pub has_key: bool,
    pub auth_scheme: AuthScheme,
    pub claude_code_models: ClaudeCodeModels,
    pub desktop_models: Vec<DesktopModel>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRow {
    #[serde(flatten)]
    pub status: TargetStatus,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    pub profile: Option<ProfileView>,
    /// A complete profile (valid URL + key) is saved.
    pub can_switch: bool,
    pub targets: Vec<TargetRow>,
    pub overall: Overall,
    pub tooltip: String,
    pub backups_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationReport {
    pub operation: &'static str,
    pub outcomes: Vec<Outcome>,
    /// De-duplicated follow-up actions for the user.
    pub follow_ups: Vec<String>,
    /// Desktop config changed while Desktop is running: ask to restart.
    pub offer_desktop_restart: bool,
}

pub struct Service {
    paths: Paths,
    secrets: Box<dyn SecretStore>,
    targets: Vec<Box<dyn Target>>,
    logger: Option<&'static RedactingLogger>,
    /// Serializes operations that write files.
    op_lock: Mutex<Option<Operation>>,
    desktop_running: Box<dyn Fn() -> bool + Send + Sync>,
    /// Sandbox mode (CLAUDE_SWITCHER_ROOT): never touch real processes.
    sandbox: bool,
}

/// The production set of targets: Claude Code, each VS Code-family editor,
/// Claude Desktop.
/// In sandbox mode the Desktop adapter never inspects real processes.
pub fn default_targets(sandbox: bool) -> Vec<Box<dyn Target>> {
    let mut targets: Vec<Box<dyn Target>> = vec![Box::new(ClaudeCodeTarget::new(Box::new(WindowsRegistry)))];
    for editor in EDITORS {
        targets.push(Box::new(VsCodeTarget::new(editor.clone())));
    }
    let probe: Box<dyn desktop::DesktopProbe> = if sandbox { Box::new(NotRunning) } else { Box::new(SystemProbe) };
    targets.push(Box::new(DesktopTarget::new(Box::new(WindowsRegistry), probe)));
    targets
}

struct NotRunning;

impl desktop::DesktopProbe for NotRunning {
    fn is_running(&self) -> bool {
        false
    }
}

fn state_label(s: State) -> &'static str {
    match s {
        State::AnthropicDefault => "Anthropic default",
        State::Custom => "Custom endpoint",
        State::OtherEndpoint => "Other endpoint",
        State::OtherThirdParty => "Other third-party config",
        State::NotSet => "Not set (chooser)",
        State::NotInstalled => "Not installed",
        State::ManagedByPolicy => "Managed by policy",
        State::Error => "Error",
    }
}

/// Overall state over enabled targets that the switcher can change.
pub fn overall(rows: &[TargetRow]) -> Overall {
    let relevant: Vec<State> = rows
        .iter()
        .filter(|r| r.enabled && !matches!(r.status.state, State::NotInstalled | State::ManagedByPolicy))
        .map(|r| r.status.state)
        .collect();
    if relevant.iter().all(|s| *s == State::AnthropicDefault) {
        Overall::Anthropic
    } else if relevant.iter().all(|s| *s == State::Custom) {
        Overall::Custom
    } else {
        Overall::Mixed
    }
}

fn tooltip(overall: Overall, rows: &[TargetRow]) -> String {
    let head = match overall {
        Overall::Anthropic => "Claude Switcher: Anthropic default",
        Overall::Custom => "Claude Switcher: custom endpoint",
        Overall::Mixed => "Claude Switcher: mixed",
    };
    let mut lines = vec![head.to_owned()];
    for r in rows.iter().filter(|r| r.status.state != State::NotInstalled) {
        let short = match r.status.group {
            TargetGroup::ClaudeCode => "Claude Code".to_owned(),
            TargetGroup::VsCode => r.status.label.replace(" extension login prompt", ""),
            TargetGroup::Desktop => "Desktop".to_owned(),
        };
        lines.push(format!("{short}: {}", state_label(r.status.state)));
    }
    // Windows truncates tray tooltips at 127 characters.
    let mut text = lines.join("\n");
    if text.chars().count() > 127 {
        text = text.chars().take(124).collect::<String>() + "...";
    }
    text
}

impl Service {
    pub fn new(
        paths: Paths,
        secrets: Box<dyn SecretStore>,
        targets: Vec<Box<dyn Target>>,
        logger: Option<&'static RedactingLogger>,
    ) -> Self {
        let svc = Self {
            paths,
            secrets,
            targets,
            logger,
            op_lock: Mutex::new(None),
            desktop_running: Box::new(|| !desktop_process::desktop_processes().is_empty()),
            sandbox: false,
        };
        svc.refresh_redaction();
        svc
    }

    /// Sandbox mode: Desktop is reported as not running and restart is
    /// refused, so a test run never affects the real Claude Desktop.
    pub fn sandboxed(mut self) -> Self {
        self.sandbox = true;
        self.desktop_running = Box::new(|| false);
        self
    }

    #[cfg(test)]
    pub fn with_desktop_probe(mut self, f: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.desktop_running = Box::new(f);
        self
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    fn store(&self) -> ProfileStore<'_> {
        ProfileStore::new(&self.paths.app_settings(), self.secrets.as_ref())
    }

    fn settings(&self) -> AppSettings {
        self.store().load_settings().unwrap_or_else(|e| {
            log::error!("{e}");
            AppSettings::default()
        })
    }

    fn refresh_redaction(&self) {
        if let Some(logger) = self.logger {
            let key = self.store().api_key().ok().flatten();
            logger.set_secrets(key.into_iter().collect());
        }
    }

    fn profile(&self) -> Result<Option<Profile>, String> {
        self.store().load()
    }

    pub fn get_status(&self) -> Result<StatusReport, String> {
        let settings = self.settings();
        let profile = self.profile()?;
        let has_key = self.store().api_key()?.is_some();
        let view = settings.profile.as_ref().map(|p| ProfileView {
            base_url: p.base_url.clone(),
            has_key,
            auth_scheme: p.auth_scheme,
            claude_code_models: p.claude_code_models.clone(),
            desktop_models: p.desktop_models.clone(),
            warnings: normalize_base_url(&p.base_url).map(|n| n.warnings).unwrap_or_default(),
        });

        let mut ledger = Ledger::load(&self.paths.app_state())?;
        let writer = SafeWriter::new(self.paths.backups_dir());
        let ctx = Ctx { paths: &self.paths, writer: &writer, ledger: &mut ledger, secrets: self.secrets.as_ref() };
        let rows: Vec<TargetRow> = self
            .targets
            .iter()
            .map(|t| TargetRow { enabled: settings.is_enabled(&t.id()), status: t.detect(&ctx, profile.as_ref()) })
            .collect();
        let overall = overall(&rows);
        Ok(StatusReport {
            profile: view,
            can_switch: profile.is_some(),
            tooltip: tooltip(overall, &rows),
            targets: rows,
            overall,
            backups_dir: self.paths.backups_dir().display().to_string(),
        })
    }

    pub fn save_profile(&self, input: ProfileInput) -> Result<SaveResult, String> {
        let _guard = self.op_lock.lock().map_err(|e| e.to_string())?;
        let res = self.store().save(input)?;
        self.refresh_redaction();
        log::info!("profile saved for {}", res.base_url);
        Ok(res)
    }

    /// Test the endpoint from the form; a missing key falls back to the
    /// stored one.
    pub async fn test_connection(&self, input: ProfileInput) -> Result<TestResult, String> {
        let url = normalize_base_url(&input.base_url)?.url;
        let key = match input.api_key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()) {
            Some(k) => k,
            None => self.store().api_key()?.ok_or("Enter the API key or token to test.")?,
        };
        let result = test_connection(&url, &key, input.auth_scheme, TEST_TIMEOUT).await;
        log::info!("connection test to {url}: {result:?}");
        Ok(result)
    }

    pub fn set_target_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        let _guard = self.op_lock.lock().map_err(|e| e.to_string())?;
        let store = self.store();
        let mut settings = store.load_settings()?;
        settings.targets_enabled.insert(id.to_owned(), enabled);
        store.save_settings(&settings)
    }

    fn run(&self, op: Operation, only: Option<&str>) -> Result<Vec<Outcome>, String> {
        let settings = self.settings();
        let profile = self.profile()?;
        if op == Operation::Apply && profile.is_none() {
            return Err("Save a complete endpoint profile (URL and API key) first.".into());
        }
        let mut ledger = Ledger::load(&self.paths.app_state())?;
        let writer = SafeWriter::new(self.paths.backups_dir());
        let mut ctx = Ctx { paths: &self.paths, writer: &writer, ledger: &mut ledger, secrets: self.secrets.as_ref() };
        let targets: Vec<&dyn Target> =
            self.targets.iter().map(|t| t.as_ref()).filter(|t| only.is_none_or(|id| t.id() == id)).collect();
        let outcomes = run_all(&targets, |id| settings.is_enabled(id), op, &mut ctx, profile.as_ref());
        for o in &outcomes {
            log::info!("{op:?} {}: {:?} {}", o.id, o.kind, o.message.as_deref().unwrap_or(""));
        }
        Ok(outcomes)
    }

    fn report(&self, op: Operation, outcomes: Vec<Outcome>) -> OperationReport {
        let mut follow_ups: Vec<String> = Vec::new();
        for f in outcomes.iter().filter(|o| o.kind == OutcomeKind::Changed).filter_map(|o| o.follow_up.clone()) {
            if !follow_ups.contains(&f) {
                follow_ups.push(f);
            }
        }
        let desktop_changed = outcomes.iter().any(|o| o.desktop_restart && o.kind == OutcomeKind::Changed);
        OperationReport {
            operation: match op {
                Operation::Apply => "apply",
                Operation::Restore => "restore",
            },
            outcomes,
            follow_ups,
            offer_desktop_restart: desktop_changed && (self.desktop_running)(),
        }
    }

    pub fn switch_to_custom(&self) -> Result<OperationReport, String> {
        let mut last = self.op_lock.lock().map_err(|e| e.to_string())?;
        let outcomes = self.run(Operation::Apply, None)?;
        *last = Some(Operation::Apply);
        Ok(self.report(Operation::Apply, outcomes))
    }

    pub fn restore_default(&self) -> Result<OperationReport, String> {
        let mut last = self.op_lock.lock().map_err(|e| e.to_string())?;
        let outcomes = self.run(Operation::Restore, None)?;
        *last = Some(Operation::Restore);
        Ok(self.report(Operation::Restore, outcomes))
    }

    /// Restart Claude Desktop after the user confirmed: stop it, write the
    /// last Desktop change again (a running Desktop may have overwritten
    /// it), then relaunch.
    pub fn restart_desktop(&self) -> Result<Vec<Outcome>, String> {
        if self.sandbox {
            return Err("Desktop restart is disabled in sandbox mode.".into());
        }
        let last = self.op_lock.lock().map_err(|e| e.to_string())?;
        let running = desktop_process::desktop_processes();
        let launcher = desktop_process::find_launcher(&self.paths, &running)
            .ok_or("Could not find how to start Claude Desktop; start it manually.")?;
        log::info!("restarting Claude Desktop via {launcher:?}");
        desktop_process::stop(desktop_process::CLOSE_TIMEOUT)?;
        let outcomes = match *last {
            Some(op) => self.run(op, Some(desktop::ID))?,
            None => Vec::new(),
        };
        desktop_process::launch(&launcher)?;
        Ok(outcomes)
    }

    pub fn desktop_running(&self) -> bool {
        (self.desktop_running)()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::secrets::MemoryStore;
    use crate::core::target::testing::FakeTarget;

    fn service(targets: Vec<Box<dyn Target>>) -> (tempfile::TempDir, Service) {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(t.path());
        let svc = Service::new(paths, Box::new(MemoryStore::new()), targets, None).with_desktop_probe(|| false);
        (t, svc)
    }

    fn input() -> ProfileInput {
        ProfileInput { base_url: "http://localhost:4000/v1".into(), api_key: Some("sk-local-1234".into()), ..Default::default() }
    }

    #[test]
    fn status_without_profile_cannot_switch() {
        let (_t, svc) = service(vec![Box::new(FakeTarget::new("a", false))]);
        let st = svc.get_status().unwrap();
        assert!(!st.can_switch);
        assert!(st.profile.is_none());
        assert_eq!(st.overall, Overall::Anthropic);
        assert!(svc.switch_to_custom().is_err(), "apply refused without a profile");
    }

    #[test]
    fn save_profile_then_status_and_switch() {
        let (_t, svc) = service(vec![Box::new(FakeTarget::new("a", false)), Box::new(FakeTarget::new("b", true))]);
        let res = svc.save_profile(input()).unwrap();
        assert_eq!(res.base_url, "http://localhost:4000");
        let st = svc.get_status().unwrap();
        assert!(st.can_switch);
        let view = st.profile.unwrap();
        assert!(view.has_key);
        assert_eq!(view.base_url, "http://localhost:4000");

        let rep = svc.switch_to_custom().unwrap();
        assert_eq!(rep.operation, "apply");
        let kinds: Vec<_> = rep.outcomes.iter().map(|o| o.kind).collect();
        assert_eq!(kinds, vec![OutcomeKind::Changed, OutcomeKind::Failed]);
        assert!(!rep.offer_desktop_restart);

        let rep = svc.restore_default().unwrap();
        assert_eq!(rep.operation, "restore");
    }

    #[test]
    fn disabled_target_skipped_and_persisted() {
        let (_t, svc) = service(vec![Box::new(FakeTarget::new("a", false)), Box::new(FakeTarget::new("b", false))]);
        svc.save_profile(input()).unwrap();
        svc.set_target_enabled("b", false).unwrap();
        let st = svc.get_status().unwrap();
        assert!(!st.targets.iter().find(|r| r.status.id == "b").unwrap().enabled);
        let rep = svc.switch_to_custom().unwrap();
        assert_eq!(rep.outcomes[1].kind, OutcomeKind::Skipped);
    }

    #[tokio::test]
    async fn test_connection_requires_key() {
        let (_t, svc) = service(vec![]);
        let err = svc
            .test_connection(ProfileInput { base_url: "http://127.0.0.1:1".into(), ..Default::default() })
            .await
            .unwrap_err();
        assert!(err.contains("API key"));
        assert!(svc.test_connection(ProfileInput { base_url: "nope".into(), ..Default::default() }).await.is_err());
    }

    fn row(state: State, enabled: bool) -> TargetRow {
        TargetRow {
            enabled,
            status: TargetStatus {
                id: "x".into(),
                label: "x".into(),
                group: TargetGroup::ClaudeCode,
                state,
                endpoint: None,
                detail: None,
                warnings: vec![],
            },
        }
    }

    #[test]
    fn overall_state() {
        assert_eq!(overall(&[row(State::Custom, true), row(State::NotInstalled, true)]), Overall::Custom);
        assert_eq!(overall(&[row(State::Custom, true), row(State::AnthropicDefault, true)]), Overall::Mixed);
        assert_eq!(overall(&[row(State::Custom, true), row(State::AnthropicDefault, false)]), Overall::Custom);
        assert_eq!(overall(&[row(State::AnthropicDefault, true), row(State::ManagedByPolicy, true)]), Overall::Anthropic);
        assert_eq!(overall(&[row(State::OtherThirdParty, true)]), Overall::Mixed);
    }

    #[test]
    fn report_dedups_follow_ups() {
        let (_t, svc) = service(vec![]);
        let mk = |id: &str, kind, f: &str| Outcome {
            id: id.into(),
            label: id.into(),
            kind,
            message: None,
            follow_up: Some(f.into()),
            desktop_restart: false,
        };
        let rep = svc.report(
            Operation::Apply,
            vec![mk("a", OutcomeKind::Changed, "x"), mk("b", OutcomeKind::Changed, "x"), mk("c", OutcomeKind::AlreadyInState, "y")],
        );
        assert_eq!(rep.follow_ups, vec!["x".to_owned()]);
    }
}
