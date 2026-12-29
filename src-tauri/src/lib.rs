use std::ffi::OsString;
use std::path::PathBuf;

use clap::Parser;
use cuadisk_core::{
    current_platform_capabilities, is_portable_mode, load_settings, resolve_settings_path,
    ElevationModel,
};

pub mod cli;
mod commands;

#[cfg(windows)]
fn attach_parent_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

#[cfg(any(target_os = "macos", test))]
fn build_macos_menu<R: tauri::Runtime>(
    handle: &tauri::AppHandle<R>,
) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{MenuBuilder, SubmenuBuilder};

    let app_menu = SubmenuBuilder::new(handle, "cuadisk")
        .about(None)
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;

    let edit_menu = SubmenuBuilder::new(handle, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    let window_menu = SubmenuBuilder::new(handle, "Window")
        .minimize()
        .maximize()
        .separator()
        .close_window()
        .build()?;

    MenuBuilder::new(handle)
        .item(&app_menu)
        .item(&edit_menu)
        .item(&window_menu)
        .build()
}

pub fn entry() -> i32 {
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    if cli::should_attach_console(&raw_args) {
        attach_parent_console();
    }

    let args = match cli::CliArgs::try_parse_from(&raw_args) {
        Ok(parsed) => parsed,
        Err(err) => {
            let code = err.exit_code();
            let _ = err.print();
            return code;
        }
    };

    if args.is_headless() {
        return match cli::run_headless(&args) {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("cuadisk error: {err}");
                1
            }
        };
    }

    let exe_dir = commands::current_exe_dir();
    let settings_path = resolve_settings_path(&exe_dir);
    let portable_mode = is_portable_mode(&exe_dir);
    let settings = load_settings(&settings_path).unwrap_or_default();

    if !args.elevated_relaunch
        && current_platform_capabilities().elevation_model == ElevationModel::UacAdmin
        && settings.always_elevate
        && !commands::is_process_elevated()
    {
        let mut relaunch_args = vec!["--elevated-relaunch".to_owned()];
        relaunch_args.extend(args.targets.iter().cloned());
        if commands::launch_elevated_self_with_args(&relaunch_args).is_ok() {
            return 0;
        }
    }

    run_gui(args.targets, settings_path, portable_mode);
    0
}

pub fn run() {
    let exe_dir = commands::current_exe_dir();
    run_gui(
        Vec::new(),
        resolve_settings_path(&exe_dir),
        is_portable_mode(&exe_dir),
    );
}

pub fn run_gui(initial_targets: Vec<String>, settings_path: PathBuf, portable_mode: bool) {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::AppState::with_startup(
            initial_targets,
            settings_path,
            portable_mode,
        ))
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                let menu = build_macos_menu(app.handle())?;
                app.set_menu(menu)?;
            }
            #[cfg(not(target_os = "macos"))]
            let _ = app;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                use tauri::Manager;
                window
                    .app_handle()
                    .state::<commands::AppState>()
                    .cancel_all_active();
                #[cfg(target_os = "macos")]
                window.app_handle().exit(0);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_initial_targets,
            commands::get_platform_capabilities,
            commands::check_disk_access,
            commands::open_disk_access_settings,
            commands::load_settings_cmd,
            commands::save_settings_cmd,
            commands::set_explorer_context_menu,
            commands::is_elevated,
            commands::relaunch_as_admin,
            commands::pick_folder,
            commands::pick_save_file,
            commands::pick_open_file,
            commands::get_drives,
            commands::list_ssh_hosts,
            commands::start_scan,
            commands::start_ssh_scan,
            commands::set_ssh_read_only,
            commands::open_ssh_terminal_cmd,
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
            commands::cancel_op,
            commands::open_explorer,
            commands::open_terminal,
            commands::show_properties,
            commands::save_snapshot_cmd,
            commands::open_snapshot_tab,
            commands::compare_snapshot_cmd,
            commands::sync_auto_baseline_cmd,
            commands::export_report,
            commands::import_csv_scan,
            commands::get_system_bloat,
            commands::get_windows_bloat,
            commands::launch_system_tool,
            commands::launch_windows_tool,
        ])
        .run(tauri::generate_context!())
        .expect("error while running cuadisk");
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_build_embeds_frontend_dist_assets_instead_of_localhost_dev_url() {
        const {
            assert!(
                !cfg!(dev),
                "default/release build must enable tauri/custom-protocol so cuadisk.exe embeds ../dist instead of connecting to localhost"
            );
        }
        let ctx: tauri::Context<tauri::Wry> = tauri::generate_context!();
        let index = ctx.assets().get(&"index.html".into());
        assert!(
            index.is_some(),
            "embedded Tauri asset bundle must include index.html from ../dist"
        );
    }

    #[test]
    fn macos_menu_builder_typechecks_with_tauri_wry() {
        let _: fn(&tauri::AppHandle<tauri::Wry>) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> =
            super::build_macos_menu::<tauri::Wry>;
    }
}
