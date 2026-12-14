use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cortex_core::engine::index::{
	CallSearchPage, CallSearchRequest, FoldedCallPosition, IndexStatus, TraceFilter, TraceIndex,
};
use cortex_core::engine::memory::address::{self, Resolution};
use crate::wire;
use cortex_core::KtrFile;
use serde::{Deserialize, Serialize};
use tauri::State;

#[derive(Default)]
pub struct AppState {
	sequence: AtomicU32,
	flow_requests: [Arc<AtomicU64>; 2],
	query: Arc<AtomicU32>,
	filter: Mutex<Option<(u32, u32, Arc<TraceFilter>)>>,
	workspaces: Mutex<Workspaces>,
}

type IndexedFile = (u32, Arc<TraceIndex>);

#[derive(Default)]
struct Workspaces {
	primary: Option<IndexedFile>,
	comparison: Option<IndexedFile>,
}

impl Workspaces {
	fn close(slot: &mut Option<IndexedFile>) {
		if let Some((_, index)) = slot.take() { index.cancel(); }
	}
}

impl AppState {
	pub(crate) fn index(&self, id: u32) -> Result<Arc<TraceIndex>, String> {
		let files = self.workspaces.lock().map_err(|e| e.to_string())?;
		files.primary.iter().chain(&files.comparison).find(|(current, _)| *current == id)
			.map(|(_, index)| Arc::clone(index)).ok_or_else(|| "Trace workspace has closed".into())
	}
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacePayload {
	id: u32,
	session: wire::Session,
	archive_version: Option<u8>,
}

#[tauri::command]
pub async fn open_ktr_workspace(
	state: State<'_, AppState>,
	path: String,
	main_so: Option<String>,
	temp_dir: Option<std::path::PathBuf>,
	compare_to: Option<u32>,
) -> Result<WorkspacePayload, String> {
	let index = tauri::async_runtime::spawn_blocking(move || {
		let path = Path::new(&path);
		if path
			.extension()
			.is_some_and(|ext| ext.eq_ignore_ascii_case("atr"))
		{
			return TraceIndex::open_atr(path).map_err(|e| e.to_string());
		}
		let mut ktr = KtrFile::open(path).map_err(|e| e.to_string())?;
		if let Some(so_path) = main_so.as_deref().filter(|path| !path.is_empty()) {
			ktr.attach_main_so(Path::new(so_path))
				.map_err(|e| e.to_string())?;
		}
		Ok(TraceIndex::new(ktr))
	})
	.await
	.map_err(|e| e.to_string())??;
	let index = Arc::new(index);
	let session = index.session();
	let archive_version = index.archive_version();
	let id = state.sequence.fetch_add(1, Ordering::Relaxed);
	let mut files = state.workspaces.lock().map_err(|e| e.to_string())?;
	if let Some(parent) = compare_to && files.primary.as_ref().map(|(id, _)| *id) != Some(parent) {
		return Err("Comparison source has closed".into());
	}
	let job = Arc::clone(&index);
	std::thread::Builder::new()
		.name("ktr-index".into())
		.spawn(move || job.build_in(&temp_dir.unwrap_or_else(std::env::temp_dir)))
		.map_err(|e| e.to_string())?;
	Workspaces::close(&mut files.comparison);
	if compare_to.is_some() {
		files.comparison = Some((id, index));
	} else {
		Workspaces::close(&mut files.primary);
		files.primary = Some((id, index));
		state.filter.lock().map_err(|e| e.to_string())?.take();
	}
	Ok(WorkspacePayload { id, archive_version, session: session.into() })
}

#[tauri::command]
pub async fn save_atr_workspace(
	state: State<'_, AppState>,
	id: u32,
	path: String,
) -> Result<(), String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || {
		index.save_atr(Path::new(&path)).map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn close_ktr_workspace(state: State<'_, AppState>, id: u32) -> Result<(), String> {
	let mut files = state.workspaces.lock().map_err(|e| e.to_string())?;
	if files.primary.as_ref().is_some_and(|(current, _)| *current == id) {
		Workspaces::close(&mut files.comparison);
		Workspaces::close(&mut files.primary);
	} else if files.comparison.as_ref().is_some_and(|(current, _)| *current == id) {
		Workspaces::close(&mut files.comparison);
	}
	let mut filter = state.filter.lock().map_err(|e| e.to_string())?;
	if filter.as_ref().is_some_and(|(file, _, _)| *file == id || files.primary.is_none()) { filter.take(); }
	Ok(())
}

#[tauri::command]
pub async fn get_ktr_status(state: State<'_, AppState>, id: u32) -> Result<IndexStatus, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.status())
		.await
		.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_ktr_steps(
	state: State<'_, AppState>,
	id: u32,
	tid: u32,
	start: u64,
	count: usize,
	query: Option<u32>,
) -> Result<Vec<wire::Step>, String> {
	let index = state.index(id)?;
	let filter = if let Some(query) = query {
		Some(
			state
				.filter
				.lock()
				.map_err(|e| e.to_string())?
				.as_ref()
				.filter(|(workspace, token, _)| *workspace == id && *token == query)
				.map(|(_, _, filter)| filter.clone())
				.ok_or("search has changed")?,
		)
	} else {
		None
	};
	tauri::async_runtime::spawn_blocking(move || {
		index
			.rows(tid, start, count.min(1024), filter.as_deref())
			.map(|rows| rows.into_iter().map(wire::Step::from).collect())
			.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[derive(Deserialize)]
pub struct FilterRequest {
	tid: u32,
	kind: String,
	text: String,
	start: u64,
	end: u64,
	call: Option<u32>,
}

#[tauri::command]
pub async fn filter_ktr_steps(
	state: State<'_, AppState>,
	id: u32,
	token: u32,
	request: FilterRequest,
) -> Result<u64, String> {
	let FilterRequest {
		tid,
		kind,
		text,
		start,
		end,
		call,
	} = request;
	let index = state.index(id)?;
	let generation = state.query.clone();
	generation.store(token, Ordering::Release);
	let view = tauri::async_runtime::spawn_blocking(move || {
		index
			.filter(tid, &kind, &text, start..end, call, || {
				generation.load(Ordering::Acquire) != token
			})
			.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())??;
	let mut guard = state.filter.lock().map_err(|e| e.to_string())?;
	if state.query.load(Ordering::Acquire) != token {
		return Err("search cancelled".into());
	}
	let count = view.count;
	*guard = Some((id, token, Arc::new(view)));
	Ok(count)
}

#[tauri::command]
pub fn cancel_ktr_filter(state: State<'_, AppState>, token: u32) {
	let _ = state
		.query
		.compare_exchange(token, 0, Ordering::AcqRel, Ordering::Acquire);
	let mut guard = state.filter.lock().unwrap();
	if guard.as_ref().is_some_and(|(_, t, _)| *t == token) {
		*guard = None;
	}
}

#[tauri::command]
pub async fn get_ktr_calls(
	state: State<'_, AppState>,
	id: u32,
	tid: u32,
	start: u32,
	count: u32,
	stride: Option<u32>,
	fold_libraries: Option<bool>,
) -> Result<Vec<wire::CallRow>, String> {
	let index = state.index(id)?;
	index
		.graph_calls(
			tid,
			start,
			count.min(512),
			stride.unwrap_or(1),
			fold_libraries.unwrap_or(false),
		)
		.map(|rows| rows.into_iter().map(wire::CallRow::from).collect())
		.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_ktr_calls(
	state: State<'_, AppState>,
	id: u32,
	request: CallSearchRequest,
) -> Result<CallSearchPage<wire::CallRow>, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || {
		let request = CallSearchRequest { count: request.count.min(1024), ..request };
		index.sorted_calls(&request).map(|page| CallSearchPage {
			count: page.count, location: page.location, rows: page.rows.into_iter().map(wire::CallRow::from).collect(),
		}).map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_folded_call_position(
	state: State<'_, AppState>,
	id: u32,
	tid: u32,
	call_id: Option<u32>,
) -> Result<FoldedCallPosition, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || {
		index
			.folded_call_position(tid, call_id)
			.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn find_memory(
	state: State<'_, AppState>, id: u32, tid: Option<u32>, step: u64, cursor: String, pattern: Vec<Option<u8>>,
) -> Result<cortex_core::engine::memory::Matches, String> {
	let index = state.index(id)?;
	let start = u64::from_str_radix(&cursor, 16).map_err(|e| e.to_string())?;
	tauri::async_runtime::spawn_blocking(move || index.find_memory(tid, step, start, &pattern).map_err(|e| e.to_string()))
		.await.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct MemoryWindow {
	cells: Vec<wire::Byte>,
	tags: Vec<u8>,
}

#[tauri::command]
pub async fn get_ktr_memory(
	state: State<'_, AppState>,
	id: u32,
	tid: u32,
	step: u64,
	base: Option<u64>,
	base_hex: Option<String>,
	size: usize,
) -> Result<MemoryWindow, String> {
	let base = match base_hex {
		Some(hex) => u64::from_str_radix(&hex, 16).map_err(|e| e.to_string())?,
		None => base.ok_or_else(|| "Missing memory address".to_string())?,
	};
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || {
		let size = size.min(65536);
		let range = base..base.saturating_add(size as u64);
		let resolution = address::resolve(&index, tid, step, false, range, || cortex_core::Result::Ok(()))
			.map_err(|e| e.to_string())?;
		let cells = match resolution.observed(base) {
			Some(address) => index.memory(tid, step, address, size).map_err(|e| e.to_string())?
				.into_iter().map(wire::Byte::from).collect(),
			None => Vec::new(),
		};
		let tags = match resolution {
			Resolution::Tbi(tag) => vec![tag],
			Resolution::Ambiguous(tags) => tags,
			_ => Vec::new(),
		};
		Ok(MemoryWindow { cells, tags })
	})
	.await
	.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct StringPage {
	total: usize,
	rows: Vec<StringRow>,
	available: bool,
}

#[derive(Serialize)]
struct StringRow {
	history: Option<cortex_core::engine::strings::History>,
	tid: Option<u32>,
	step: Option<u64>,
	address: String,
	text: String,
	offset: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StringSource { Trace, So }

#[tauri::command]
pub async fn get_trace_strings(
	state: State<'_, AppState>,
	id: u32,
	source: Option<StringSource>,
	query: String,
	start: usize,
	count: usize,
) -> Result<StringPage, String> {
	let index = state.index(id)?;
	let count = count.min(1024);
	tauri::async_runtime::spawn_blocking(move || {
		if matches!(source, Some(StringSource::So)) {
			let Some((total, found)) = index.so_string_page(&query, start, count).map_err(|e| e.to_string())? else {
				return Ok(StringPage { total: 0, rows: Vec::new(), available: false });
			};
			let base = index.session().module_base;
			let mut rows = Vec::with_capacity(found.len());
			for s in found {
				let address = base.checked_add(s.offset).ok_or("SO address overflow")?;
				rows.push(StringRow {
					history: None, tid: None, step: None, offset: Some(format!("0x{:x}", s.offset)),
					address: format!("0x{address:x}"), text: s.text.into(),
				});
			}
			return Ok(StringPage { total, rows, available: true });
		}
		let (total, found) = index.string_page(&query, start, count).map_err(|e| e.to_string())?;
		let rows = found.into_iter().map(|s| StringRow {
			history: Some(s.history), tid: Some(s.tid), step: Some(s.step), offset: None,
			address: format!("0x{:x}", s.address), text: s.text.to_string(),
		}).collect();
		Ok(StringPage { total, rows, available: true })
	}).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn attach_so_image(state: State<'_, AppState>, id: u32, path: String) -> Result<(), String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.attach_so_image(Path::new(&path)).map_err(|e| e.to_string()))
		.await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_so_memory(state: State<'_, AppState>, id: u32, address: String, size: usize) -> Result<Vec<Option<u8>>, String> {
	let base = u64::from_str_radix(&address, 16).map_err(|e| e.to_string())?;
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.so_bytes(base, size.min(65536)).map_err(|e| e.to_string()))
		.await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn inspect_ktr_event(
	state: State<'_, AppState>,
	id: u32,
	tid: u32,
	target: cortex_core::engine::inspection::Target,
	method_start: usize,
) -> Result<cortex_core::engine::inspection::Inspection, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.inspect(tid, target, method_start).map_err(|e| e.to_string()))
		.await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_call_at_step(state: State<'_, AppState>, id: u32, tid: u32, step: u64, active: u32) -> Result<Option<wire::Call>, String> {
	state.index(id)?.call_at_step(tid, step, active).map(|n| n.map(wire::Call::from)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn trace_references(
	state: State<'_, AppState>, id: u32, tid: u32,
	query: cortex_core::engine::references::Query, cursor: Option<u64>,
) -> Result<cortex_core::engine::references::Page, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.references(tid, query, cursor).map_err(|e| e.to_string()))
		.await.map_err(|e| e.to_string())?
}


#[tauri::command]
pub fn filtered_position(state: State<'_, AppState>, id: u32, token: u32, step: u64) -> Option<u64> {
	let guard = state.filter.lock().ok()?;
	let (file, current, filter) = guard.as_ref()?;
	(*file == id && *current == token).then(|| filter.position(step)).flatten()
}

#[tauri::command]
pub async fn get_control_flow(state: State<'_, AppState>, id: u32, tid: u32, call_id: u32, include_children: bool, slot: Option<usize>, token: u64)
	-> Result<cortex_core::engine::control_flow::Observations, String> {
	let index = state.index(id)?;
	let current = state.flow_requests.get(slot.unwrap_or(0)).ok_or("Unknown control flow job slot")?.clone();
	current.fetch_max(token, Ordering::AcqRel);
	tauri::async_runtime::spawn_blocking(move || {
		index.control_flow(tid, call_id, include_children, || current.load(Ordering::Acquire) != token)
			.map_err(|e| e.to_string())
	}).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_control_flow(state: State<'_, AppState>, slot: Option<usize>, token: u64) {
	if let Some(current) = state.flow_requests.get(slot.unwrap_or(0)) {
		current.fetch_max(token.saturating_add(1), Ordering::AcqRel);
	}
}

#[tauri::command]
pub async fn get_saved_control_flow(state: State<'_, AppState>, id: u32, tid: u32, call_id: u32, version: u32) -> Result<Option<String>, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.saved_control_flow(tid, call_id, version).map_err(|e| e.to_string()))
		.await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn store_control_flow(state: State<'_, AppState>, id: u32, tid: u32, call_id: u32, version: u32, graph: String) -> Result<(), String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.store_control_flow(tid, call_id, version, graph).map_err(|e| e.to_string()))
		.await.map_err(|e| e.to_string())?
}
