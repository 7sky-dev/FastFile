//! The tray icon: FastFile keeps receiving while its window is closed.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::commands::open_download_folder;
use crate::state::{AppState, show_window};
use crate::texts::Texts;

const ID: &str = "main";

fn menu(app: &AppHandle, texts: Texts) -> tauri::Result<Menu<Wry>> {
    let show = MenuItem::with_id(app, "show", texts.show(), true, None::<&str>)?;
    let downloads = MenuItem::with_id(app, "downloads", texts.open_downloads(), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", texts.quit(), true, None::<&str>)?;
    Menu::with_items(app, &[&show, &downloads, &PredefinedMenuItem::separator(app)?, &quit])
}

/// The language changed.
pub fn translate(app: &AppHandle, texts: Texts) -> tauri::Result<()> {
    let Some(tray) = app.tray_by_id(ID) else { return Ok(()) };
    tray.set_menu(Some(menu(app, texts)?))?;
    tray.set_tooltip(Some(texts.tooltip()))
}

pub fn create(app: &AppHandle, texts: Texts) -> tauri::Result<()> {
    let menu = menu(app, texts)?;
    let mut tray = TrayIconBuilder::with_id(ID)
        .tooltip(texts.tooltip())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_window(app),
            "downloads" => {
                let downloads = app.state::<AppState>().engine.download_directory();
                let _ = open_download_folder(app, &downloads);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}
