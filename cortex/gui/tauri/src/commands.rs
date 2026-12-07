use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use cortex_core::model::{CallGraph, MapRegionInfo, TraceSessionInfo, TraceStep};
use cortex_core::{DecodeOptions, KtrFile, analyze_window, inspect_file};
use serde::Serialize;
use tauri::State;

const DEFAULT_GUI_MAX_STEPS: u64 = 50_000;

#[derive(Default)]
pub struct AppState {
	pub maps: Mutex<Vec<MapRegionInfo>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspacePayload {
	pub session: TraceSessionInfo,
	#[serde(rename = "stepsByTid")]
	pub steps_by_tid: BTreeMap<u32, Vec<TraceStep>>,
	#[serde(rename = "callGraphsByTid")]
	pub call_graphs_by_tid: BTreeMap<u32, CallGraph>,
	pub maps: Vec<MapRegionInfo>,
}

#[tauri::command]
pub fn inspect_ktr_header(path: String) -> Result<TraceSessionInfo, String> {
	inspect_file(&path, None).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_ktr_workspace(
	state: State<'_, AppState>,
	path: String,
	main_so: Option<String>,
	start_step: Option<u64>,
	max_steps: Option<u64>,
) -> Result<WorkspacePayload, String> {
	let mut ktr = KtrFile::open(&path).map_err(|e| e.to_string())?;
	if let Some(so_path) = main_so.as_deref() {
		if !so_path.is_empty() {
			ktr.attach_main_so(Path::new(so_path))
				.map_err(|e| e.to_string())?;
		}
	}

	let opts = DecodeOptions {
		start_step: start_step.unwrap_or(0),
		max_steps: Some(max_steps.unwrap_or(DEFAULT_GUI_MAX_STEPS)),
		..DecodeOptions::default()
	};
	let analysis = analyze_window(&ktr, &opts).map_err(|e| e.to_string())?;

	if let Ok(mut guard) = state.maps.lock() {
		*guard = analysis.maps.clone();
	}

	Ok(WorkspacePayload {
		session: analysis.session,
		steps_by_tid: analysis.steps_by_tid,
		call_graphs_by_tid: analysis.call_graphs_by_tid,
		maps: analysis.maps,
	})
}

#[tauri::command]
pub fn get_ktr_maps(state: State<'_, AppState>) -> Result<Vec<MapRegionInfo>, String> {
	state
		.maps
		.lock()
		.map(|g| g.clone())
		.map_err(|e| e.to_string())
}
