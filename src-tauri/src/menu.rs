//! The menu bar of macOS. Other systems have none, only the menus in the window.

use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Builder, Manager, Runtime};

use crate::commands::MenuLabels;

/// The system's own Quit would skip asking about changes, so this one closes the window.
const QUIT: &str = "quit";

fn defaults() -> MenuLabels {
    MenuLabels {
        app: "Altidumb".into(),
        about: "About Altidumb".into(),
        comments: "Not affiliated with or endorsed by Altium.".into(),
        hide: "Hide Altidumb".into(),
        hide_others: "Hide Others".into(),
        quit: "Quit Altidumb".into(),
        edit: "Edit".into(),
        cut: "Cut".into(),
        copy: "Copy".into(),
        paste: "Paste".into(),
    }
}

/// The macOS menu bar holds only what macOS expects there. The editors' own menus are in the
/// window, as in Altium, where their letters can be typed.
///
/// There is no Close item because its shortcut would close the window, not the document.
fn menu<R: Runtime>(app: &AppHandle<R>, labels: &MenuLabels) -> tauri::Result<Menu<R>> {
    let about = AboutMetadata {
        name: Some(labels.app.clone()),
        comments: Some(labels.comments.clone()),
        license: Some("MIT or Apache-2.0".into()),
        ..AboutMetadata::default()
    };
    let application = Submenu::with_items(
        app,
        &labels.app,
        true,
        &[
            &PredefinedMenuItem::about(app, Some(&labels.about), Some(about))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some(&labels.hide))?,
            &PredefinedMenuItem::hide_others(app, Some(&labels.hide_others))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, QUIT, &labels.quit, true, Some("Cmd+Q"))?,
        ],
    )?;
    // Without these, copying and pasting in text boxes doesn't work on macOS.
    let edit = Submenu::with_items(
        app,
        &labels.edit,
        true,
        &[
            &PredefinedMenuItem::cut(app, Some(&labels.cut))?,
            &PredefinedMenuItem::copy(app, Some(&labels.copy))?,
            &PredefinedMenuItem::paste(app, Some(&labels.paste))?,
        ],
    )?;
    Menu::with_items(app, &[&application, &edit])
}

/// Updates the macOS menu bar once the webview has loaded the user's language.
pub fn set_labels<R: Runtime>(app: &AppHandle<R>, labels: &MenuLabels) -> tauri::Result<()> {
    app.set_menu(menu(app, labels)?)?;
    Ok(())
}

/// Gives the app its menu bar.
pub fn add<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .menu(|app| menu(app, &defaults()))
        .on_menu_event(|app, event| {
            if let (true, Some(window)) = (event.id() == QUIT, app.get_webview_window("main")) {
                // Fails only if the window is already closing.
                let _ = window.close();
            }
        })
}
