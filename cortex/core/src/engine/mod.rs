pub mod callgraph;
pub mod reorder;
pub mod replay;
pub mod session;

use std::collections::BTreeMap;

use crate::model::{CallGraph, MapRegionInfo, TraceSessionInfo, TraceStep};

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
pub struct SessionAnalysis {
	pub session: TraceSessionInfo,
	pub steps_by_tid: BTreeMap<u32, Vec<TraceStep>>,
	pub call_graphs_by_tid: BTreeMap<u32, CallGraph>,
	pub maps: Vec<MapRegionInfo>,
}

#[derive(Debug, Clone)]
pub struct SplitEntry {
	pub tid: u32,
	pub invocation_id: u32,
	pub path: String,
	pub steps: u64,
}
