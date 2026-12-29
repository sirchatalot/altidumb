//! The application window and the commands its interface uses.

mod commands;
pub mod mcp;
#[cfg(target_os = "macos")]
mod menu;
#[cfg(target_os = "macos")]
mod quit;
mod workspace;

use tauri::Runtime;
use workspace::Workspace;

/// The app without its window, so that tests can use its commands too.
pub fn builder<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .manage(Workspace::default())
        .invoke_handler(tauri::generate_handler![
            commands::open_project,
            commands::project_settings,
            commands::project_variants,
            commands::set_project_variants,
            commands::project_parts,
            commands::not_fitted,
            commands::set_project_settings,
            commands::hierarchy,
            commands::validate,
            commands::check_rules,
            commands::rule_sets,
            commands::stack,
            commands::pins,
            commands::component_problems,
            commands::board_information,
            commands::before_order,
            commands::length_of,
            commands::nearest,
            commands::export_step,
            commands::border,
            commands::border_after,
            commands::classes,
            commands::teardrop_options,
            commands::plan_teardrops,
            commands::make_output,
            commands::export_pdf,
            commands::print_documents,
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
            commands::colored_nets,
            commands::personal_information,
            commands::clean_copies,
            commands::project_nets,
            commands::set_net_colors,
            commands::clear_net_colors,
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
            commands::show,
            commands::board_file,
            commands::list_objects,
            commands::save,
            commands::new_document,
            commands::make_library,
            commands::create_project,
            commands::create_file,
            commands::sheet_ports,
            commands::part_rows,
            commands::sheet_symbol,
            commands::create_sheet,
            commands::add_to_project,
            commands::remove_from_project,
            commands::connection,
            commands::followers,
            commands::choose_part,
            commands::choose_footprint,
            commands::available_components,
            commands::choose_model,
            commands::read_picture,
            commands::choose_picture,
            commands::page_info,
            commands::page_scene,
            commands::board_solid,
            commands::design_footprint,
            commands::design_symbol,
            commands::board_models,
            commands::hit,
            commands::select_area,
            commands::select_by_line,
            commands::select_among,
            commands::named,
            commands::select_group,
            commands::describe,
            commands::net_objects,
            commands::find_text,
            commands::replaceable,
            commands::cross_probe,
            commands::counterparts,
            commands::startup,
            commands::finish_benchmark,
        ])
}

pub fn run() {
    // Finding all fonts takes Windows a second or two, which the first file would have to wait for.
    std::thread::spawn(engine::load_fonts);
    let builder = builder(tauri::Builder::default()).plugin(tauri_plugin_dialog::init());
    #[cfg(target_os = "macos")]
    let builder = menu::add(builder).setup(|app| {
        quit::ask_first(app.handle());
        Ok(())
    });
    builder
        .run(tauri::generate_context!())
        .expect("could not start Altidumb");
}
