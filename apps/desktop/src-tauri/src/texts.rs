//! The few strings the native side shows itself (tray menu, notifications), in the language chosen in the
//! settings (the OS language by default).

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

/// The language setting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum LanguageChoice {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "pl")]
    Polish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Polish,
}

impl Language {
    fn of_system() -> Self {
        match sys_locale::get_locale() {
            Some(locale) if locale.to_lowercase().starts_with("pl") => Self::Polish,
            _ => Self::English,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Texts(pub Language);

impl Texts {
    pub fn of(settings: &Settings) -> Self {
        Self(match settings.language {
            LanguageChoice::System => Language::of_system(),
            LanguageChoice::English => Language::English,
            LanguageChoice::Polish => Language::Polish,
        })
    }

    fn pick(self, en: &'static str, pl: &'static str) -> &'static str {
        match self.0 {
            Language::English => en,
            Language::Polish => pl,
        }
    }

    #[cfg(desktop)]
    pub fn show(self) -> &'static str {
        self.pick("Show FastFile", "Pokaż FastFile")
    }
    #[cfg(desktop)]
    pub fn open_downloads(self) -> &'static str {
        self.pick("Open received files", "Otwórz odebrane pliki")
    }
    #[cfg(desktop)]
    pub fn quit(self) -> &'static str {
        self.pick("Quit", "Zakończ")
    }
    #[cfg(desktop)]
    pub fn tooltip(self) -> &'static str {
        self.pick("FastFile: ready to receive", "FastFile: gotowy do odbioru")
    }

    pub fn incoming_title(self, alias: &str) -> String {
        match self.0 {
            Language::English => format!("{alias} wants to send you something"),
            Language::Polish => format!("{alias} chce Ci coś wysłać"),
        }
    }
    pub fn incoming_body(self, files: usize, size: &str) -> String {
        match self.0 {
            Language::English => format!("{files} file(s), {size}. Open FastFile to accept."),
            Language::Polish => format!("Pliki: {files}, {size}. Otwórz FastFile, aby zaakceptować."),
        }
    }
    /// A text message is on its way (it follows the request).
    pub fn text_coming(self) -> &'static str {
        self.pick("A text message. Open FastFile to accept.", "Wiadomość tekstowa. Otwórz FastFile, aby zaakceptować.")
    }
    /// A text message: its first line, shortened.
    pub fn text_body(self, text: &str) -> String {
        let line = text.lines().next().unwrap_or_default();
        let mut preview: String = line.chars().take(120).collect();
        if preview.len() < text.trim_end().len() {
            preview.push('…');
        }
        match self.0 {
            Language::English => format!("Text: {preview}"),
            Language::Polish => format!("Tekst: {preview}"),
        }
    }
    pub fn received_title(self, alias: &str) -> String {
        match self.0 {
            Language::English => format!("Received from {alias}"),
            Language::Polish => format!("Odebrano od: {alias}"),
        }
    }
    pub fn received_body(self, files: usize, size: &str) -> String {
        match self.0 {
            Language::English => format!("{files} file(s), {size}, SHA-256 verified"),
            Language::Polish => format!("Pliki: {files}, {size}, SHA-256 zweryfikowane"),
        }
    }
    pub fn failed_title(self) -> &'static str {
        self.pick("Transfer failed", "Transfer nie powiódł się")
    }
}

/// 1536 → "1.5 KB" (same rule as the UI).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_language_overrides_the_system() {
        let title = |language| Texts::of(&Settings { language, ..Settings::default() }).failed_title();
        assert_eq!(title(LanguageChoice::English), "Transfer failed");
        assert_eq!(title(LanguageChoice::Polish), "Transfer nie powiódł się");
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(250 * 1024 * 1024), "250 MB");
    }
}
