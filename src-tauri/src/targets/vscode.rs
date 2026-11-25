//! VS Code-family user settings: `claudeCode.disableLoginPrompt`
//! (spec: claude-code-endpoint-config). Files are JSONC, edited through a
//! concrete syntax tree so comments and formatting survive (design D4).

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstInputValue, CstObject, CstRootNode};
use serde_json::Value;

use crate::core::fsutil;
use crate::core::paths::Editor;
use crate::core::target::{Ctx, Outcome, OutcomeKind, State, Target, TargetGroup, TargetStatus};
use crate::profile::Profile;

pub const LOGIN_PROMPT_KEY: &str = "claudeCode.disableLoginPrompt";

pub struct VsCodeTarget {
    editor: Editor,
}

impl VsCodeTarget {
    pub fn new(editor: Editor) -> Self {
        Self { editor }
    }

    fn installed(&self, ctx: &Ctx) -> bool {
        ctx.paths.editor_user_dir(&self.editor).is_dir()
    }

    fn follow_up(&self) -> String {
        format!(
            "Reload {} windows (Developer: Reload Window) so the Claude Code extension picks up the change.",
            self.editor.name
        )
    }
}

fn parse(text: &str, path: &std::path::Path) -> Result<CstRootNode, String> {
    CstRootNode::parse(text, &ParseOptions::default()).map_err(|e| format!("could not parse {}: {e}", path.display()))
}

/// Root object of the settings file, creating `{}` for an empty document.
fn root_object(root: &CstRootNode, path: &std::path::Path) -> Result<CstObject, String> {
    if root.value().is_none() {
        return Ok(root.object_value_or_set());
    }
    root.object_value()
        .ok_or_else(|| format!("could not parse {}: the top level is not an object", path.display()))
}

/// Current value of the managed property as JSON.
fn current_value(obj: &CstObject) -> Option<Value> {
    let prop = obj.get(LOGIN_PROMPT_KEY)?;
    let node = prop.value()?;
    if let Some(b) = node.as_boolean_lit() {
        return Some(Value::Bool(b.value()));
    }
    // Any other literal: keep its JSON form when possible, raw text otherwise.
    let raw = node.to_string();
    Some(serde_json::from_str(&raw).unwrap_or(Value::String(raw)))
}

fn to_input(v: &Value) -> CstInputValue {
    match v {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(*b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s.clone()),
        Value::Array(a) => CstInputValue::Array(a.iter().map(to_input).collect()),
        Value::Object(o) => CstInputValue::Object(o.iter().map(|(k, v)| (k.clone(), to_input(v))).collect()),
    }
}

fn set_value(obj: &CstObject, value: Option<&Value>) {
    match (obj.get(LOGIN_PROMPT_KEY), value) {
        (Some(prop), Some(v)) => prop.set_value(to_input(v)),
        (Some(prop), None) => prop.remove(),
        (None, Some(v)) => {
            obj.append(LOGIN_PROMPT_KEY, to_input(v));
        }
        (None, None) => {}
    }
}

impl Target for VsCodeTarget {
    fn id(&self) -> String {
        format!("vscode:{}", self.editor.dir_name)
    }

    fn label(&self) -> String {
        format!("{} extension login prompt", self.editor.name)
    }

    fn group(&self) -> TargetGroup {
        TargetGroup::VsCode
    }

    fn detect(&self, ctx: &Ctx, _profile: Option<&Profile>) -> TargetStatus {
        let mut status = TargetStatus {
            id: self.id(),
            label: self.label(),
            group: self.group(),
            state: State::AnthropicDefault,
            endpoint: None,
            detail: None,
            warnings: vec![],
        };
        if !self.installed(ctx) {
            status.state = State::NotInstalled;
            return status;
        }
        let path = ctx.paths.editor_settings(&self.editor);
        let text = match fsutil::read_optional(&path) {
            Ok(t) => t.unwrap_or_default(),
            Err(e) => {
                status.state = State::Error;
                status.detail = Some(format!("cannot read {}: {e}", path.display()));
                return status;
            }
        };
        match parse(&text, &path).and_then(|root| root_object(&root, &path)) {
            Err(e) => {
                status.state = State::Error;
                status.detail = Some(e);
            }
            Ok(obj) => {
                let disabled = current_value(&obj) == Some(Value::Bool(true));
                if disabled && ctx.ledger.is_switched(&self.id()) {
                    status.state = State::Custom;
                    status.detail = Some("Login prompt disabled; the endpoint comes from the Claude Code settings.".into());
                } else if disabled {
                    // The user's own setting, not the switcher's doing.
                    status.detail = Some("Login prompt disabled by your own setting (left unchanged).".into());
                } else {
                    status.detail = Some("Login prompt enabled (Anthropic sign-in).".into());
                }
            }
        }
        status
    }

