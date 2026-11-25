//! Target adapter trait and orchestrator (design D2).

use serde::Serialize;

use super::fsutil::SafeWriter;
use super::ledger::Ledger;
use super::paths::Paths;
use super::secrets::SecretStore;
use crate::profile::Profile;

/// Which client family a target belongs to (used for grouping in the UI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TargetGroup {
    ClaudeCode,
    VsCode,
    Desktop,
}

/// Detected state of one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    AnthropicDefault,
    Custom,
    /// Points at an endpoint other than the saved profile.
    OtherEndpoint,
    /// Desktop: a third-party config other than the switcher's is applied.
    OtherThirdParty,
    /// Desktop: `deploymentMode` unset or `any` (the launch chooser).
    NotSet,
    NotInstalled,
    ManagedByPolicy,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetStatus {
    pub id: String,
    pub label: String,
    pub group: TargetGroup,
    pub state: State,
    /// Endpoint the target currently points to, when known.
    pub endpoint: Option<String>,
    /// Extra human-readable information (e.g. the applied Desktop entry).
    pub detail: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutcomeKind {
    Changed,
    AlreadyInState,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub id: String,
    pub label: String,
    pub kind: OutcomeKind,
    pub message: Option<String>,
    /// What the user must do for the change to take effect.
    pub follow_up: Option<String>,
    /// Claude Desktop configuration changed; offer a restart.
    pub desktop_restart: bool,
}

impl Outcome {
    pub fn new(target: &dyn Target, kind: OutcomeKind) -> Self {
        Self {
            id: target.id(),
            label: target.label(),
            kind,
            message: None,
            follow_up: None,
            desktop_restart: false,
        }
    }

    pub fn message(mut self, m: impl Into<String>) -> Self {
        self.message = Some(m.into());
        self
    }

    pub fn follow_up(mut self, f: impl Into<String>) -> Self {
        self.follow_up = Some(f.into());
        self
    }

    pub fn desktop_restart(mut self) -> Self {
        self.desktop_restart = true;
        self
    }
}

/// Shared services handed to adapters for one operation.
pub struct Ctx<'a> {
    pub paths: &'a Paths,
    pub writer: &'a SafeWriter,
    pub ledger: &'a mut Ledger,
    pub secrets: &'a dyn SecretStore,
}

pub trait Target: Send + Sync {
    /// Stable identifier, used for target selection and backup folders.
    fn id(&self) -> String;
    fn label(&self) -> String;
    fn group(&self) -> TargetGroup;
    /// Derive the current state from disk. Never writes.
    fn detect(&self, ctx: &Ctx, profile: Option<&Profile>) -> TargetStatus;
    /// Point the target at the custom endpoint.
    fn apply(&self, ctx: &mut Ctx, profile: &Profile) -> Result<Outcome, String>;
    /// Return the target to Anthropic's default.
    fn restore(&self, ctx: &mut Ctx) -> Result<Outcome, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Apply,
    Restore,
}

/// Run `op` on every target in order. Disabled targets are reported as
/// skipped; an adapter error becomes a `Failed` outcome and never stops the
/// remaining targets.
pub fn run_all(
    targets: &[&dyn Target],
    is_enabled: impl Fn(&str) -> bool,
    op: Operation,
    ctx: &mut Ctx,
    profile: Option<&Profile>,
) -> Vec<Outcome> {
    let mut outcomes = Vec::with_capacity(targets.len());
    for &target in targets {
        if !is_enabled(&target.id()) {
            outcomes.push(Outcome::new(target, OutcomeKind::Skipped).message("Disabled"));
            continue;
        }
        let snapshot = ctx.ledger.snapshot();
        let result = match (op, profile) {
            (Operation::Apply, Some(p)) => target.apply(ctx, p),
            (Operation::Apply, None) => Err("no endpoint profile is saved".to_owned()),
            (Operation::Restore, _) => target.restore(ctx),
        };
        let outcome = match result {
            Ok(o) => o,
            Err(e) => {
                // Undo any ledger bookkeeping for a target whose write failed.
                ctx.ledger.rollback(snapshot);
                log::warn!("{} failed: {e}", target.id());
                Outcome::new(target, OutcomeKind::Failed).message(e)
            }
        };
        outcomes.push(outcome);
    }
    if let Err(e) = ctx.ledger.save() {
        log::error!("saving ledger: {e}");
        outcomes.push(Outcome {
            id: "ledger".into(),
            label: "Switcher state".into(),
            kind: OutcomeKind::Failed,
            message: Some(e),
            follow_up: None,
            desktop_restart: false,
        });
    }
    outcomes
}

