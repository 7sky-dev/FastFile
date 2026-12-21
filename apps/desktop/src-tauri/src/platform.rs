//! What differs between desktop and mobile builds of the same app.

use std::path::PathBuf;

use fastfile_core::files::FileSource;
use fastfile_core::home::Home;
use fastfile_core::messages::DeviceType;
use tauri::AppHandle;

/// Where the identity, trusted devices and settings live.
///
/// On desktops the identity's private key goes to the OS keychain. Phones keep it in the app's
/// private data folder, which other apps cannot read.
pub fn home(app: &AppHandle) -> Home {
    #[cfg(desktop)]
    {
        let _ = app;
        fastfile_core::keychain::Keychain::default_home()
    }
    #[cfg(mobile)]
    {
        use tauri::Manager;
        let directory = app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from("."));
        Home::new(directory.join("fastfile"))
    }
}

pub const DEVICE_TYPE: DeviceType = if cfg!(mobile) { DeviceType::Mobile } else { DeviceType::Desktop };

/// The default folder for received files.
pub fn default_download_directory(app: &AppHandle) -> PathBuf {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        // The shared Download folder, where people (and their file manager) look. Apps may create
        // their own files there without a storage permission (Android 11+); otherwise fall back
        // to the app's own folder, which is always writable.
        let shared = app.path().home_dir().map(|storage| storage.join("Download").join("FastFile"));
        match shared {
            Ok(folder) if std::fs::create_dir_all(&folder).is_ok() && writable(&folder) => folder,
            _ => app.path().download_dir().unwrap_or_else(|_| PathBuf::from(".")).join("FastFile"),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        fastfile_core::home::default_download_directory()
    }
}

#[cfg(target_os = "android")]
fn writable(folder: &std::path::Path) -> bool {
    let probe = folder.join(".fastfile-write-test");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

/// Turns what the file picker or drag & drop gave the UI into files to send. On Android the
/// picker returns `content://` URIs, which can only be opened through the system.
pub async fn file_sources(app: &AppHandle, paths: Vec<String>) -> fastfile_core::Result<Vec<FileSource>> {
    let mut sources = Vec::with_capacity(paths.len());
    let mut on_disk = Vec::new();
    for path in paths {
        #[cfg(mobile)]
        if path.starts_with("content://") || path.starts_with("file://") {
            sources.push(open_uri(app, &path)?);
            continue;
        }
        on_disk.push(PathBuf::from(path));
    }
    let _ = app;
    sources.extend(FileSource::collect(&on_disk).await?);
    Ok(sources)
}

/// What to call a picked file in the UI. Android's `content://` URIs carry no readable name
/// (`…/document/image%3A1042`), so the system is asked for it.
pub fn display_name(app: &AppHandle, path: &str) -> String {
    #[cfg(mobile)]
    if path.starts_with("content://") {
        use tauri::Manager;
        if let Some(name) = app.path().file_name(path) {
            return name;
        }
    }
    let _ = app;
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(trimmed).to_owned()
}

#[cfg(mobile)]
fn open_uri(app: &AppHandle, uri: &str) -> fastfile_core::Result<FileSource> {
    use tauri::Manager;
    use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

    let url = tauri::Url::parse(uri)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid file URI"))?;
    let mut options = OpenOptions::new();
    options.read(true);
    let file = app.fs().open(FilePath::Url(url), options)?;
    let name = app.path().file_name(uri).unwrap_or_else(|| "file".into());
    FileSource::from_open_file(file, &name, uri)
}
