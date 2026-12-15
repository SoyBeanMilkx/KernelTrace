#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analysis;
mod reports;
mod commands;
mod diff;
mod taint;
mod slice;
mod wire;
#[cfg(target_os = "macos")]
mod macos;

use commands::{
	AppState, attach_so_image, find_memory, get_so_memory, cancel_ktr_filter, close_ktr_workspace, filter_ktr_steps, get_call_at_step,
	get_folded_call_position, get_ktr_calls, get_ktr_memory, get_ktr_status, get_ktr_steps,
	get_trace_strings, inspect_ktr_event, open_ktr_workspace, save_atr_workspace, search_ktr_calls,
};

fn main() {
	tauri::Builder::default()
		.manage(AppState::default())
		.manage(taint::Jobs::default())
		.manage(slice::Export::default())
		.manage(diff::Job::default())
		.manage(reports::Scan::default())
		.plugin(tauri_plugin_dialog::init())
		.setup(|_app| {
			#[cfg(target_os = "macos")]
			macos::route_quit(_app.handle());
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
			reports::analysis_report,
			reports::scan_recording,
			reports::cancel_recording_scan,
			reports::export_report,
			analysis::condition_page,
			analysis::get_notebook,
			analysis::edit_notebook,
			inspect_ktr_event,
			attach_so_image,
			get_so_memory,
			find_memory,
			open_ktr_workspace,
			commands::pending_archives,
			save_atr_workspace,
			close_ktr_workspace,
			get_ktr_status,
			get_ktr_steps,
			commands::get_ktr_invocations,
			get_ktr_calls,
			get_call_at_step,
			search_ktr_calls,
			get_folded_call_position,
			filter_ktr_steps,
			cancel_ktr_filter,
			get_ktr_memory,
			get_trace_strings,
			commands::filtered_position,
			diff::compare_traces,
			diff::compare_functions,
			diff::cancel_trace_diff,
			slice::export_slice,
			slice::cancel_slice_export,
			taint::start_taint,
			taint::advance_taint,
			taint::close_taint,
			commands::get_control_flow,
			commands::get_saved_control_flow,
			commands::store_control_flow,
			commands::cancel_control_flow,
			commands::trace_references
		])
		.run(tauri::generate_context!())
		.expect("failed to launch cortex gui");
}
