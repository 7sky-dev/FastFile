//! User preferences of the desktop app, stored next to the identity as `desktop-settings.json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::texts::LanguageChoice;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
#[allow(clippy::struct_excessive_bools, reason = "independent on/off preferences, one per switch in the UI")]
pub struct Settings {
    /// Name shown to other devices. `None` uses the computer's name.
    pub alias: Option<String>,
    /// `None` uses `~/Downloads/FastFile`.
    pub download_directory: Option<PathBuf>,
    /// Accept transfers from trusted devices without asking.
    pub auto_accept_trusted: bool,
    /// System notifications for incoming and finished transfers.
    pub notifications: bool,
    /// Closing the window keeps FastFile running in the tray, ready to receive.
    pub close_to_tray: bool,
    /// Keep a list of finished transfers (`history.json`).
    pub keep_history: bool,
    /// Look for a new version at start (desktop builds with an update server only).
    pub check_updates: bool,
    /// Language of the UI, the tray menu and the notifications.
    pub language: LanguageChoice,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            alias: None,
            download_directory: None,
            auto_accept_trusted: false,
            notifications: true,
            close_to_tray: true,
            keep_history: true,
            check_updates: true,
            language: LanguageChoice::System,
        }
    }
}

impl Settings {
    pub fn load(home: &Path) -> Self {
        std::fs::read(file(home)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(home)?;
        let temp = file(home).with_extension("json.tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temp, file(home))
    }

    /// Trims the alias and checks the folder, so bad input never reaches the engine.
    pub fn validated(mut self) -> Result<Self, String> {
        self.alias = self.alias.map(|alias| alias.trim().chars().take(64).collect()).filter(|a: &String| !a.is_empty());
        if let Some(directory) = &self.download_directory {
            if !directory.is_absolute() {
                return Err("the download folder must be an absolute path".into());
            }
            std::fs::create_dir_all(directory)
                .map_err(|error| format!("cannot use {}: {error}", directory.display()))?;
        }
        Ok(self)
    }
}

fn file(home: &Path) -> PathBuf {
    home.join("desktop-settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_files_give_defaults() {
        let dir = tempfile_dir();
        assert_eq!(Settings::load(&dir), Settings::default());
        std::fs::write(dir.join("desktop-settings.json"), "{ not json").unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
    }

    #[test]
    fn files_from_before_the_language_setting_still_load() {
        let settings: Settings = serde_json::from_str(r#"{"alias":"Studio","closeToTray":false}"#).unwrap();
        assert_eq!(settings.language, LanguageChoice::System);
        assert_eq!(settings.alias.as_deref(), Some("Studio"));
        let chosen: Settings = serde_json::from_str(r#"{"language":"pl"}"#).unwrap();
        assert_eq!(chosen.language, LanguageChoice::Polish);
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let dir = tempfile_dir();
        let settings = Settings { alias: Some("Studio".into()), auto_accept_trusted: true, ..Settings::default() };
        settings.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), settings);
    }

    #[test]
    fn validation_trims_the_alias_and_rejects_relative_folders() {
        let settings = Settings { alias: Some("   ".into()), ..Settings::default() }.validated().unwrap();
        assert_eq!(settings.alias, None);
        let relative = Settings { download_directory: Some("inbox".into()), ..Settings::default() };
        assert!(relative.validated().is_err());
    }

    fn tempfile_dir() -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("fastfile-settings-{}", std::process::id()))
            .join(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
