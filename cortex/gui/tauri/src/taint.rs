use crate::commands::AppState;
use cortex_core::engine::taint::{Batch, Request, Scan};
use std::collections::HashMap;
use std::sync::{
	Arc, Mutex,
	atomic::{AtomicU32, Ordering},
};
use tauri::State;

type SharedScan = Arc<Mutex<Scan>>;

#[derive(Default)]
pub struct Jobs {
	next: AtomicU32,
	scans: Mutex<HashMap<(u32, u32), SharedScan>>,
}

#[tauri::command]
pub async fn start_taint(
	state: State<'_, AppState>,
	jobs: State<'_, Jobs>,
	id: u32,
	request: Request,
) -> Result<u32, String> {
	let index = state.index(id)?;
	let scan = tauri::async_runtime::spawn_blocking(move || Scan::new(&index, request))
		.await
		.map_err(|e| e.to_string())?
		.map_err(|e| e.to_string())?;
	let job = jobs.next.fetch_add(1, Ordering::Relaxed);
	jobs.scans.lock().map_err(|e| e.to_string())?.insert((id, job), Arc::new(Mutex::new(scan)));
	Ok(job)
}

#[tauri::command]
pub async fn advance_taint(
	state: State<'_, AppState>,
	jobs: State<'_, Jobs>,
	id: u32,
	job: u32,
) -> Result<Batch, String> {
	let index = state.index(id)?;
	let scan = jobs
		.scans
		.lock()
		.map_err(|e| e.to_string())?
		.get(&(id, job))
		.cloned()
		.ok_or("Taint query has closed")?;
	tauri::async_runtime::spawn_blocking(move || {
		scan.lock().map_err(|e| e.to_string())?.advance(&index).map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn close_taint(jobs: State<'_, Jobs>, id: u32, job: u32) -> Result<(), String> {
	jobs.scans.lock().map_err(|e| e.to_string())?.remove(&(id, job));
	Ok(())
}