    fn apply(&self, ctx: &mut Ctx, _profile: &Profile) -> Result<Outcome, String> {
        if !self.installed(ctx) {
            return Ok(Outcome::new(self, OutcomeKind::Skipped).message("Not installed"));
        }
        let path = ctx.paths.editor_settings(&self.editor);
        let text = fsutil::read_optional(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let text = text.unwrap_or_default();
        let root = parse(&text, &path)?;
        let obj = root_object(&root, &path)?;

        let current = current_value(&obj);
        // Record the original even when it is already `true`, so status
        // reflects the switch and restore puts the user's value back.
        ctx.ledger.record_original(&self.id(), LOGIN_PROMPT_KEY, current.clone(), false, ctx.secrets)?;
        ctx.ledger.mark_switched(&self.id());
        if current == Some(Value::Bool(true)) {
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        set_value(&obj, Some(&Value::Bool(true)));

        let mut out = root.to_string();
        if !out.ends_with('\n') {
            out.push('\n');
        }
        ctx.writer
            .write(&self.id(), &path, &out)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(Outcome::new(self, OutcomeKind::Changed).follow_up(self.follow_up()))
    }

    fn restore(&self, ctx: &mut Ctx) -> Result<Outcome, String> {
        let id = self.id();
        if !self.installed(ctx) {
            ctx.ledger.clear(&id, ctx.secrets)?;
            return Ok(Outcome::new(self, OutcomeKind::Skipped).message("Not installed"));
        }
        let path = ctx.paths.editor_settings(&self.editor);
        let Some(text) = fsutil::read_optional(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))? else {
            ctx.ledger.clear(&id, ctx.secrets)?;
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        };
        let root = parse(&text, &path)?;
        let obj = root_object(&root, &path)?;

        // Without a ledger record the switcher never changed this setting:
        // a value present now is the user's own, so leave it alone.
        let Some(original) = ctx.ledger.originals(&id, ctx.secrets)?.and_then(|o| o.get(LOGIN_PROMPT_KEY).cloned()) else {
            ctx.ledger.clear(&id, ctx.secrets)?;
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        };

        if current_value(&obj) == original {
            ctx.ledger.clear(&id, ctx.secrets)?;
            return Ok(Outcome::new(self, OutcomeKind::AlreadyInState));
        }
        set_value(&obj, original.as_ref());
        ctx.writer
            .write(&id, &path, &root.to_string())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        ctx.ledger.clear(&id, ctx.secrets)?;
        Ok(Outcome::new(self, OutcomeKind::Changed).follow_up(self.follow_up()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::fsutil::SafeWriter;
    use crate::core::ledger::Ledger;
    use crate::core::paths::{EDITORS, Paths};
    use crate::core::secrets::MemoryStore;
    use crate::profile::tests::sample_profile;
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
        fn install(&self, settings: Option<&str>) {
            let dir = self.paths.editor_user_dir(&EDITORS[0]);
            fs::create_dir_all(&dir).unwrap();
            if let Some(s) = settings {
                fs::write(dir.join("settings.json"), s).unwrap();
            }
        }
        fn text(&self) -> String {
            fs::read_to_string(self.paths.editor_settings(&EDITORS[0])).unwrap()
        }
        fn run<R>(&mut self, f: impl FnOnce(&mut Ctx) -> R) -> R {
            let mut ctx = Ctx { paths: &self.paths, writer: &self.writer, ledger: &mut self.ledger, secrets: &self.secrets };
            f(&mut ctx)
        }
    }

    fn target() -> VsCodeTarget {
        VsCodeTarget::new(EDITORS[0].clone())
    }

    const JSONC: &str = r#"{
    // Editor appearance
    "editor.fontSize": 14,
    /* block comment */
    "workbench.colorTheme": "Default Dark Modern",
    "files.exclude": {
        "**/.git": true, // trailing comment
    },
}
"#;

    #[test]
    fn comments_and_trailing_commas_preserved() {
        let mut f = Fixture::new();
        f.install(Some(JSONC));
        let t = target();
        let o = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        assert_eq!(o.kind, OutcomeKind::Changed);
        assert!(o.follow_up.unwrap().contains("Reload Window"));

        let out = f.text();
        assert!(out.contains(r#""claudeCode.disableLoginPrompt": true"#), "{out}");
        // Everything that was there is still there, byte for byte, in order.
        let mut rest = out.as_str();
        for line in JSONC.lines().filter(|l| !l.trim().is_empty() && l.trim() != "}") {
            let line = line.trim_end();
            let pos = rest.find(line).unwrap_or_else(|| panic!("lost line {line:?} in:\n{out}"));
            rest = &rest[pos + line.len()..];
        }
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::Custom);
    }

    #[test]
    fn restore_round_trips_to_original_text() {
        let mut f = Fixture::new();
        f.install(Some(JSONC));
        let t = target();
        f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        let o = f.run(|ctx| t.restore(ctx)).unwrap();
        assert_eq!(o.kind, OutcomeKind::Changed);
        assert_eq!(f.text(), JSONC);
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::AnthropicDefault);
    }

    #[test]
    fn pre_existing_false_value_restored() {
        let mut f = Fixture::new();
        let original = "{\n  \"a\": 1,\n  \"claudeCode.disableLoginPrompt\": false\n}\n";
        f.install(Some(original));
        let t = target();
        f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        assert!(f.text().contains("\"claudeCode.disableLoginPrompt\": true"));
        f.run(|ctx| t.restore(ctx)).unwrap();
        assert_eq!(f.text(), original);
    }

    #[test]
    fn users_own_true_is_preserved() {
        let mut f = Fixture::new();
        let original = r#"{ "claudeCode.disableLoginPrompt": true }"#;
        f.install(Some(original));
        let t = target();
        // Not set by the switcher: reported as default, and restore leaves it.
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::AnthropicDefault);
        assert_eq!(f.run(|ctx| t.restore(ctx)).unwrap().kind, OutcomeKind::AlreadyInState);
        assert_eq!(f.text(), original);
        // Switching leaves the file alone but counts as switched...
        assert_eq!(f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap().kind, OutcomeKind::AlreadyInState);
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::Custom);
        // ...and restore puts the user's `true` back (file unchanged).
        assert_eq!(f.run(|ctx| t.restore(ctx)).unwrap().kind, OutcomeKind::AlreadyInState);
        assert_eq!(f.text(), original);
    }

    #[test]
    fn missing_settings_file_created() {
        let mut f = Fixture::new();
        f.install(None);
        let t = target();
        f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        let v: Value = serde_json::from_str(&f.text()).unwrap();
        assert_eq!(v, serde_json::json!({ LOGIN_PROMPT_KEY: true }));
    }

    #[test]
    fn not_installed_is_skipped() {
        let mut f = Fixture::new();
        let t = target();
        let o = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap();
        assert_eq!(o.kind, OutcomeKind::Skipped);
        assert_eq!(o.message.as_deref(), Some("Not installed"));
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::NotInstalled);
    }

    #[test]
    fn invalid_jsonc_left_unchanged() {
        let mut f = Fixture::new();
        let bad = "{ \"a\": [1, 2 ";
        f.install(Some(bad));
        let t = target();
        let err = f.run(|ctx| t.apply(ctx, &sample_profile())).unwrap_err();
        assert!(err.contains("could not parse"), "{err}");
        assert_eq!(f.text(), bad);
        assert_eq!(f.run(|ctx| t.detect(ctx, None)).state, State::Error);
    }
}
