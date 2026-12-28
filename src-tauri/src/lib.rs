//! The application window and the commands its interface uses.

mod commands;
mod workspace;

use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime};
use workspace::Workspace;

/// The system's own Quit would skip asking about changes, so this one closes the window.
const QUIT: &str = "quit";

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
            &MenuItem::with_id(app, QUIT, "Quit Altidumb", true, Some("Cmd+Q"))?,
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
            commands::validate,
            commands::check_rules,
            commands::rule_sets,
            commands::stack,
            commands::classes,
            commands::teardrop_options,
            commands::plan_teardrops,
            commands::make_output,
            commands::export_pdf,
            commands::copied,
            commands::rules,
            commands::matching,
            commands::locked,
            commands::route,
            commands::pairs,
            commands::route_pair,
            commands::tune,
            commands::net_lengths,
            commands::polygons,
            commands::planes,
            commands::plane_at,
            commands::route_start,
            commands::route_sizes,
            commands::annotate,
            commands::compare_board,
            commands::compare_schematic,
            commands::update_board,
            commands::bill_of_materials,
            commands::export_bill,
            commands::similar,
            commands::open_document,
            commands::close_document,
            commands::edit,
            commands::step,
            commands::preview,
            commands::preview_properties,
            commands::copy,
            commands::show_texts,
            commands::save,
            commands::new_document,
            commands::connection,
            commands::followers,
            commands::choose_part,
            commands::page_info,
            commands::page_scene,
            commands::hit,
            commands::select_area,
            commands::select_among,
            commands::named,
            commands::select_group,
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
    let builder = builder.menu(menu).on_menu_event(|app, event| {
        if let (true, Some(window)) = (event.id() == QUIT, app.get_webview_window("main")) {
            // Fails only if the window is already closing.
            let _ = window.close();
        }
    });
    builder
        .run(tauri::generate_context!())
        .expect("could not start Altidumb");
}
