//! An image in the clipboard (a screenshot, a copied picture) becomes a file to send.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

/// Pasted images are kept this long: long enough for any transfer that sends them.
const KEEP_FOR: Duration = Duration::from_hours(24);

/// Saves the clipboard's image as a PNG named `name` and returns its path, or `None` when the
/// clipboard holds no image. The UI picks the name, because it knows the local time and language.
#[tauri::command]
pub async fn paste_image(app: AppHandle, name: String) -> Result<Option<PathBuf>, String> {
    let Ok(image) = app.clipboard().read_image() else { return Ok(None) };
    let (width, height, rgba) = (image.width(), image.height(), image.rgba().to_vec());
    let directory = app.path().app_cache_dir().map_err(|_| "no cache folder".to_owned())?.join("clipboard");
    let path = directory.join(file_name(&name));
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&directory)?;
        remove_old(&directory);
        let image = image::RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| std::io::Error::other("the clipboard image has an unexpected size"))?;
        image.save_with_format(&path, image::ImageFormat::Png).map_err(std::io::Error::other)?;
        Ok(Some(path))
    })
    .await
    .map_err(|_| "saving the image stopped".to_owned())?
    .map_err(|error: std::io::Error| error.to_string())
}

/// A safe file name ending in `.png`: no folders, nothing the file system refuses.
fn file_name(name: &str) -> String {
    let base: String = name
        .trim_end_matches(".png")
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c })
        .take(100)
        .collect();
    let base = base.trim().trim_matches('.');
    format!("{}.png", if base.is_empty() { "clipboard" } else { base })
}

/// Best effort: images pasted earlier, which were sent (or not) long ago.
fn remove_old(directory: &Path) {
    let Ok(entries) = std::fs::read_dir(directory) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| now.duration_since(modified).unwrap_or_default() > KEEP_FOR);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn names_are_plain_png_files() {
        assert_eq!(file_name("Screenshot 2026-12-20 14.03.05"), "Screenshot 2026-12-20 14.03.05.png");
        assert_eq!(file_name("../../a:b.png"), "-..-a-b.png");
        assert_eq!(file_name(" .. "), "clipboard.png");
    }
}
