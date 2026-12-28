#[tauri::command]
fn app_name() -> &'static str {
    cuadisk_core::APP_NAME
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_name])
        .run(tauri::generate_context!())
        .expect("error while running cuadisk");
}
