use crate::commands::AppState;
use cortex_core::engine::{
	profile::{Comparison, Frame, Group, Location, Scope, Summary},
	timeline::{Findings, Timeline},
};
use serde::{Deserialize, Serialize};
use std::{
	io::Write,
	path::PathBuf,
	sync::{
		Arc,
		atomic::{AtomicU64, Ordering},
	},
	time::Instant,
};
use tauri::{State, ipc::Channel};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Request {
	Profile {
		scope: Scope,
		group: Group,
	},
	Instances {
		scope: Scope,
		focus: Location,
		ordered: bool,
		offset: usize,
	},
	Flame {
		scope: Scope,
		fold: bool,
	},
	Timeline {
		tid: u32,
		range: [u64; 2],
		bins: u64,
		time: bool,
	},
	Diagnostics {
		tid: u32,
		offset: usize,
	},
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Report {
	Profile(Summary),
	Instances(Comparison),
	Flame(Vec<Frame>),
	Timeline(Timeline),
	Diagnostics(Findings),
}

#[tauri::command]
pub async fn analysis_report(
	state: State<'_, AppState>,
	id: u32,
	request: Request,
) -> Result<Report, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || {
		match request {
			Request::Profile { scope, group } => index.profile(scope, group).map(Report::Profile),
			Request::Instances {
				scope,
				focus,
				ordered,
				offset,
			} => index
				.instances(scope, focus, ordered, offset)
				.map(Report::Instances),
			Request::Flame { scope, fold } => index.flame(scope, fold).map(Report::Flame),
			Request::Timeline {
				tid,
				range,
				bins,
				time,
			} => index.timeline(tid, range, bins, time).map(Report::Timeline),
			Request::Diagnostics { tid, offset } => {
				index.diagnostics(tid, offset).map(Report::Diagnostics)
			}
		}
		.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[derive(Default)]
pub struct Scan(Arc<AtomicU64>);

#[tauri::command]
pub async fn scan_recording(
	state: State<'_, AppState>,
	job: State<'_, Scan>,
	id: u32,
	tid: u32,
	token: u64,
	progress: Channel<f64>,
) -> Result<bool, String> {
	let index = state.index(id)?;
	let active = job.0.clone();
	active.fetch_max(token, Ordering::AcqRel);
	tauri::async_runtime::spawn_blocking(move || {
		let mut last = Instant::now();
		index
			.scan_clock(tid, |n, total| {
				if last.elapsed().as_millis() > 160 {
					let _ = progress.send(n as f64 / total as f64);
					last = Instant::now();
				}
				active.load(Ordering::Relaxed) == token
			})
			.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_recording_scan(job: State<'_, Scan>, token: u64) {
	job.0.fetch_max(token.saturating_add(1), Ordering::AcqRel);
}

#[tauri::command]
pub async fn export_report(path: PathBuf, content: String) -> Result<(), String> {
	if !path
		.extension()
		.is_some_and(|s| s.eq_ignore_ascii_case("json") || s.eq_ignore_ascii_case("csv"))
	{
		return Err("Choose a CSV or JSON file".into());
	}
	tauri::async_runtime::spawn_blocking(move || {
		let mut file =
			tempfile::NamedTempFile::new_in(path.parent().unwrap_or(std::path::Path::new(".")))?;
		file.write_all(content.as_bytes())?;
		file.as_file().sync_all()?;
		file.persist_noclobber(path)
			.map(|_| ())
			.map_err(|e| e.error)
	})
	.await
	.map_err(|e| e.to_string())?
	.map_err(|e| e.to_string())
}
