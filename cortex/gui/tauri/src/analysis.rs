use crate::commands::AppState;
use cortex_core::engine::conditions::{Page, Query};
use tauri::State;

#[tauri::command]
pub async fn condition_page(
	state: State<'_, AppState>,
	id: u32,
	query: Query,
	cursor: u64,
	limit: usize,
) -> Result<Page, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || {
		index
			.condition_page(query, cursor, limit)
			.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}

use cortex_core::engine::annotations::{Edit, Notebook};

#[tauri::command]
pub async fn get_notebook(state: State<'_, AppState>, id: u32) -> Result<Notebook, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || index.notebook().map_err(|e| e.to_string()))
		.await
		.map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn edit_notebook(
	state: State<'_, AppState>,
	id: u32,
	revision: u64,
	edit: Edit,
) -> Result<Notebook, String> {
	let index = state.index(id)?;
	tauri::async_runtime::spawn_blocking(move || {
		index
			.edit_notebook(revision, edit)
			.map_err(|e| e.to_string())
	})
	.await
	.map_err(|e| e.to_string())?
}
