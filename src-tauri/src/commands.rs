//! Commands the web view calls. Each one only calls the core. Those that
//! touch the disk run beside the main thread, which draws the window.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use sondalink_core::config::{
    self, AppConfig, Language, Scheme, Snippet, TerminalConfig, Theme, TransferConfig,
};
use sondalink_core::i18n::{self, Texts};
use sondalink_core::paths::AppPaths;
use tauri_plugin_opener::OpenerExt;

use crate::sessions::Connections;

/// What the application keeps between commands.
pub struct AppState {
    paths: Option<AppPaths>,
    /// Settings may be written: there is a data folder, and no file in it
    /// that would be lost.
    can_save: bool,
    config: Mutex<AppConfig>,
    /// A problem found at start, shown in the status bar.
    notice: Option<Notice>,
}

impl AppState {
    /// Reads the settings from the data folder.
    pub fn load(paths: Option<AppPaths>) -> Self {
        let (config, problem) = match &paths {
            Some(paths) => config::load_or_default(&paths.config_file()),
            None => {
                tracing::warn!("no data folder found; settings are not saved");
                (AppConfig::default(), None)
            }
        };
        Self {
            can_save: paths.is_some() && problem.as_ref().is_none_or(|p| p.backup.is_some()),
            paths,
            config: Mutex::new(config),
            notice: problem.map(Notice::from),
        }
    }

    pub(crate) fn paths(&self) -> Option<&AppPaths> {
        self.paths.as_ref()
    }

    pub(crate) fn config(&self) -> MutexGuard<'_, AppConfig> {
        self.config.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Settings and sessions are written to the data folder.
    pub(crate) fn can_save(&self) -> bool {
        self.can_save
    }

    /// The text `key` about `error` in the language of the user.
    pub(crate) fn message(&self, key: &str, error: &str) -> String {
        message(&self.config(), key, error)
    }

    /// Changes the configuration and writes it. A change that cannot be
    /// written does not happen; the error is a translated message.
    pub(crate) fn change_config<T>(
        &self,
        change: impl FnOnce(&mut AppConfig) -> T,
    ) -> Result<T, String> {
        let mut config = self.config();
        let mut changed = config.clone();
        let result = change(&mut changed);
        self.write(&changed)?;
        *config = changed;
        Ok(result)
    }

    fn write(&self, config: &AppConfig) -> Result<(), String> {
        let Some(paths) = self.paths.as_ref().filter(|_| self.can_save) else {
            return Ok(());
        };
        config.save(&paths.config_file()).map_err(|error| {
            tracing::error!("cannot save the settings: {error}");
            message(config, "status.config_save_failed", &error.to_string())
        })
    }

    /// Takes the settings and writes them to `config.toml`. The settings
    /// stay in use when they cannot be saved; the error is a translated
    /// message.
    fn save(&self, settings: Settings) -> Result<(), String> {
        let mut config = self.config();
        config.language = settings.language;
        config.theme = settings.theme;
        config.check_updates = settings.check_updates;
        config.restore_tabs = settings.restore_tabs;
        config.terminal = settings.terminal.into();
        config.transfers = settings.transfers.into();
        config.shortcuts = settings
            .shortcuts
            .into_iter()
            .filter(|(id, keys)| config::valid_shortcut(id, keys))
            .collect();
        self.write(&config)
    }
}

fn message(config: &AppConfig, key: &str, error: &str) -> String {
    let language = config.language.unwrap_or_else(i18n::system_language);
    i18n::text(language, key, &[("error", error)])
}

/// A message for the status bar: a text key with its placeholders, so the
/// web view shows it in the current language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    key: &'static str,
    args: BTreeMap<&'static str, String>,
}

impl From<config::LoadProblem> for Notice {
    fn from(problem: config::LoadProblem) -> Self {
        let mut args = BTreeMap::from([("error", problem.error.to_string())]);
        let key = match problem.backup {
            Some(backup) => {
                args.insert("backup", backup.display().to_string());
                "status.config_backup"
            }
            None => "status.config_unreadable",
        };
        Self { key, args }
    }
}

/// The settings the web view shows and changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// `None` follows the system language.
    language: Option<Language>,
    theme: Theme,
    check_updates: bool,
    restore_tabs: bool,
    /// Keyboard shortcuts changed from their defaults (see
    /// [`AppConfig::shortcuts`]).
    shortcuts: BTreeMap<String, String>,
    terminal: TerminalSettings,
    transfers: TransferSettings,
    /// See [`AppConfig::editor`]. Only shown: saving the settings does not
    /// change it.
    #[serde(default)]
    editor: String,
}

