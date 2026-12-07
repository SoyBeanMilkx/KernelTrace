#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

use commands::{AppState, get_ktr_maps, inspect_ktr_header, open_ktr_workspace};

fn main() {
	tauri::Builder::default()
		.manage(AppState::default())
		.plugin(tauri_plugin_dialog::init())
		.invoke_handler(tauri::generate_handler![
			inspect_ktr_header,
			open_ktr_workspace,
			get_ktr_maps
		])
		.run(tauri::generate_context!())
		.expect("failed to launch cortex gui");
}
