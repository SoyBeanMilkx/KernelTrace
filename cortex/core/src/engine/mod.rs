pub mod annotations;
mod archive;
mod archive_lock;
mod archive_symbols;
mod backing;
mod build;
mod call_search;
pub mod callgraph;
pub mod control_flow;
pub mod conditions;
pub mod diff;
mod filter;
mod filter_cache;
mod filter_columns;
mod folded_calls;
mod flow_archive;
pub mod index;
pub mod inventory;
pub mod inspection;
mod jni;
mod legacy_memory;
pub mod memory;
mod parsed;
mod vector_page;
pub mod profile;
pub mod timeline;
pub mod references;
pub mod taint;
pub mod reorder;
pub mod replay;
pub mod search_index;
pub mod session;
pub mod strings;
pub mod so_strings;

#[derive(Debug, Clone)]
pub struct DecodeOptions {
	pub tid: Option<u32>,
	pub invocation_id: Option<u32>,
	pub start_step: u64,
	pub max_steps: Option<u64>,
	pub reorder_window: usize,
	pub disassemble: bool,
}

impl Default for DecodeOptions {
	fn default() -> Self {
		Self {
			tid: None,
			invocation_id: None,
			start_step: 0,
			max_steps: None,
			reorder_window: 16_384,
			disassemble: true,
		}
	}
}

#[derive(Debug, Clone)]
pub struct SplitEntry {
	pub tid: u32,
	pub invocation_id: u32,
	pub path: String,
	pub steps: u64,
}
