//! Size and position of the main window, kept in `window.toml` so the
//! window opens where it was closed.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::ConfigError;

/// The position is in pixels of the screens, since those may be scaled
/// differently; the size is in logical pixels, so the window looks as large
/// as before when the scale changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

/// Where a screen is, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowState {
    /// The saved state; `None` if there is none or it makes no sense (the
    /// window then opens with its default size).
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let state: Self = toml::from_str(&text)
            .map_err(|e| tracing::warn!("ignoring {}: {e}", path.display()))
            .ok()?;
        let sizes = 100.0..=32_000.0;
        (sizes.contains(&state.width) && sizes.contains(&state.height)).then_some(state)
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        crate::config::write(path, &toml::to_string(self)?)
    }

    /// True if enough of the title bar is on one of the screens to move the
    /// window; a screen may be gone since the window was closed.
    pub fn is_reachable(&self, screens: &[Screen]) -> bool {
        let (x, y) = (i64::from(self.x), i64::from(self.y));
        screens.iter().any(|screen| {
            let left = i64::from(screen.x);
            let top = i64::from(screen.y);
            x + 100 > left
                && x < left + i64::from(screen.width) - 100
                && y >= top - 10
                && y < top + i64::from(screen.height) - 40
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: WindowState = WindowState {
        x: -1500,
        y: 40,
        width: 1200.5,
        height: 700.0,
        maximized: true,
    };

    #[test]
    fn a_state_is_read_as_it_was_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.toml");
        assert_eq!(WindowState::load(&path), None);
        STATE.save(&path).unwrap();
        assert_eq!(WindowState::load(&path), Some(STATE));
    }

    #[test]
    fn a_state_that_makes_no_sense_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.toml");
        for width in [0.0, -5.0, f64::NAN, f64::INFINITY, 1e9] {
            WindowState { width, ..STATE }.save(&path).unwrap();
            assert_eq!(WindowState::load(&path), None, "{width}");
        }
        std::fs::write(&path, "x = 'left'").unwrap();
        assert_eq!(WindowState::load(&path), None);
    }

    #[test]
    fn a_window_on_a_screen_that_is_gone_is_not_reachable() {
        let main = Screen {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let left = Screen { x: -1920, ..main };
        assert!(STATE.is_reachable(&[main, left]));
        assert!(!STATE.is_reachable(&[main]));
        assert!(!STATE.is_reachable(&[]));
        // The title bar is below the screen, or above it.
        assert!(!WindowState { y: 1060, ..STATE }.is_reachable(&[left]));
        assert!(!WindowState { y: -200, ..STATE }.is_reachable(&[left]));
        let far = WindowState {
            x: i32::MAX,
            y: i32::MIN,
            ..STATE
        };
        assert!(!far.is_reachable(&[main, left]));
    }
}
