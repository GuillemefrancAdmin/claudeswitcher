//! Read-only access to Windows registry state, behind traits so adapters can
//! be tested with fakes. The switcher never writes these locations.

/// Source of persisted Windows environment variables (not the process env,
/// which only reflects the moment the app started).
pub trait EnvVarSource: Send + Sync {
    /// `HKCU\Environment`.
    fn user_var(&self, name: &str) -> Option<String>;
    /// `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment`.
    fn system_var(&self, name: &str) -> Option<String>;
}

/// Reader for Claude Desktop administrator policy.
pub trait PolicyReader: Send + Sync {
    /// Names of values found directly under `HKLM\SOFTWARE\Policies\Claude`
    /// or `HKCU\SOFTWARE\Policies\Claude`, prefixed with the hive.
    fn claude_policy_values(&self) -> Vec<String>;
}

pub const POLICY_KEY: &str = r"SOFTWARE\Policies\Claude";
const SYSTEM_ENV_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

pub struct WindowsRegistry;

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

    fn read_string(root: &windows_registry::Key, path: &str, name: &str) -> Option<String> {
        let key = root.open(path).ok()?;
        // Presence is what matters; non-string types read as empty.
        key.get_value(name).ok().map(|v| String::try_from(v).unwrap_or_default())
    }

    fn value_names(root: &windows_registry::Key, path: &str) -> Vec<String> {
        match root.open(path) {
            Ok(key) => key.values().map(|it| it.map(|(name, _)| name).collect()).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    impl EnvVarSource for WindowsRegistry {
        fn user_var(&self, name: &str) -> Option<String> {
            read_string(CURRENT_USER, "Environment", name)
        }
        fn system_var(&self, name: &str) -> Option<String> {
            read_string(LOCAL_MACHINE, SYSTEM_ENV_KEY, name)
        }
    }

    impl PolicyReader for WindowsRegistry {
        fn claude_policy_values(&self) -> Vec<String> {
            let mut out: Vec<String> =
                value_names(LOCAL_MACHINE, POLICY_KEY).into_iter().map(|n| format!("HKLM:{n}")).collect();
            out.extend(value_names(CURRENT_USER, POLICY_KEY).into_iter().map(|n| format!("HKCU:{n}")));
            out
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    impl EnvVarSource for WindowsRegistry {
        fn user_var(&self, _: &str) -> Option<String> {
            None
        }
        fn system_var(&self, _: &str) -> Option<String> {
            None
        }
    }
    impl PolicyReader for WindowsRegistry {
        fn claude_policy_values(&self) -> Vec<String> {
            Vec::new()
        }
    }
}

#[cfg(test)]
pub mod fakes {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    pub struct FakeEnv {
        pub user: HashMap<String, String>,
        pub system: HashMap<String, String>,
    }

    impl EnvVarSource for FakeEnv {
        fn user_var(&self, name: &str) -> Option<String> {
            self.user.get(name).cloned()
        }
        fn system_var(&self, name: &str) -> Option<String> {
            self.system.get(name).cloned()
        }
    }

    #[derive(Default)]
    pub struct FakePolicy(pub Vec<String>);

    impl PolicyReader for FakePolicy {
        fn claude_policy_values(&self) -> Vec<String> {
            self.0.clone()
        }
    }
}
