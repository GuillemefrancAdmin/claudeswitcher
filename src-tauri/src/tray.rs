//! System tray: icon reflecting the overall state, tooltip with per-target
//! state, and the menu Use custom endpoint / Restore Anthropic default /
//! Open / Quit.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::commands::SharedService;
use crate::service::{Overall, Service, StatusReport};

pub const TRAY_ID: &str = "main";
const ITEM_CUSTOM: &str = "use-custom";
const ITEM_RESTORE: &str = "restore-default";
const ITEM_OPEN: &str = "open";
const ITEM_QUIT: &str = "quit";

/// Event sent to the window after a tray-initiated operation.
pub const EVENT_OPERATION: &str = "operation-finished";

/// Draw a 32×32 filled circle icon in the state's colour.
pub fn icon_rgba(overall: Overall) -> Vec<u8> {
    let (r, g, b) = match overall {
        Overall::Anthropic => (0xD9, 0x77, 0x57), // Anthropic default: clay orange
        Overall::Custom => (0x2E, 0x8B, 0x57),    // Custom endpoint: green
        Overall::Mixed => (0xE0, 0xA8, 0x00),     // Mixed: amber
    };
    let size = 32usize;
    let mut buf = vec![0u8; size * size * 4];
    let c = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            // Anti-aliased edge between radius 13 and 14; white ring inside.
            let alpha = (14.5 - d).clamp(0.0, 1.0);
            let ring = d > 7.0 && d < 9.5;
            let i = (y * size + x) * 4;
            let (pr, pg, pb) = if ring && overall != Overall::Anthropic { (255, 255, 255) } else { (r, g, b) };
            buf[i] = pr;
            buf[i + 1] = pg;
            buf[i + 2] = pb;
            buf[i + 3] = (alpha * 255.0) as u8;
        }
    }
    buf
}

fn icon(overall: Overall) -> Image<'static> {
    Image::new_owned(icon_rgba(overall), 32, 32)
}

pub fn build(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let custom = MenuItem::with_id(app, ITEM_CUSTOM, "Use custom endpoint", true, None::<&str>)?;
    let restore = MenuItem::with_id(app, ITEM_RESTORE, "Restore Anthropic default", true, None::<&str>)?;
    let open = MenuItem::with_id(app, ITEM_OPEN, "Open", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, ITEM_QUIT, "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&custom, &restore, &sep, &open, &quit])?;
    app.manage(TrayItems { custom });

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon(Overall::Anthropic))
        .tooltip("Claude Switcher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            ITEM_CUSTOM => run_operation(app.clone(), true),
            ITEM_RESTORE => run_operation(app.clone(), false),
            ITEM_OPEN => show_main(app),
            ITEM_QUIT => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        })
        .build(app)
}

struct TrayItems {
    custom: MenuItem<Wry>,
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Update icon, tooltip and menu enablement from a status report.
pub fn update(app: &AppHandle, status: &StatusReport) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_icon(Some(icon(status.overall)));
        let _ = tray.set_tooltip(Some(status.tooltip.clone()));
    }
    if let Some(items) = app.try_state::<TrayItems>() {
        let _ = items.custom.set_enabled(status.can_switch);
    }
}

/// Recompute status and update the tray.
pub fn refresh(app: &AppHandle, svc: &Service) {
    match svc.get_status() {
        Ok(status) => update(app, &status),
        Err(e) => log::error!("status refresh failed: {e}"),
    }
}

/// Run a switch or restore from the tray, then show the window with the
/// result (it carries the Desktop restart prompt when needed).
fn run_operation(app: AppHandle, custom: bool) {
    let svc: SharedService = app.state::<SharedService>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = if custom { svc.switch_to_custom() } else { svc.restore_default() };
        refresh(&app, &svc);
        let payload = match result {
            Ok(report) => serde_json::to_value(report).unwrap_or_default(),
            Err(e) => serde_json::json!({ "error": e }),
        };
        show_main(&app);
        let _ = app.emit(EVENT_OPERATION, payload);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_differ_by_state_and_are_round() {
        let a = icon_rgba(Overall::Anthropic);
        let c = icon_rgba(Overall::Custom);
        let m = icon_rgba(Overall::Mixed);
        assert_eq!(a.len(), 32 * 32 * 4);
        assert_ne!(a, c);
        assert_ne!(c, m);
        assert_eq!(a[3], 0, "corner transparent");
        let center = (16 * 32 + 16) * 4;
        assert_eq!(a[center + 3], 255, "center opaque");
    }
}
