//! Looks for a newer release on start and once a day, if the settings allow
//! it. The window hears of one by the event `update`, or asks.

use std::sync::{Mutex, PoisonError};

use sondalink_core::update::{self, Release};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::AppState;

/// The newer release found last.
#[derive(Default)]
pub struct Updates(Mutex<Option<Release>>);

fn run(work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().name("updates".into());
    if let Err(error) = thread.spawn(work) {
        tracing::warn!("cannot look for a new version: {error}");
    }
}

/// Starts the daily look.
pub fn start(app: AppHandle) {
    run(move || loop {
        if app.state::<AppState>().config().check_updates {
            look(&app);
        }
        std::thread::sleep(update::INTERVAL);
    });
}

/// Looks once, now that the user allowed it.
pub fn look_now(app: AppHandle) {
    run(move || look(&app));
}

fn look(app: &AppHandle) {
    let Some(release) = update::check() else {
        return;
    };
    let updates = app.state::<Updates>();
    *updates.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(release.clone());
    if let Err(error) = app.emit("update", release) {
        tracing::warn!("the window does not hear of a new version: {error}");
    }
}

/// The newer release, if one was found before the window was ready.
#[tauri::command]
pub fn newer_release(updates: State<'_, Updates>) -> Option<Release> {
    let release = updates.0.lock().unwrap_or_else(PoisonError::into_inner);
    release.clone()
}
