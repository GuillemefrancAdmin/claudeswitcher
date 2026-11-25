//! Optional start with Windows via the per-user Run key (no elevation).

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "ClaudeSwitcher";
/// Command-line flag that starts the app hidden in the tray.
pub const MINIMIZED_FLAG: &str = "--minimized";

#[cfg(windows)]
pub fn is_enabled() -> bool {
    windows_registry::CURRENT_USER
        .open(RUN_KEY)
        .and_then(|k| k.get_string(VALUE_NAME))
        .is_ok()
}

#[cfg(windows)]
pub fn set(enabled: bool) -> Result<(), String> {
    let key = windows_registry::CURRENT_USER.create(RUN_KEY).map_err(|e| e.to_string())?;
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_string(VALUE_NAME, format!("\"{}\" {MINIMIZED_FLAG}", exe.display()))
            .map_err(|e| e.to_string())
    } else {
        match key.remove_value(VALUE_NAME) {
            Ok(()) => Ok(()),
            Err(_) if !is_enabled() => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(not(windows))]
pub fn is_enabled() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_enabled: bool) -> Result<(), String> {
    Err("start with Windows is only available on Windows".into())
}
