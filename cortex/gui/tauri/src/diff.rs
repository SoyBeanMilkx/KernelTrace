use crate::commands::AppState;
use cortex_core::engine::diff;
use serde::{Deserialize, Serialize};
use std::sync::{
	Arc,
	atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{State, ipc::Channel};

#[derive(Default)]
pub struct Job(Arc<AtomicU64>);

impl Job {
	fn start(&self, token: u64) -> impl Fn() -> bool + Send + 'static {
		let active = self.0.clone();
		active.fetch_max(token, Ordering::AcqRel);
		move || active.load(Ordering::Acquire) != token
	}
}

#[derive(Deserialize)]
pub struct Side {
	id: u32,
	#[serde(flatten)]
	range: diff::Range,
}

#[derive(Clone, Serialize)]
pub struct Progress {
	compared: u64,
	total: u64,
}

#[tauri::command]
pub async fn compare_traces(
	state: State<'_, AppState>,
	job: State<'_, Job>,
	token: u64,
	left: Side,
	right: Side,
	include_code: bool,
	progress: Channel<Progress>,
) -> Result<diff::Difference, String> {
	let (a, b) = (state.index(left.id)?, state.index(right.id)?);
	let cancelled = job.start(token);
	tauri::async_runtime::spawn_blocking(move || {
		let mut last = Instant::now();
		diff::compare(
			&a,
			&b,
			left.range,
			right.range,
			include_code,
			|compared, total| {
				if last.elapsed() >= Duration::from_millis(200) {
					let _ = progress.send(Progress { compared, total });
					last = Instant::now();
				}
				!cancelled()
			},
		)
		.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn compare_functions(
	state: State<'_, AppState>,
	job: State<'_, Job>,
	token: u64,
	ids: [u32; 2],
	tids: [u32; 2],
) -> Result<Vec<diff::FunctionDelta>, String> {
	let (a, b) = (state.index(ids[0])?, state.index(ids[1])?);
	let cancelled = job.start(token);
	tauri::async_runtime::spawn_blocking(move || {
		diff::functions(&a, &b, tids, cancelled).map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_trace_diff(job: State<'_, Job>, token: u64) {
	job.0.fetch_max(token.saturating_add(1), Ordering::AcqRel);
}
