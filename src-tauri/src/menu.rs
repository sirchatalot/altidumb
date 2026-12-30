//! The menu bar of macOS. Other systems have none, only the menus in the window.

use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Builder, Manager, Runtime};

/// The system's own Quit would skip asking about changes, so this one closes the window.
const QUIT: &str = "quit";

/// The macOS menu bar holds only what macOS expects there. The editors' own menus are in the
/// window, as in Altium, where their letters can be typed.
///
/// There is no Close item because its shortcut would close the window, not the document.
fn menu<R: Runtime>(app: &AppHandle<R>, name: &str) -> tauri::Result<Menu<R>> {
    // Keep the system's own translations unless the app uses its Australian name.
    let changed = name == "Altidum";
    let about = AboutMetadata {
        name: changed.then(|| name.into()),
        comments: Some("Not affiliated with or endorsed by Altium.".into()),
        license: Some("MIT or Apache-2.0".into()),
        ..AboutMetadata::default()
    };
    let application = Submenu::with_items(
        app,
        name,
        true,
        &[
            &PredefinedMenuItem::about(app, changed.then_some("About Altidum"), Some(about))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, changed.then_some("Hide Altidum"))?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, QUIT, format!("Quit {name}"), true, Some("Cmd+Q"))?,
        ],
    )?;
    // Without these, copying and pasting in text boxes doesn't work on macOS.
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&application, &edit])
}

/// The webview has read the language preference, which is unavailable at launch.
pub fn australian<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    app.set_menu(menu(app, "Altidum")?)?;
    Ok(())
}

/// Gives the app its menu bar.
pub fn add<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .menu(|app| menu(app, "Altidumb"))
        .on_menu_event(|app, event| {
            if let (true, Some(window)) = (event.id() == QUIT, app.get_webview_window("main")) {
                // Fails only if the window is already closing.
                let _ = window.close();
            }
        })
}
