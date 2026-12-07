use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaRange {
	pub start: u64,
	pub end: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadSummary {
	pub tid: u32,
	pub step_count: u64,
	pub call_count: u32,
	pub ext_call_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrailerMetaInfo {
	pub cntfrq: u64,
	pub total_steps: u64,
	pub dropped_records: u64,
	pub atomic_skips: u64,
	pub ext_skips: u64,
	pub cfg_flags: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapRegionInfo {
	pub start: u64,
	pub end: u64,
	pub perms: String,
	pub file_offset: u64,
	pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolLibInfo {
	pub so_name: String,
	pub sym_count: u32,
	pub bytes: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceSessionInfo {
	pub path: String,
	pub version: u32,
	pub target_pid: i32,
	pub module_name: String,
	pub module_base: u64,
	pub entry_pc: u64,
	pub total_steps: u64,
	pub file_bytes: u64,
	pub ranges: Vec<VaRange>,
	pub threads: Vec<ThreadSummary>,
	pub is_demo: bool,
	#[serde(default)]
	pub meta: Option<TrailerMetaInfo>,
	#[serde(default)]
	pub map_count: u32,
	#[serde(default)]
	pub sym_libs: Vec<SymbolLibInfo>,
	#[serde(default)]
	pub loaded_steps: u64,
	#[serde(default)]
	pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegDelta {
	pub index: u8,
	pub name: String,
	pub before: u64,
	pub after: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemAccess {
	pub is_write: bool,
	pub addr: u64,
	pub size: u8,
	pub value: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SvcInfo {
	pub number: u32,
	pub name: String,
	pub args: [u64; 6],
	pub ret: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceStep {
	pub step: u64,
	pub timestamp: u64,
	pub tid: u32,
	#[serde(default)]
	pub invocation_id: u32,
	pub cpu: u16,
	pub pc: u64,
	pub offset: u64,
	pub insn: u32,
	pub mnemonic: String,
	pub operands: String,
	pub flags: u16,
	pub depth: u16,
	pub call_id: u32,
	pub regs: Vec<u64>,
	pub deltas: Vec<RegDelta>,
	pub mem: Vec<MemAccess>,
	pub svc: Option<SvcInfo>,
	pub call_target: Option<String>,
	pub call_is_external: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceSlice {
	pub total: u64,
	pub offset: u64,
	pub rows: Vec<TraceStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallNode {
	pub id: u32,
	pub parent_id: Option<u32>,
	pub tid: u32,
	#[serde(default)]
	pub invocation_id: u32,
	pub name: String,
	pub module: String,
	pub target_va: u64,
	pub target_offset: Option<u64>,
	pub is_external: bool,
	pub depth: u16,
	pub start_step: u64,
	pub end_step: u64,
	pub self_steps: u64,
	pub total_steps: u64,
	pub args: [u64; 4],
	pub ret_val: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallEdge {
	pub from_id: u32,
	pub to_id: u32,
	pub count: u32,
	pub is_external: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallGraph {
	pub nodes: Vec<CallNode>,
	pub edges: Vec<CallEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedAddr {
	pub va: u64,
	pub module: String,
	pub module_offset: u64,
	pub symbol: Option<String>,
	pub symbol_offset: u64,
	pub is_external: bool,
}

impl ResolvedAddr {
	pub fn display_name(&self) -> String {
		if let Some(sym) = &self.symbol {
			if self.symbol_offset == 0 {
				if self.is_external && !self.module.is_empty() {
					format!("{}!{sym}", self.module)
				} else {
					sym.clone()
				}
			} else if self.is_external && !self.module.is_empty() {
				format!("{}!{sym}+0x{:x}", self.module, self.symbol_offset)
			} else {
				format!("{sym}+0x{:x}", self.symbol_offset)
			}
		} else if !self.module.is_empty() {
			format!("{}!+0x{:x}", self.module, self.module_offset)
		} else {
			format!("0x{:x}", self.va)
		}
	}
}
