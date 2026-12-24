//! Puts the main window where it was closed, see
//! [`sondalink_core::window`].

use sondalink_core::paths::AppPaths;
use sondalink_core::window::{Screen, WindowState};
use tauri::{LogicalSize, PhysicalPosition, Runtime, WebviewWindow, Window};

/// The size in `tauri.conf.json`, for a window that was maximized before it
/// ever had another size.
const DEFAULT_SIZE: (f64, f64) = (1280.0, 800.0);

/// Moves the window before it is shown.
pub fn restore<R: Runtime>(window: &WebviewWindow<R>, paths: &AppPaths) {
    let Some(state) = WindowState::load(&paths.window_file()) else {
        return;
    };
    let screens: Vec<Screen> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|monitor| Screen {
            x: monitor.position().x,
            y: monitor.position().y,
            width: monitor.size().width,
            height: monitor.size().height,
        })
        .collect();
    let reachable = state.is_reachable(&screens);
    // The position comes first: the size depends on the scale of the screen
    // the window is on.
    if reachable {
        let _ = window.set_position(PhysicalPosition::new(state.x, state.y));
    }
    let _ = window.set_size(LogicalSize::new(state.width, state.height));
    if !reachable {
        let _ = window.center();
    }
    if state.maximized {
        let _ = window.maximize();
    }
}

/// Saves where the window is. A maximized window keeps the size it had
/// before, so it opens maximized and restores to that size.
pub fn save<R: Runtime>(window: &Window<R>, paths: &AppPaths) {
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let path = paths.window_file();
    let maximized = window.is_maximized().unwrap_or(false);
    let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else {
        return;
    };
    let size = size.to_logical::<f64>(window.scale_factor().unwrap_or(1.0));
    let now = WindowState {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized,
    };
    let state = match (maximized, WindowState::load(&path)) {
        (false, _) => now,
        (true, Some(before)) => WindowState {
            maximized: true,
            ..before
        },
        // Its corner is the one of the screen; restored, it is a bit inside.
        (true, None) => WindowState {
            x: position.x.saturating_add(80),
            y: position.y.saturating_add(80),
            width: DEFAULT_SIZE.0,
            height: DEFAULT_SIZE.1,
            ..now
        },
    };
    if let Err(error) = state.save(&path) {
        tracing::warn!("cannot save the window position: {error}");
    }
}