/// See [`TransferConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferSettings {
    connections: u32,
    upload_limit: u32,
    download_limit: u32,
}

impl From<TransferConfig> for TransferSettings {
    fn from(config: TransferConfig) -> Self {
        Self {
            connections: config.connections,
            upload_limit: config.upload_limit,
            download_limit: config.download_limit,
        }
    }
}

impl From<TransferSettings> for TransferConfig {
    fn from(settings: TransferSettings) -> Self {
        Self {
            connections: settings.connections,
            upload_limit: settings.upload_limit,
            download_limit: settings.download_limit,
        }
        .sane()
    }
}

/// See [`TerminalConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSettings {
    font: String,
    font_size: u32,
    scheme: Scheme,
    scrollback: u32,
    server_clipboard: bool,
}

impl From<TerminalConfig> for TerminalSettings {
    fn from(config: TerminalConfig) -> Self {
        Self {
            font: config.font,
            font_size: config.font_size,
            scheme: config.scheme,
            scrollback: config.scrollback,
            server_clipboard: config.server_clipboard,
        }
    }
}

impl From<TerminalSettings> for TerminalConfig {
    fn from(settings: TerminalSettings) -> Self {
        Self {
            font: settings.font,
            font_size: settings.font_size,
            scheme: settings.scheme,
            scrollback: settings.scrollback,
            server_clipboard: settings.server_clipboard,
        }
        .sane()
    }
}

