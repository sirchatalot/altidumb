//! The application window and the commands its interface uses.

mod commands;
mod git;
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
            commands::projects::open_project,
            commands::projects::close_project,
            commands::projects::project_settings,
            commands::projects::project_variants,
            commands::projects::set_project_variants,
            commands::projects::project_parts,
            commands::projects::not_fitted,
            commands::projects::set_project_settings,
            commands::projects::hierarchy,
            commands::projects::validate,
            commands::boards::check_rules,
            commands::boards::rule_sets,
            commands::boards::stack,
            commands::pages::pins,
            commands::boards::component_problems,
            commands::boards::board_information,
            commands::boards::before_order,
            commands::boards::length_of,
            commands::boards::nearest,
            commands::output::export_step,
            commands::boards::border,
            commands::boards::border_after,
            commands::boards::board_regions,
            commands::boards::classes,
            commands::boards::teardrop_options,
            commands::boards::plan_teardrops,
            commands::output::make_output,
            commands::output::export_pdf,
            commands::output::print_documents,
            commands::documents::copied,
            commands::boards::rules,
            commands::boards::matching,
            commands::boards::locked,
            commands::boards::route,
            commands::boards::pairs,
            commands::boards::route_pair,
            commands::boards::tune,
            commands::boards::net_lengths,
            commands::boards::polygons,
            commands::boards::planes,
            commands::boards::plane_at,
            commands::boards::route_start,
            commands::boards::route_sizes,
            commands::projects::annotate,
            commands::projects::compare_board,
            commands::projects::colored_nets,
            commands::output::personal_information,
            commands::output::clean_copies,
            commands::projects::project_nets,
            commands::projects::set_net_colors,
            commands::projects::clear_net_colors,
            commands::projects::update_board,
            commands::projects::check_changes,
            commands::output::bill_of_materials,
            commands::output::export_bill,
            commands::pages::similar,
            commands::documents::open_document,
            commands::documents::refresh_document,
            commands::documents::set_variant,
            commands::documents::close_document,
            commands::documents::edit,
            commands::documents::step,
            commands::documents::preview,
            commands::documents::preview_properties,
            commands::documents::default_properties,
            commands::documents::copy,
            commands::documents::show,
            commands::boards::board_file,
            commands::pages::list_objects,
            commands::documents::save,
            commands::documents::new_document,
            commands::documents::new_drawing,
            commands::versions::version_status,
            commands::versions::revisions,
            commands::versions::compare_revisions,
            commands::versions::repository_programs,
            commands::versions::repository,
            commands::versions::commit_files,
            commands::versions::tag_revision,
            commands::versions::switch_branch,
            commands::versions::fetch_revisions,
            commands::versions::pull_revisions,
            commands::versions::push_revisions,
            commands::versions::restore_revision,
            commands::documents::changed_outside,
            commands::documents::reload_document,
            commands::versions::open_revision,
            commands::documents::import_board,
            commands::documents::make_library,
            commands::projects::create_project,
            commands::projects::import_kicad,
            commands::documents::create_file,
            commands::documents::sheet_ports,
            commands::projects::part_rows,
            commands::documents::sheet_symbol,
            commands::documents::create_sheet,
            commands::projects::add_to_project,
            commands::projects::remove_from_project,
            commands::documents::connection,
            commands::documents::followers,
            commands::documents::choose_part,
            commands::documents::choose_footprint,
            commands::documents::available_components,
            commands::documents::choose_model,
            commands::documents::read_picture,
            commands::documents::choose_picture,
            commands::pages::page_info,
            commands::pages::page_scene,
            commands::boards::board_solid,
            commands::documents::design_footprint,
            commands::documents::design_symbol,
            commands::documents::set_schematic_display,
            commands::boards::board_models,
            commands::pages::hit,
            commands::pages::select_area,
            commands::pages::select_by_line,
            commands::pages::select_among,
            commands::pages::named,
            commands::pages::select_group,
            commands::pages::describe,
            commands::pages::net_objects,
            commands::pages::find_text,
            commands::pages::replaceable,
            commands::pages::cross_probe,
            commands::pages::counterparts,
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
