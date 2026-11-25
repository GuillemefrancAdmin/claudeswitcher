//! Detecting, stopping and relaunching Claude Desktop (design D6).
//!
//! Desktop processes are identified by image path, never by bare name: the
//! Claude Code VS Code extension also runs a `claude.exe`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};

use super::desktop::DesktopProbe;
use crate::core::paths::Paths;

pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether `exe` is a Claude Desktop executable: the MSIX package
/// (`...\WindowsApps\Claude_*\app\Claude.exe`) or a Squirrel install
/// (`...\AnthropicClaude\...\claude.exe`).
pub fn is_desktop_exe(exe: &Path) -> bool {
    let s = exe.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    if !s.ends_with("\\claude.exe") {
        return false;
    }
    let msix = s.contains("\\windowsapps\\claude_") && s.ends_with("\\app\\claude.exe");
    let squirrel = s.contains("\\anthropicclaude\\");
    msix || squirrel
}

/// AppUserModelID for an MSIX install, derived from the package folder
/// `Claude_<version>_<arch>__<publisherId>` → `Claude_<publisherId>!Claude`.
pub fn aumid_from_exe(exe: &Path) -> Option<String> {
    let s = exe.to_string_lossy().replace('/', "\\");
    let lower = s.to_ascii_lowercase();
    let start = lower.find("\\windowsapps\\")? + "\\windowsapps\\".len();
    let folder = s[start..].split('\\').next()?;
    let (name_part, publisher) = folder.split_once("__")?;
    let name = name_part.split('_').next()?;
    (!name.is_empty() && !publisher.is_empty()).then(|| format!("{name}_{publisher}!Claude"))
}

/// AUMID derived from the MSIX data folder
/// `%LOCALAPPDATA%\Claude-Data\claude_<publisherId>`, for when Desktop is
/// not running.
pub fn aumid_from_data_dir(paths: &Paths) -> Option<String> {
    let dir = paths.local_appdata.join("Claude-Data");
    std::fs::read_dir(dir).ok()?.filter_map(Result::ok).find_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let publisher = name.strip_prefix("claude_")?;
        (!publisher.is_empty()).then(|| format!("Claude_{publisher}!Claude"))
    })
}

fn system() -> System {
    System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing().with_exe(UpdateKind::Always)),
    )
}

/// Running Desktop processes as `(pid, exe)`.
pub fn desktop_processes() -> Vec<(u32, PathBuf)> {
    let mut sys = system();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    sys.processes()
        .iter()
        .filter_map(|(pid, p)| {
            let exe = p.exe()?;
            is_desktop_exe(exe).then(|| (pid.as_u32(), exe.to_owned()))
        })
        .collect()
}

/// How to start Desktop again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launcher {
    Aumid(String),
    Exe(PathBuf),
}

/// Pick a launcher from the running processes, falling back to installed
/// locations.
pub fn find_launcher(paths: &Paths, running: &[(u32, PathBuf)]) -> Option<Launcher> {
    if let Some((_, exe)) = running.first() {
        return Some(match aumid_from_exe(exe) {
            Some(a) => Launcher::Aumid(a),
            None => Launcher::Exe(exe.clone()),
        });
    }
    if let Some(a) = aumid_from_data_dir(paths) {
        return Some(Launcher::Aumid(a));
    }
    let squirrel = paths.local_appdata.join("AnthropicClaude").join("claude.exe");
    squirrel.is_file().then_some(Launcher::Exe(squirrel))
}

pub fn launch(launcher: &Launcher) -> Result<(), String> {
    let result = match launcher {
        Launcher::Aumid(a) => std::process::Command::new("explorer.exe").arg(format!("shell:AppsFolder\\{a}")).spawn(),
        Launcher::Exe(p) => std::process::Command::new(p).spawn(),
    };
    result.map(|_| ()).map_err(|e| format!("could not start Claude Desktop: {e}"))
}

/// Ask Desktop's windows to close, wait up to `timeout`, then terminate the
/// remaining Desktop processes. Only processes matching [`is_desktop_exe`]
/// are touched.
pub fn stop(timeout: Duration) -> Result<(), String> {
    let pids: Vec<u32> = desktop_processes().into_iter().map(|(pid, _)| pid).collect();
    if pids.is_empty() {
        return Ok(());
    }
    post_close(&pids);
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if desktop_processes().is_empty() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // Desktop minimized to the tray has no window to close; terminate.
    let mut sys = system();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    for (pid, p) in sys.processes() {
        if p.exe().is_some_and(is_desktop_exe) {
            p.kill();
            let _ = pid;
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if desktop_processes().is_empty() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("Claude Desktop did not exit".into())
}

#[cfg(windows)]
fn post_close(pids: &[u32]) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};

    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> i32 {
        // SAFETY: lparam is the &[u32] passed to EnumWindows below, alive
        // for the duration of the call.
        let pids = unsafe { &*(lparam as *const Vec<u32>) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pids.contains(&pid) {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
        TRUE
    }

    let list: Vec<u32> = pids.to_vec();
    // SAFETY: the callback only reads `list` during this synchronous call.
    unsafe { EnumWindows(Some(cb), &list as *const Vec<u32> as LPARAM) };
}

#[cfg(not(windows))]
fn post_close(_pids: &[u32]) {}

/// Production probe.
pub struct SystemProbe;

impl DesktopProbe for SystemProbe {
    fn is_running(&self) -> bool {
        !desktop_processes().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_exe_matching() {
        assert!(is_desktop_exe(Path::new(r"C:\Program Files\WindowsApps\Claude_6.28899.6.0_x64__pzs8sxrjxfjjc\app\Claude.exe")));
        assert!(is_desktop_exe(Path::new(r"C:\Users\me\AppData\Local\AnthropicClaude\app-1.2.3\claude.exe")));
        // The VS Code extension's CLI must never match.
        assert!(!is_desktop_exe(Path::new(
            r"c:\Users\me\.vscode\extensions\anthropic.claude-code-2.1.331-win32-x64\resources\native-binary\claude.exe"
        )));
        assert!(!is_desktop_exe(Path::new(r"C:\Users\me\AppData\Local\Claude-Data\claude_x\claude-code\2.1\claude.exe")));
        assert!(!is_desktop_exe(Path::new(r"C:\tools\claude.exe")));
    }

    #[test]
    fn aumid_derivation() {
        assert_eq!(
            aumid_from_exe(Path::new(r"C:\Program Files\WindowsApps\Claude_6.28899.6.0_x64__pzs8sxrjxfjjc\app\Claude.exe")).as_deref(),
            Some("Claude_pzs8sxrjxfjjc!Claude")
        );
        assert_eq!(aumid_from_exe(Path::new(r"C:\Users\me\AppData\Local\AnthropicClaude\claude.exe")), None);
    }

    #[test]
    fn launcher_fallbacks() {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(t.path());
        assert_eq!(find_launcher(&paths, &[]), None);
        std::fs::create_dir_all(paths.local_appdata.join("Claude-Data").join("claude_pzs8sxrjxfjjc")).unwrap();
        assert_eq!(find_launcher(&paths, &[]), Some(Launcher::Aumid("Claude_pzs8sxrjxfjjc!Claude".into())));
        let exe = PathBuf::from(r"C:\Program Files\WindowsApps\Claude_1.0.0.0_x64__abc\app\Claude.exe");
        assert_eq!(find_launcher(&paths, &[(1, exe)]), Some(Launcher::Aumid("Claude_abc!Claude".into())));
    }
}
