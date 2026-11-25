//! Ownership ledger (design D3).
//!
//! For every target and every key the switcher writes, the ledger remembers
//! the value that existed *before the switcher first wrote it* ("absent"
//! included). Restore writes those originals back instead of blindly
//! deleting keys. Secret originals live in the [`SecretStore`], never in
//! `state.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::fsutil;
use super::secrets::SecretStore;

const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum StoredOriginal {
    Absent,
    Value(Value),
    /// The original was a secret; it is held in the secret store under
    /// [`secret_key`].
    Secret,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TargetRecord {
    switched: bool,
    originals: BTreeMap<String, StoredOriginal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerData {
    version: u32,
    #[serde(default)]
    targets: BTreeMap<String, TargetRecord>,
    /// Id of the switcher's own Claude Desktop config-library entry. Kept
    /// across restores so re-applying reuses the same entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    desktop_entry_id: Option<String>,
}

impl Default for LedgerData {
    fn default() -> Self {
        Self { version: VERSION, targets: BTreeMap::new(), desktop_entry_id: None }
    }
}

/// A resolved original value: `None` means the key was absent.
pub type Original = Option<Value>;

#[derive(Debug, Clone)]
pub struct Ledger {
    path: PathBuf,
    data: LedgerData,
}

fn secret_key(target: &str, key: &str) -> String {
    format!("ledger/{target}/{key}")
}

impl Ledger {
    /// Load the ledger; a missing file yields an empty ledger. A file that
    /// cannot be parsed is an error rather than silently discarded, since it
    /// holds the only record of the user's original values.
    pub fn load(path: &Path) -> Result<Self, String> {
        let data = match fsutil::read_optional(path).map_err(|e| format!("cannot read {}: {e}", path.display()))? {
            None => LedgerData::default(),
            Some(text) => serde_json::from_str(&text)
                .map_err(|e| format!("cannot parse {}: {e}", path.display()))?,
        };
        Ok(Self { path: path.to_owned(), data })
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&self.data).map_err(|e| e.to_string())?;
        fsutil::atomic_write(&self.path, &(text + "\n"))
            .map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }

    /// Opaque copy of the in-memory state, for rollback after a failed write.
    pub fn snapshot(&self) -> LedgerSnapshot {
        LedgerSnapshot(self.data.clone())
    }

    pub fn rollback(&mut self, snapshot: LedgerSnapshot) {
        self.data = snapshot.0;
    }

    pub fn is_switched(&self, target: &str) -> bool {
        self.data.targets.get(target).is_some_and(|r| r.switched)
    }

    pub fn has_record(&self, target: &str) -> bool {
        self.data.targets.contains_key(target)
    }

    /// Mark `target` as switched.
    pub fn mark_switched(&mut self, target: &str) {
        self.data.targets.entry(target.to_owned()).or_default().switched = true;
    }

    /// Whether an original is already recorded for `target`/`key`.
    pub fn has_original(&self, target: &str, key: &str) -> bool {
        self.data.targets.get(target).is_some_and(|r| r.originals.contains_key(key))
    }

    /// Record the pre-switcher value of `key`, unless one is already
    /// recorded (first write wins, so repeated switches never overwrite the
    /// user's true original). `secret` values go to the secret store.
    pub fn record_original(
        &mut self,
        target: &str,
        key: &str,
        value: Original,
        secret: bool,
        secrets: &dyn SecretStore,
    ) -> Result<(), String> {
        if self.has_original(target, key) {
            return Ok(());
        }
        let stored = match value {
            None => StoredOriginal::Absent,
            Some(v) if secret => {
                let text = match &v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                secrets.set(&secret_key(target, key), &text)?;
                StoredOriginal::Secret
            }
            Some(v) => StoredOriginal::Value(v),
        };
        self.data
            .targets
            .entry(target.to_owned())
            .or_default()
            .originals
            .insert(key.to_owned(), stored);
        Ok(())
    }

    /// Resolved originals for `target`, or `None` when the ledger has no
    /// record (never switched, or ledger lost) — callers then fall back to
    /// removing their owned keys.
    pub fn originals(&self, target: &str, secrets: &dyn SecretStore) -> Result<Option<BTreeMap<String, Original>>, String> {
        let Some(record) = self.data.targets.get(target) else {
            return Ok(None);
        };
        let mut out = BTreeMap::new();
        for (key, stored) in &record.originals {
            let value = match stored {
                StoredOriginal::Absent => None,
                StoredOriginal::Value(v) => Some(v.clone()),
                StoredOriginal::Secret => match secrets.get(&secret_key(target, key))? {
                    Some(s) => Some(Value::String(s)),
                    None => return Err(format!("the saved original for {key} is missing from Credential Manager")),
                },
            };
            out.insert(key.clone(), value);
        }
        Ok(Some(out))
    }

    /// Forget everything about `target` after a successful restore, deleting
    /// any secret originals.
    pub fn clear(&mut self, target: &str, secrets: &dyn SecretStore) -> Result<(), String> {
        if let Some(record) = self.data.targets.remove(target) {
            for (key, stored) in record.originals {
                if stored == StoredOriginal::Secret {
                    secrets.delete(&secret_key(target, &key))?;
                }
            }
        }
        Ok(())
    }

    pub fn desktop_entry_id(&self) -> Option<&str> {
        self.data.desktop_entry_id.as_deref()
    }

    pub fn set_desktop_entry_id(&mut self, id: String) {
        self.data.desktop_entry_id = Some(id);
    }
}

#[derive(Debug, Clone)]
pub struct LedgerSnapshot(LedgerData);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::secrets::MemoryStore;
    use serde_json::json;

    fn ledger() -> (tempfile::TempDir, Ledger) {
        let t = tempfile::tempdir().unwrap();
        let l = Ledger::load(&t.path().join("state.json")).unwrap();
        (t, l)
    }

    #[test]
    fn missing_ledger_has_no_originals() {
        let (_t, l) = ledger();
        let s = MemoryStore::new();
        assert!(!l.is_switched("claude-code"));
        assert_eq!(l.originals("claude-code", &s).unwrap(), None);
    }

    #[test]
    fn first_switch_capture_round_trips_through_disk() {
        let (t, mut l) = ledger();
        let s = MemoryStore::new();
        l.record_original("cc", "ANTHROPIC_BASE_URL", None, false, &s).unwrap();
        l.record_original("cc", "ANTHROPIC_MODEL", Some(json!("opus")), false, &s).unwrap();
        l.mark_switched("cc");
        l.save().unwrap();

        let l2 = Ledger::load(&t.path().join("state.json")).unwrap();
        assert!(l2.is_switched("cc"));
        let o = l2.originals("cc", &s).unwrap().unwrap();
        assert_eq!(o["ANTHROPIC_BASE_URL"], None);
        assert_eq!(o["ANTHROPIC_MODEL"], Some(json!("opus")));
    }

    #[test]
    fn repeat_switch_does_not_overwrite_originals() {
        let (_t, mut l) = ledger();
        let s = MemoryStore::new();
        l.record_original("cc", "K", Some(json!("user-value")), false, &s).unwrap();
        l.mark_switched("cc");
        // Second switch sees the switcher's own value; it must not replace
        // the recorded original.
        l.record_original("cc", "K", Some(json!("switcher-value")), false, &s).unwrap();
        assert_eq!(l.originals("cc", &s).unwrap().unwrap()["K"], Some(json!("user-value")));
    }

    #[test]
    fn secret_originals_stay_out_of_state_file() {
        let (t, mut l) = ledger();
        let s = MemoryStore::new();
        l.record_original("cc", "ANTHROPIC_AUTH_TOKEN", Some(json!("sk-user-secret")), true, &s).unwrap();
        l.save().unwrap();

        let text = std::fs::read_to_string(t.path().join("state.json")).unwrap();
        assert!(!text.contains("sk-user-secret"), "{text}");
        assert_eq!(
            l.originals("cc", &s).unwrap().unwrap()["ANTHROPIC_AUTH_TOKEN"],
            Some(json!("sk-user-secret"))
        );

        l.clear("cc", &s).unwrap();
        assert!(s.is_empty(), "secret original deleted on clear");
        assert!(!l.has_record("cc"));
    }

    #[test]
    fn rollback_discards_changes() {
        let (_t, mut l) = ledger();
        let s = MemoryStore::new();
        let snap = l.snapshot();
        l.record_original("cc", "K", None, false, &s).unwrap();
        l.mark_switched("cc");
        l.rollback(snap);
        assert!(!l.has_record("cc"));
    }

    #[test]
    fn corrupt_ledger_is_an_error() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("state.json");
        std::fs::write(&p, "{not json").unwrap();
        assert!(Ledger::load(&p).is_err());
    }
}
