use cortex_core::engine::index::{self, MemoryCell};
use cortex_core::model;
use serde::{Serialize, Serializer};

struct Hex(u64);

impl Serialize for Hex {
	fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
		serializer.collect_str(&format_args!("{:#x}", self.0))
	}
}

#[derive(Serialize)]
pub struct Session {
	path: String,
	version: u32,
	target_pid: i32,
	module_name: String,
	module_base: Hex,
	entry_pc: Hex,
	total_steps: u64,
	file_bytes: u64,
	ranges: Vec<AddressRange>,
	threads: Vec<model::ThreadSummary>,
	meta: Option<model::TrailerMetaInfo>,
	map_count: u32,
	sym_libs: Vec<model::SymbolLibInfo>,
	loaded_steps: u64,
	capture: Capture,
}

#[derive(Serialize)]
struct Capture {
	#[serde(flatten)]
	data: model::Capture,
	snap_read_errors: Option<u32>,
	vec_missing: Option<String>,
	vector_coverage: &'static str,
}

#[derive(Serialize)]
struct AddressRange {
	start: Hex,
	end: Hex,
}

impl From<model::TraceSessionInfo> for Session {
	fn from(s: model::TraceSessionInfo) -> Self {
		let vector_coverage = s.vector_coverage();
		Self {
			path: s.path,
			version: s.version,
			target_pid: s.target_pid,
			module_name: s.module_name,
			module_base: Hex(s.module_base),
			entry_pc: Hex(s.entry_pc),
			total_steps: s.total_steps,
			file_bytes: s.file_bytes,
			ranges: s
				.ranges
				.into_iter()
				.map(|r| AddressRange {
					start: Hex(r.start),
					end: Hex(r.end),
				})
				.collect(),
			threads: s.threads,
			meta: s.meta,
			map_count: s.map_count,
			sym_libs: s.sym_libs,
			loaded_steps: s.loaded_steps,
			capture: Capture {
				snap_read_errors: s.capture.snap_read_errors,
				vec_missing: s.capture.vec_missing.map(|count| count.to_string()),
				vector_coverage,
				data: s.capture,
			},
		}
	}
}

#[derive(Serialize)]
pub struct Step {
	step: u64,
	timestamp: String,
	tid: u32,
	invocation_id: u32,
	cpu: u16,
	pc: Hex,
	offset: Hex,
	insn: u32,
	mnemonic: String,
	operands: String,
	flags: u16,
	depth: u16,
	call_id: u32,
	regs: Vec<Hex>,
	#[serde(skip_serializing_if = "Option::is_none")]
	vectors_before: Option<Vec<Option<String>>>,
	deltas: Vec<Delta>,
	mem: Vec<Access>,
	svc: Option<Syscall>,
	call_target: Option<String>,
	call_is_external: bool,
}

#[derive(Serialize)]
struct Delta {
	index: u8,
	name: String,
	before: Hex,
	after: Hex,
}

#[derive(Serialize)]
struct Access {
	kind: model::AccessKind,
	confidence: model::Confidence,
	addr: Hex,
	size: u8,
	value: Option<Hex>,
}

#[derive(Serialize)]
struct Syscall {
	number: u32,
	name: String,
	args: [Hex; 6],
	ret: Option<Hex>,
}

impl From<model::TraceStep> for Step {
	fn from(s: model::TraceStep) -> Self {
		Self {
			step: s.step,
			timestamp: s.timestamp.to_string(),
			tid: s.tid,
			invocation_id: s.invocation_id,
			cpu: s.cpu,
			pc: Hex(s.pc),
			offset: Hex(s.offset),
			insn: s.insn,
			mnemonic: s.mnemonic,
			operands: s.operands,
			flags: s.flags,
			depth: s.depth,
			call_id: s.call_id,
			regs: s.regs.into_iter().map(Hex).collect(),
			vectors_before: s.vectors.as_ref().map(|v| v.values().collect()),
			deltas: s
				.deltas
				.into_iter()
				.map(|d| Delta {
					index: d.index,
					name: d.name,
					before: Hex(d.before),
					after: Hex(d.after),
				})
				.collect(),
			mem: s
				.mem
				.into_iter()
				.map(|m| Access {
					kind: m.kind,
					confidence: m.confidence(),
					addr: Hex(m.addr),
					size: m.size,
					value: m.value.map(Hex),
				})
				.collect(),
			svc: s.svc.map(|s| Syscall {
				number: s.number,
				name: s.name,
				args: s.args.map(Hex),
				ret: s.ret.map(Hex),
			}),
			call_target: s.call_target,
			call_is_external: s.call_is_external,
		}
	}
}

#[derive(Serialize)]
pub struct Call {
	body_confidence: model::Confidence,
	id: u32,
	parent_id: Option<u32>,
	tid: u32,
	invocation_id: u32,
	name: String,
	module: String,
	target_va: Hex,
	target_offset: Option<Hex>,
	is_external: bool,
	depth: u16,
	start_step: u64,
	end_step: u64,
	return_step: Option<u64>,
	self_steps: u64,
	total_steps: u64,
	args: Vec<Hex>,
	ret_val: Option<Hex>,
}

impl From<model::CallNode> for Call {
	fn from(n: model::CallNode) -> Self {
		Self {
			body_confidence: n.body_confidence(),
			id: n.id,
			parent_id: n.parent_id,
			tid: n.tid,
			invocation_id: n.invocation_id,
			name: n.name,
			module: n.module,
			target_va: Hex(n.target_va),
			target_offset: n.target_offset.map(Hex),
			is_external: n.is_external,
			depth: n.depth,
			start_step: n.start_step,
			end_step: n.end_step,
			return_step: n.return_step,
			self_steps: n.self_steps,
			total_steps: n.total_steps,
			args: n.args.iter().copied().map(Hex).collect(),
			ret_val: n.ret_val.map(Hex),
		}
	}
}

#[derive(Serialize)]
pub struct CallRow {
	#[serde(flatten)]
	node: Call,
	caller_name: Option<String>,
	has_children: bool,
	continuing_depths: Vec<u16>,
	folded_library_calls: u32,
}

impl From<index::CallRow> for CallRow {
	fn from(r: index::CallRow) -> Self {
		Self {
			node: r.node.into(),
			caller_name: r.caller_name,
			has_children: r.has_children,
			continuing_depths: r.continuing_depths,
			folded_library_calls: r.folded_library_calls,
		}
	}
}

#[derive(Serialize)]
pub struct Byte {
	offset: usize,
	value: Option<u8>,
	step: u64,
	kind: model::AccessKind,
	confidence: model::Confidence,
	evidence: &'static str,
	validity: &'static str,
	reason: Option<&'static str>,
	stale_since: Option<u64>,
}

impl From<MemoryCell> for Byte {
	fn from(c: MemoryCell) -> Self {
		Self {
			offset: c.offset,
			evidence: c.evidence(),
			validity: c.validity(),
			reason: c.reason(),
			stale_since: c.stale.map(|(step, _)| step),
			value: c.value,
			step: c.step,
			kind: c.kind,
			confidence: c.reported_confidence(),
		}
	}
}
