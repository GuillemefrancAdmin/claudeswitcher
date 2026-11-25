//! Resolution of every file location the switcher reads or writes.
//!
//! All paths derive from three roots (user profile, roaming AppData, local
//! AppData) so tests can point the whole app at a temporary directory.

use std::path::{Path, PathBuf};

/// A VS Code-family editor whose user settings may carry
/// `claudeCode.disableLoginPrompt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    /// Display name, e.g. "VS Code Insiders".
    pub name: &'static str,
    /// Folder name under `%APPDATA%`, e.g. "Code - Insiders".
    pub dir_name: &'static str,
}

/// Editors probed under `%APPDATA%\<dir>\User\` (design D7).
pub const EDITORS: &[Editor] = &[
    Editor { name: "VS Code", dir_name: "Code" },
    Editor { name: "VS Code Insiders", dir_name: "Code - Insiders" },
    Editor { name: "Cursor", dir_name: "Cursor" },
    Editor { name: "Windsurf", dir_name: "Windsurf" },
    Editor { name: "VSCodium", dir_name: "VSCodium" },
];

#[derive(Debug, Clone)]
pub struct Paths {
    pub user_profile: PathBuf,
    pub roaming_appdata: PathBuf,
    pub local_appdata: PathBuf,
}

impl Paths {
    /// Resolve from `%USERPROFILE%`, `%APPDATA%` and `%LOCALAPPDATA%`.
    pub fn from_env() -> Result<Self, String> {
        let var = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .ok_or_else(|| format!("environment variable {name} is not set"))
        };
        Ok(Self {
            user_profile: var("USERPROFILE")?,
            roaming_appdata: var("APPDATA")?,
            local_appdata: var("LOCALAPPDATA")?,
        })
    }

    /// Lay the three roots out under `root`, mirroring a Windows profile.
    pub fn with_root(root: &Path) -> Self {
        Self {
            user_profile: root.join("UserProfile"),
            roaming_appdata: root.join("AppData").join("Roaming"),
            local_appdata: root.join("AppData").join("Local"),
        }
    }

    // ---- Claude Code (CLI + VS Code extension share this file) ----

    pub fn claude_settings(&self) -> PathBuf {
        self.user_profile.join(".claude").join("settings.json")
    }

    // ---- VS Code family ----

    pub fn editor_user_dir(&self, editor: &Editor) -> PathBuf {
        self.roaming_appdata.join(editor.dir_name).join("User")
    }

    pub fn editor_settings(&self, editor: &Editor) -> PathBuf {
        self.editor_user_dir(editor).join("settings.json")
    }

    // ---- Claude Desktop ----

    /// Third-party data root, `%LOCALAPPDATA%\Claude-3p`.
    pub fn desktop_3p_dir(&self) -> PathBuf {
        self.local_appdata.join("Claude-3p")
    }

    pub fn desktop_config(&self) -> PathBuf {
        self.desktop_3p_dir().join("claude_desktop_config.json")
    }

    pub fn desktop_app_config(&self) -> PathBuf {
        self.desktop_3p_dir().join("config.json")
    }

    pub fn desktop_library_dir(&self) -> PathBuf {
        self.desktop_3p_dir().join("configLibrary")
    }

    pub fn desktop_meta(&self) -> PathBuf {
        self.desktop_library_dir().join("_meta.json")
    }

    pub fn desktop_entry(&self, id: &str) -> PathBuf {
        self.desktop_library_dir().join(format!("{id}.json"))
    }

    /// Locations that indicate a Claude Desktop installation even when the
    /// third-party root has never been created.
    pub fn desktop_install_markers(&self) -> Vec<PathBuf> {
        vec![
            self.local_appdata.join("AnthropicClaude"),
            self.local_appdata.join("Claude-Data"),
            self.local_appdata.join("Claude"),
            self.roaming_appdata.join("Claude"),
        ]
    }

    // ---- The switcher's own files ----

    pub fn app_dir(&self) -> PathBuf {
        self.roaming_appdata.join("ClaudeSwitcher")
    }

    pub fn app_settings(&self) -> PathBuf {
        self.app_dir().join("settings.json")
    }

    pub fn app_state(&self) -> PathBuf {
        self.app_dir().join("state.json")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.app_dir().join("backups")
    }

    pub fn log_file(&self) -> PathBuf {
        self.app_dir().join("claude-switcher.log")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_paths_live_under_injected_root() {
        let root = Path::new("C:/fake");
        let p = Paths::with_root(root);
        let all = [
            p.claude_settings(),
            p.editor_settings(&EDITORS[0]),
            p.desktop_config(),
            p.desktop_meta(),
            p.desktop_entry("abc"),
            p.app_settings(),
            p.app_state(),
            p.backups_dir(),
        ];
        for path in all {
            assert!(path.starts_with(root), "{path:?} escaped the root");
        }
    }

    #[test]
    fn expected_layout() {
        let p = Paths::with_root(Path::new("R"));
        assert_eq!(p.claude_settings(), Path::new("R/UserProfile/.claude/settings.json"));
        assert_eq!(
            p.editor_settings(&EDITORS[1]),
            Path::new("R/AppData/Roaming/Code - Insiders/User/settings.json")
        );
        assert_eq!(
            p.desktop_meta(),
            Path::new("R/AppData/Local/Claude-3p/configLibrary/_meta.json")
        );
        assert_eq!(p.app_state(), Path::new("R/AppData/Roaming/ClaudeSwitcher/state.json"));
    }
}
