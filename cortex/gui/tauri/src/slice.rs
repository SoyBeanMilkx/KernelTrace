use crate::commands::AppState;
use cortex_core::engine::taint::{
	Request,
	export::{Progress, Summary},
};
use std::path::PathBuf;
use std::sync::{
	Arc,
	atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{State, ipc::Channel};

#[derive(Default)]
pub struct Export(Arc<AtomicU64>);

#[tauri::command]
pub async fn export_slice(
	state: State<'_, AppState>,
	export: State<'_, Export>,
	id: u32,
	token: u64,
	path: PathBuf,
	request: Request,
	progress: Channel<Progress>,
) -> Result<Summary, String> {
	let index = state.index(id)?;
	let current = export.0.clone();
	current.fetch_max(token, Ordering::AcqRel);
	tauri::async_runtime::spawn_blocking(move || {
		let mut last = Instant::now();
		index
			.export_slice(
				&path,
				request,
				|| current.load(Ordering::Acquire) != token,
				|p| {
					if last.elapsed() >= Duration::from_millis(200) {
						let _ = progress.send(p);
						last = Instant::now();
					}
				},
			)
			.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_slice_export(export: State<'_, Export>, token: u64) {
	export.0.fetch_max(token.saturating_add(1), Ordering::AcqRel);
}