#[cfg(test)]
pub mod testing {
    //! Fake adapters for orchestrator and command tests.
    use super::*;
    use std::sync::Mutex;

    pub struct FakeTarget {
        pub id: &'static str,
        pub fail: bool,
        pub calls: Mutex<Vec<&'static str>>,
    }

    impl FakeTarget {
        pub fn new(id: &'static str, fail: bool) -> Self {
            Self { id, fail, calls: Mutex::new(Vec::new()) }
        }
    }

    impl Target for FakeTarget {
        fn id(&self) -> String {
            self.id.into()
        }
        fn label(&self) -> String {
            self.id.into()
        }
        fn group(&self) -> TargetGroup {
            TargetGroup::ClaudeCode
        }
        fn detect(&self, _ctx: &Ctx, _p: Option<&Profile>) -> TargetStatus {
            TargetStatus {
                id: self.id(),
                label: self.label(),
                group: self.group(),
                state: State::AnthropicDefault,
                endpoint: None,
                detail: None,
                warnings: vec![],
            }
        }
        fn apply(&self, ctx: &mut Ctx, _p: &Profile) -> Result<Outcome, String> {
            self.calls.lock().unwrap().push("apply");
            ctx.ledger.mark_switched(self.id);
            if self.fail {
                return Err("boom".into());
            }
            Ok(Outcome::new(self, OutcomeKind::Changed))
        }
        fn restore(&self, _ctx: &mut Ctx) -> Result<Outcome, String> {
            self.calls.lock().unwrap().push("restore");
            if self.fail {
                return Err("boom".into());
            }
            Ok(Outcome::new(self, OutcomeKind::Changed))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::FakeTarget;
    use super::*;
    use crate::core::secrets::MemoryStore;
    use crate::profile::tests::sample_profile;

    #[test]
    fn failure_in_one_target_does_not_stop_others() {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(t.path());
        let writer = SafeWriter::new(paths.backups_dir());
        let mut ledger = Ledger::load(&paths.app_state()).unwrap();
        let secrets = MemoryStore::new();
        let mut ctx = Ctx { paths: &paths, writer: &writer, ledger: &mut ledger, secrets: &secrets };

        let (a, b, c, d) =
            (FakeTarget::new("a", false), FakeTarget::new("b", true), FakeTarget::new("c", false), FakeTarget::new("d", false));
        let targets: Vec<&dyn Target> = vec![&a, &b, &c, &d];
        let profile = sample_profile();
        let out = run_all(&targets, |id| id != "d", Operation::Apply, &mut ctx, Some(&profile));

        let kinds: Vec<_> = out.iter().map(|o| (o.id.as_str(), o.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                ("a", OutcomeKind::Changed),
                ("b", OutcomeKind::Failed),
                ("c", OutcomeKind::Changed),
                ("d", OutcomeKind::Skipped),
            ]
        );
        assert_eq!(out[1].message.as_deref(), Some("boom"));
        // The failing target's ledger bookkeeping was rolled back.
        assert!(ledger.is_switched("a"));
        assert!(!ledger.is_switched("b"));
        assert!(ledger.is_switched("c"));
    }

    #[test]
    fn apply_without_profile_fails_every_enabled_target() {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(t.path());
        let writer = SafeWriter::new(paths.backups_dir());
        let mut ledger = Ledger::load(&paths.app_state()).unwrap();
        let secrets = MemoryStore::new();
        let mut ctx = Ctx { paths: &paths, writer: &writer, ledger: &mut ledger, secrets: &secrets };
        let a = FakeTarget::new("a", false);
        let targets: Vec<&dyn Target> = vec![&a];
        let out = run_all(&targets, |_| true, Operation::Apply, &mut ctx, None);
        assert_eq!(out[0].kind, OutcomeKind::Failed);
    }
}
