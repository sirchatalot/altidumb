//! The application window and the commands its interface uses.

mod commands;
mod workspace;

use tauri::menu::{AboutMetadata, Menu, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Runtime};
use workspace::Workspace;

/// The macOS menu bar holds only what macOS expects there. The editors' own menus are in the
/// window, as in Altium, where their letters can be typed.
///
/// There is no Close item because its shortcut would close the window, not the document.
fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let about = AboutMetadata {
        comments: Some("Not affiliated with or endorsed by Altium.".into()),
        license: Some("MIT or Apache-2.0".into()),
        ..AboutMetadata::default()
    };
    let application = Submenu::with_items(
        app,
        "Altidumb",
        true,
        &[
            &PredefinedMenuItem::about(app, None, Some(about))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, None)?,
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

/// The app without its window, so that tests can use its commands too.
pub fn builder<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .manage(Workspace::default())
        .invoke_handler(tauri::generate_handler![
            commands::open_project,
            commands::hierarchy,
            commands::open_document,
            commands::close_document,
            commands::page_info,
            commands::page_scene,
            commands::hit,
            commands::select_area,
            commands::describe,
            commands::net_objects,
            commands::find_text,
            commands::cross_probe,
            commands::startup,
            commands::finish_benchmark,
        ])
}

pub fn run() {
    let builder = builder(tauri::Builder::default()).plugin(tauri_plugin_dialog::init());
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu);
    builder
        .run(tauri::generate_context!())
        .expect("could not start Altidumb");
}
