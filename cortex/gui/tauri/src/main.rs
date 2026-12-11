#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod taint;
mod wire;

use commands::{
	AppState, attach_so_image, get_so_memory, cancel_ktr_filter, close_ktr_workspace, filter_ktr_steps, get_call_at_step,
	get_folded_call_position, get_ktr_calls, get_ktr_memory, get_ktr_status, get_ktr_steps,
	get_trace_strings, inspect_ktr_event, open_ktr_workspace, save_atr_workspace, search_ktr_calls,
};

fn main() {
	tauri::Builder::default()
		.manage(AppState::default())
		.manage(taint::Jobs::default())
		.plugin(tauri_plugin_dialog::init())
		.setup(|_app| {
			#[cfg(target_os = "windows")]
			{
				use tauri::Manager;
				if let Some(window) = _app.get_webview_window("main") {
					let _ = window.set_decorations(false);
					let _ = window.set_shadow(true);
				}
			}
			Ok(())
		})
		.invoke_handler(tauri::generate_handler![
			inspect_ktr_event,
			attach_so_image,
			get_so_memory,
			open_ktr_workspace,
			save_atr_workspace,
			close_ktr_workspace,
			get_ktr_status,
			get_ktr_steps,
			get_ktr_calls,
			get_call_at_step,
			search_ktr_calls,
			get_folded_call_position,
			filter_ktr_steps,
			cancel_ktr_filter,
			get_ktr_memory,
			get_trace_strings,
			commands::filtered_position,
			taint::start_taint,
			taint::advance_taint,
			taint::close_taint,
			commands::trace_references
		])
		.run(tauri::generate_context!())
		.expect("failed to launch cortex gui");
}
