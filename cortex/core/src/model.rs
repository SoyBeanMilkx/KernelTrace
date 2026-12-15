use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaRange {
	pub start: u64,
	pub end: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadSummary {
	pub tid: u32,
	pub step_count: u64,
	pub call_count: u32,
	pub ext_call_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrailerMetaInfo {
	pub cntfrq: u64,
	pub total_steps: u64,
	pub dropped_records: u64,
	pub atomic_skips: u64,
	pub ext_skips: u64,
	pub cfg_flags: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Integrity {
	Complete,
	Partial,
	#[default]
	Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accounting {
	pub produced_bytes: u64,
	pub slot_failures: u64,
	pub record_errors: u64,
	pub loop_breaks: u64,
	pub stop_reason: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subset {
	pub steps: u64,
	pub limited: bool,
	pub cntfrq: Option<u64>,
	pub cfg_flags: Option<u32>,
	pub source_integrity: Integrity,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
	pub integrity: Integrity,
	pub result_flags: Option<u32>,
	pub written_bytes: Option<u64>,
	pub dropped_snap: Option<u64>,
	#[serde(skip)]
	pub snap_read_errors: Option<u32>,
	#[serde(skip)]
	pub vec_missing: Option<u64>,
	pub accounting: Option<Accounting>,
	pub subset: Option<Subset>,
}

impl Capture {
	pub fn source_integrity(&self) -> Integrity {
		self.subset.as_ref().map_or(self.integrity, |s| s.source_integrity)
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapRegionInfo {
	pub start: u64,
	pub end: u64,
	pub perms: String,
	pub file_offset: u64,
	pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolLibInfo {
	pub so_name: String,
	pub sym_count: u32,
	pub bytes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
	pub capture: Capture,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegDelta {
	pub index: u8,
	pub name: String,
	pub before: u64,
	pub after: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
	Observed,
	Derived,
	Inferred,
	Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessKind {
	Read,
	Write,
	Snapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemAccess {
	pub kind: AccessKind,
	pub addr: u64,
	pub size: u8,
	pub value: Option<u64>,
}

impl MemAccess {
	pub fn is_write(&self) -> bool {
		self.kind == AccessKind::Write
	}

	pub fn confidence(&self) -> Confidence {
		match (self.value, self.kind) {
			(None, _) => Confidence::Unknown,
			(_, AccessKind::Snapshot) => Confidence::Observed,
			_ => Confidence::Derived,
		}
	}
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
	#[serde(skip)]
	pub vectors: Option<std::sync::Arc<crate::format::vectors::VectorState>>,
	pub deltas: Vec<RegDelta>,
	pub mem: Vec<MemAccess>,
	pub svc: Option<SvcInfo>,
	pub call_target: Option<String>,
	pub call_is_external: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CallArgs {
	Registers([u64; 8]),
	Archived([u64; 4]),
}

impl std::ops::Deref for CallArgs {
	type Target = [u64];

	fn deref(&self) -> &[u64] {
		match self {
			Self::Registers(args) => args,
			Self::Archived(args) => args,
		}
	}
}

impl CallArgs {
	fn save<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
		if serializer.is_human_readable() {
			self.serialize(serializer)
		} else {
			self.first_chunk::<4>().unwrap().serialize(serializer)
		}
	}

	fn load<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		if deserializer.is_human_readable() {
			Self::deserialize(deserializer)
		} else {
			<[u64; 4]>::deserialize(deserializer).map(Self::Archived)
		}
	}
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
	pub return_step: Option<u64>,
	pub self_steps: u64,
	pub total_steps: u64,
	#[serde(serialize_with = "CallArgs::save", deserialize_with = "CallArgs::load")]
	pub args: CallArgs,
	pub ret_val: Option<u64>,
}

impl CallNode {
	pub fn body_confidence(&self) -> Confidence {
		if self.total_steps == 0 {
			Confidence::Unknown
		} else if self.return_step.is_none() || self.is_external {
			Confidence::Inferred
		} else {
			Confidence::Derived
		}
	}

	pub fn body_start(&self) -> u64 {
		self.start_step + u64::from(self.parent_id.is_some())
	}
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
