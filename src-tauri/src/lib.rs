mod commands;

pub fn run() {
    tauri::Builder::default()
        .manage(commands::AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::is_elevated,
            commands::relaunch_as_admin,
            commands::pick_folder,
            commands::pick_save_file,
            commands::pick_open_file,
            commands::get_drives,
            commands::start_scan,
            commands::cancel_scan,
            commands::rescan_branch,
            commands::close_scan,
            commands::set_tree_filter,
            commands::clear_tree_filter,
            commands::get_tree_children,
            commands::get_file_view,
            commands::get_extensions_summary,
            commands::get_age_distribution,
            commands::compute_charts,
            commands::compute_treemap,
            commands::search_nodes,
            commands::get_dev_sweeper_items,
            commands::start_duplicate_scan,
            commands::cancel_duplicate_scan,
            commands::smart_select_duplicates,
            commands::dedup_hardlink,
            commands::start_owner_scan,
            commands::cancel_owner_scan,
            commands::get_nodes_by_ids,
            commands::delete_nodes,
            commands::move_nodes,
            commands::copy_nodes,
            commands::zip_nodes,
            commands::open_explorer,
            commands::open_terminal,
            commands::show_properties,
            commands::save_snapshot_cmd,
            commands::open_snapshot_tab,
            commands::compare_snapshot_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running cuadisk");
}