impl Settings {
    pub(crate) fn of(config: &AppConfig) -> Self {
        Self {
            language: config.language,
            theme: config.theme,
            check_updates: config.check_updates,
            restore_tabs: config.restore_tabs,
            shortcuts: config.shortcuts.clone(),
            terminal: config.terminal.clone().into(),
            transfers: config.transfers.into(),
            editor: config.editor.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
    author: &'static str,
    repository_url: &'static str,
}

/// The texts of one language.
#[derive(Debug, Serialize)]
pub struct TextsReply {
    language: Language,
    texts: &'static Texts,
}

impl TextsReply {
    fn of(language: Option<Language>) -> Self {
        let language = language.unwrap_or_else(i18n::system_language);
        Self {
            language,
            texts: i18n::texts(language),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Startup {
    app: AppInfo,
    settings: Settings,
    texts: TextsReply,
    /// The data folder, `None` when settings are not saved.
    data_folder: Option<String>,
    notice: Option<Notice>,
}

/// Everything the web view needs to draw its first frame.
#[tauri::command]
pub fn startup(state: tauri::State<'_, AppState>) -> Startup {
    let settings = Settings::of(&state.config());
    Startup {
        app: AppInfo {
            name: sondalink_core::APP_NAME,
            version: sondalink_core::VERSION,
            author: sondalink_core::AUTHOR,
            repository_url: sondalink_core::REPOSITORY_URL,
        },
        texts: TextsReply::of(settings.language),
        settings,
        data_folder: state
            .paths()
            .filter(|_| state.can_save)
            .map(|paths| paths.base().display().to_string()),
        notice: state.notice.clone(),
    }
}

/// The texts of `language`, or of the system language for `None`.
#[tauri::command]
pub fn texts(language: Option<Language>) -> TextsReply {
    TextsReply::of(language)
}

/// Stores the settings in `config.toml`.
#[tauri::command(async)]
pub fn save_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    connections: tauri::State<'_, Connections>,
    settings: Settings,
) -> Result<(), String> {
    let transfers = settings.transfers.into();
    // They are in use even when they cannot be saved.
    connections.transfers().set(transfers);
    let allowed = settings.check_updates && !state.config().check_updates;
    let saved = state.save(settings);
    if allowed {
        crate::updates::look_now(app);
    }
    saved
}

/// The saved commands.
#[tauri::command]
pub fn snippets(state: tauri::State<'_, AppState>) -> Vec<Snippet> {
    state.config().snippets.clone()
}

/// Saves the whole list of commands and returns it as it is now.
#[tauri::command(async)]
pub fn save_snippets(
    state: tauri::State<'_, AppState>,
    snippets: Vec<Snippet>,
) -> Result<Vec<Snippet>, String> {
    let snippets = config::sane_snippets(snippets);
    state.change_config(|config| config.snippets = snippets.clone())?;
    Ok(snippets)
}

/// What the window can open outside of itself. The web view names one of
/// these and never passes an address or a path.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outside {
    /// The project page.
    Repository,
    /// The form for a bug report.
    Issues,
    /// The page of the latest release.
    Release,
    /// The log file, in the file manager.
    Log,
}

/// Opens a page in the browser, or shows a file in the file manager.
#[tauri::command(async)]
pub fn open_outside(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    target: Outside,
) -> Result<(), String> {
    let repository = sondalink_core::REPOSITORY_URL;
    let opened = match target {
        Outside::Repository => app.opener().open_url(repository, None::<&str>),
        Outside::Issues => app
            .opener()
            .open_url(format!("{repository}/issues/new/choose"), None::<&str>),
        Outside::Release => app
            .opener()
            .open_url(format!("{repository}/releases/latest"), None::<&str>),
        Outside::Log => match state.paths() {
            Some(paths) => app.opener().reveal_item_in_dir(paths.log_file()),
            None => return Ok(()),
        },
    };
    opened.map_err(|error| {
        tracing::warn!("cannot open {target:?}: {error}");
        error.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(theme: Theme) -> Settings {
        Settings {
            language: Some(Language::Pl),
            theme,
            check_updates: false,
            restore_tabs: false,
            shortcuts: BTreeMap::from([
                ("tab.new".into(), "mod+n".into()),
                ("odd id".into(), "f1".into()),
            ]),
            terminal: TerminalConfig {
                font: "a;b".into(),
                font_size: 16,
                ..TerminalConfig::default()
            }
            .into(),
            transfers: TransferConfig {
                connections: 99,
                ..TransferConfig::default()
            }
            .into(),
            editor: "calc.exe".into(),
        }
    }

    #[test]
    fn settings_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let state = AppState::load(Some(paths.clone()));
        state.save(settings(Theme::Light)).unwrap();
        let again = AppState::load(Some(paths));
        let kept = Settings::of(&again.config());
        assert_eq!(kept.theme, Theme::Light);
        assert_eq!(kept.language, Some(Language::Pl));
        assert!(!kept.check_updates && !kept.restore_tabs);
        assert_eq!(kept.shortcuts.keys().collect::<Vec<_>>(), ["tab.new"]);
        assert_eq!((&*kept.terminal.font, kept.terminal.font_size), ("", 16));
        assert_eq!(kept.transfers.connections, 10);
        // Only a dialog of the system chooses a program.
        assert_eq!(kept.editor, "");
        assert_eq!(again.notice, None);
    }

    #[test]
    fn a_broken_file_is_replaced_only_after_it_was_copied() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::write(paths.config_file(), "theme = ").unwrap();
        let state = AppState::load(Some(paths.clone()));
        assert_eq!(state.notice.as_ref().unwrap().key, "status.config_backup");
        state.save(settings(Theme::Dark)).unwrap();
        let copy = paths.config_file().with_extension("toml.bak");
        assert_eq!(std::fs::read_to_string(copy).unwrap(), "theme = ");
    }

    #[test]
    fn a_file_that_cannot_be_copied_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        // Broken, and a folder is where the copy would go.
        std::fs::write(paths.config_file(), "theme = ").unwrap();
        std::fs::create_dir(paths.config_file().with_extension("toml.bak")).unwrap();
        let state = AppState::load(Some(paths.clone()));
        assert_eq!(
            state.notice.as_ref().unwrap().key,
            "status.config_unreadable"
        );
        state.save(settings(Theme::Dark)).unwrap();
        assert_eq!(state.config().theme, Theme::Dark);
        assert_eq!(
            std::fs::read_to_string(paths.config_file()).unwrap(),
            "theme = "
        );
    }

    #[test]
    fn a_failed_save_is_told_in_the_language_of_the_user() {
        let dir = tempfile::tempdir().unwrap();
        // A file is where the data folder should be.
        let base = dir.path().join("file");
        std::fs::write(&base, "x").unwrap();
        let state = AppState::load(None);
        let state = AppState {
            paths: Some(AppPaths::new(&base)),
            can_save: true,
            ..state
        };
        let error = state.save(settings(Theme::Dark)).unwrap_err();
        assert!(
            error.starts_with("Nie udało się zapisać ustawień"),
            "{error}"
        );
    }
}
