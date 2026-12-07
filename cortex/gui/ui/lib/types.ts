export const REC_FLAG_FULL_REGS = 1 << 0;
export const REC_FLAG_ATOMIC_SKIP = 1 << 1;
export const REC_FLAG_EXT_RETURN = 1 << 2;
export const REC_FLAG_LOOP_BREAK = 1 << 3;
export const REC_FLAG_CALL_RETURN = 1 << 4;
export const REC_FLAG_FUNC_RETURN = 1 << 5;

export const REG_NAMES: readonly string[] = [
	"X0", "X1", "X2", "X3", "X4", "X5", "X6", "X7",
	"X8", "X9", "X10", "X11", "X12", "X13", "X14", "X15",
	"X16", "X17", "X18", "X19", "X20", "X21", "X22", "X23",
	"X24", "X25", "X26", "X27", "X28", "FP", "LR", "SP", "NZCV",
];

export interface VaRange {
	start: number;
	end: number;
}

export interface ThreadSummary {
	tid: number;
	step_count: number;
	call_count: number;
	ext_call_count: number;
}

export interface TrailerMetaInfo {
	cntfrq: number;
	total_steps: number;
	dropped_records: number;
	atomic_skips: number;
	ext_skips: number;
	cfg_flags: number;
}

export interface MapRegionInfo {
	start: number;
	end: number;
	perms: string;
	file_offset: number;
	path: string;
}

export interface SymbolLibInfo {
	so_name: string;
	sym_count: number;
	bytes: number;
}

export interface TraceSessionInfo {
	path: string;
	version: number;
	target_pid: number;
	module_name: string;
	module_base: number;
	entry_pc: number;
	total_steps: number;
	file_bytes: number;
	ranges: VaRange[];
	threads: ThreadSummary[];
	is_demo: boolean;
	meta?: TrailerMetaInfo | null;
	map_count?: number;
	sym_libs?: SymbolLibInfo[];
	loaded_steps?: number;
	truncated?: boolean;
}

export interface RegDelta {
	index: number;
	name: string;
	before: number;
	after: number;
}

export interface MemAccess {
	is_write: boolean;
	addr: number;
	size: number;
	value: number;
}

export interface SvcInfo {
	number: number;
	name: string;
	args: number[];
	ret: number | null;
}

export interface TraceStep {
	step: number;
	timestamp: number;
	tid: number;
	invocation_id?: number;
	cpu: number;
	pc: number;
	offset: number;
	insn: number;
	mnemonic: string;
	operands: string;
	flags: number;
	depth: number;
	call_id: number;
	regs: number[];
	deltas: RegDelta[];
	mem: MemAccess[];
	svc: SvcInfo | null;
	call_target: string | null;
	call_is_external: boolean;
}

export interface CallNode {
	id: number;
	parent_id: number | null;
	tid: number;
	invocation_id?: number;
	name: string;
	module: string;
	target_va: number;
	target_offset: number | null;
	is_external: boolean;
	depth: number;
	start_step: number;
	end_step: number;
	self_steps: number;
	total_steps: number;
	args: number[];
	ret_val: number | null;
}

export interface CallEdge {
	from_id: number;
	to_id: number;
	count: number;
	is_external: boolean;
}

export interface CallGraph {
	nodes: CallNode[];
	edges: CallEdge[];
}

export interface MemorySegment {
	label: string;
	base: number;
	bytes: number[];
}

export interface MemoryByte {
	value: number;
	lastStep: number | null;
	isWrite: boolean;
}

export interface MemorySearchHit {
	addr: number;
	length: number;
	preview: string;
	lastStep: number | null;
}

export interface MemoryHighlight {
	addr: number;
	length: number;
	kind: "cursor" | "match";
}

export interface LoadedWorkspace {
	session: TraceSessionInfo;
	stepsByTid: Record<number, TraceStep[]>;
	callGraphsByTid: Record<number, CallGraph>;
	memorySegments: MemorySegment[];
}

export type FilterKind = "all" | "calls" | "mem" | "svc" | "events";
export type MemorySearchMode = "addr" | "hex" | "ascii";
export type PanelId = "calltree" | "trace" | "callgraph" | "registers" | "memory";
