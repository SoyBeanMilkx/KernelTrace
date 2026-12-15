export const REC_FLAG_GAP = 1 << 15;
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

export type HexWord = `0x${string}`;

export interface VaRange {
	start: HexWord;
	end: HexWord;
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

export interface SymbolLibInfo {
	so_name: string;
	sym_count: number;
	bytes: number;
}

export type Confidence = "observed" | "derived" | "inferred" | "unknown";
export type AccessKind = "read" | "write" | "snapshot";
type Integrity = "complete" | "partial" | "unknown";
export interface Capture {
	integrity: Integrity;
	result_flags: number | null;
	written_bytes: number | null;
	dropped_snap: number | null;
	snap_read_errors?: number | null;
	vec_missing?: string | null;
	vector_coverage?: "partial" | "disabled" | "no_reported_gaps" | "unknown";
	accounting: { produced_bytes: number; slot_failures: number; record_errors: number; loop_breaks: number; stop_reason: number } | null;
	subset: { steps: number; limited: boolean; cntfrq: number | null; cfg_flags: number | null; source_integrity: Integrity } | null;
}

export interface TraceSessionInfo {
	path: string;
	version: number;
	target_pid: number;
	module_name: string;
	module_base: HexWord;
	entry_pc: HexWord;
	total_steps: number;
	file_bytes: number;
	ranges: VaRange[];
	threads: ThreadSummary[];
	meta?: TrailerMetaInfo | null;
	map_count?: number;
	sym_libs?: SymbolLibInfo[];
	loaded_steps?: number;
	capture?: Capture;
}

export interface RegDelta {
	index: number;
	name: string;
	before: HexWord;
	after: HexWord;
}

export interface MemAccess {
	kind: AccessKind;
	confidence: Confidence;
	addr: HexWord;
	size: number;
	value: HexWord | null;
}

export interface SvcInfo {
	number: number;
	name: string;
	args: HexWord[];
	ret: HexWord | null;
}

export interface TraceStep {
	step: number;
	timestamp: string;
	tid: number;
	invocation_id?: number;
	cpu: number;
	pc: HexWord;
	offset: HexWord;
	insn: number;
	mnemonic: string;
	operands: string;
	flags: number;
	depth: number;
	call_id: number;
	regs: HexWord[];
	vectors_before?: (HexWord | null)[];
	deltas: RegDelta[];
	mem: MemAccess[];
	svc: SvcInfo | null;
	call_target: string | null;
	call_is_external: boolean;
}

export type CallSort = "call" | "name" | "steps";

export interface CallLocation { ordinal: number; id: number; depth: number }

export interface CallNode {
	folded_library_calls?: number;
	folded_branch?: { parent_id: number | null; depth: number };
	caller_name?: string | null;
	has_children?: boolean;
	continuing_depths?: number[];
	id: number;
	parent_id: number | null;
	tid: number;
	invocation_id?: number;
	name: string;
	module: string;
	target_va: HexWord;
	target_offset: HexWord | null;
	is_external: boolean;
	depth: number;
	start_step: number;
	end_step: number;
	return_step?: number | null;
	body_confidence?: Confidence;
	self_steps: number;
	total_steps: number;
	args: HexWord[];
	ret_val: HexWord | null;
}

export function bodyStart(node: CallNode) {
	return node.start_step + Number(node.parent_id !== null);
}

export function callDepth(node: CallNode) {
	return node.folded_branch?.depth ?? node.depth;
}

export function callParent(node: CallNode) {
	return node.folded_branch ? node.folded_branch.parent_id : node.parent_id;
}

export type LoadPhase = "parsing" | "restoring";

export interface IndexStatus {
	phase: LoadPhase;
	threads: ThreadSummary[];
	clocks: Record<number, boolean>;
	indexed_bytes: number;
	done: boolean;
	error: string | null;
}

export interface Invocation {
	id: number;
	first: number;
	last: number;
	steps: number;
}

export type StringSource = "trace" | "so";
export type TraceString = { invocation_id?: number | null; address: string; text: string; history?: { occurrences: number; last_step: number; until: number | null; confidence: Confidence } | null } & (
	{ step: number; tid: number; offset: null } | { step: null; tid: null; offset: string }
);

export interface MemoryByte {
	value: number | null;
	lastStep: number | null;
	kind: AccessKind | "static";
	confidence: Confidence;
	evidence?: "access" | "modeled" | "lifetime" | "conflicting";
	validity?: "known" | "stale" | "boundary" | "unknown";
	reason?: string | null;
	staleSince?: number | null;
}

export interface MemorySearchHit {
	addr: bigint;
	length: number;
	preview: string;
	lastStep: number | null;
}

export interface MemoryHighlight {
	addr: bigint;
	length: number;
	kind: "cursor" | "match";
}

export interface LoadedWorkspace {
	session: TraceSessionInfo;
	file: { id: number; archiveVersion?: number };
}

export type FilterKind = "all" | "calls" | "mem" | "svc" | "events";
export type MemorySearchMode = "addr" | "hex" | "text";
export type PanelId = "calltree" | "trace" | "callgraph" | "controlflow" | "registers" | "memory" | "strings" | "profiler" | "timeline" | "compare" | "diagnostics" | "journal";

export type InspectionTarget = { call: number } | { svc: number };
export interface InspectionValue {
	text: string;
	raw: string | null;
	is_address: boolean;
	type_name?: string;
	file?: { step: number; path: string | null };
}
export interface JniLink {
	step: number;
	method: string;
	argument: string;
	detail: string | null;
}
export interface Inspection {
	jni?: { method: string; inputs: JniLink[]; uses: JniLink[] };
	arguments: { name: string; value: InspectionValue }[];
	result: InspectionValue;
	typed: boolean;
	variadic_registers: { name: string; value: InspectionValue }[];
	method_count: number;
	methods: { index: number; name: InspectionValue; signature: InspectionValue; function: InspectionValue }[];
}
