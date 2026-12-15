import { Channel, invoke } from "./invoke";
import type { MemoryByte } from "./types";
import { open, save } from "@tauri-apps/plugin-dialog";
import { AccessKind, Confidence, Inspection, InspectionTarget, CallLocation, CallNode, CallSort, FilterKind, IndexStatus, Invocation, LoadedWorkspace, TraceSessionInfo, TraceStep, StringSource, TraceString } from "./types";

interface WorkspacePayload {
	archiveVersion?: number;
	id: number;
	session: TraceSessionInfo;
}

export function isTauriRuntime(): boolean {
	return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function chooseTracePath() {
	const path = await open({
		multiple: false,
		filters: [{ name: "Trace or saved analysis", extensions: ["ktr", "atr"] }],
	});
	return typeof path === "string" ? path : null;
}

export function chooseSymbolLibraries() {
	return open({
		multiple: true,
		title: "Select shared libraries matching the recorded modules",
		filters: [{ name: "Shared libraries", extensions: ["so"] }],
	});
}

export function chooseIndexDirectory() {
	return open({ directory: true, multiple: false, title: "选择存放临时索引的文件夹" });
}

export async function openTraceFile(path: string, tempDir?: string, compareTo?: number, symbolLibraries?: string[]): Promise<LoadedWorkspace> {
	const { session, ...file } = await invoke<WorkspacePayload>("open_ktr_workspace", { path, tempDir, compareTo, symbolLibraries });
	return { session, file };
}

export async function chooseAnalysisPath(source: string) {
	return save({ title: "Save Analysis As", defaultPath: source.replace(/\.[^./\\]+$/, "") + ".atr",
		filters: [{ name: "Cortex analysis", extensions: ["atr"] }] });
}

export function saveAnalysis(id: number, path: string) {
	return invoke<void>("save_atr_workspace", { id, path });
}

export function closeKtrFile(id: number) {
	return invoke("close_ktr_workspace", { id });
}

export function getKtrStatus(id: number) {
	return invoke<IndexStatus>("get_ktr_status", { id });
}

export function getKtrSteps(id: number, tid: number, start: number, count: number, query: number | null = null) {
	return invoke<TraceStep[]>("get_ktr_steps", { id, tid, start, count, query });
}

export function getInvocations(id: number, tid: number) {
	return invoke<Invocation[]>("get_ktr_invocations", { id, tid });
}

export function getKtrCalls(id: number, tid: number, start: number, count: number, stride = 1, foldLibraries = false) {
	return invoke<CallNode[]>("get_ktr_calls", { id, tid, start, count, stride, foldLibraries });
}

export function getFoldedCallPosition(id: number, tid: number, callId?: number) {
	return invoke<{ count: number; location: CallLocation | null }>("get_folded_call_position", { id, tid, callId });
}

export function searchKtrCalls(id: number, tid: number, query: string, foldLibraries: boolean, start: number, count: number, callId?: number, sort: CallSort = "call", range?: [number, number], stride = 1) {
	return invoke<{ count: number; location: CallLocation | null; rows: CallNode[] }>("search_ktr_calls", {
		id, request: { tid, query, foldLibraries, start, count, callId, sort, range, stride },
	});
}

export function filterKtrSteps(id: number, tid: number, token: number, kind: FilterKind, text: string, start: number, end: number, call: number | null,
	onProgress: (scanned: number, total: number, count: number) => void) {
	const progress = new Channel<[number, number, number]>(values => onProgress(...values));
	return invoke<number>("filter_ktr_steps", { id, token, progress, request: { tid, kind, text, start, end, call } });
}

export function filteredPosition(id: number, token: number, step: number) {
	return invoke<number | null>("filtered_position", { id, token, step });
}

export function cancelFilter(token: number) {
	return invoke("cancel_ktr_filter", { token });
}

export function getTraceStrings(id: number, source: StringSource, query: string, start: number, count: number, scope?: [number, [number, number] | null], call?: number) {
	return invoke<{ total: number; rows: TraceString[]; available: boolean }>("get_trace_strings", { id, source, query, start, count, scope, call });
}

export async function chooseSoImage(id: number, moduleName: string) {
	const path = await open({ multiple: false, title: `Select ${moduleName}`, filters: [{ name: "Shared library", extensions: ["so"] }] });
	if (!path) return false;
	await invoke("attach_so_image", { id, path });
	return true;
}

export function getSoMemory(id: number, address: bigint, size: number) {
	return invoke<(number | null)[]>("get_so_memory", { id, address: address.toString(16), size });
}

interface HistoryByte {
	offset: number;
	step: number;
	value: number | null;
	kind: AccessKind;
	confidence: Confidence;
	evidence: NonNullable<MemoryByte["evidence"]>;
	validity: NonNullable<MemoryByte["validity"]>;
	reason: string | null;
	stale_since: number | null;
}

export function getKtrMemory(id: number, tid: number, step: number, base: bigint, size: number) {
	return invoke<{ cells: HistoryByte[]; tags: number[] }>("get_ktr_memory", { id, tid, step, size, baseHex: base.toString(16) });
}

export function inspectKtrEvent(id: number, tid: number, target: InspectionTarget, methodStart: number) {
	return invoke<Inspection>("inspect_ktr_event", { id, tid, target, methodStart });
}

export function getCallAtStep(id: number, tid: number, step: number, active: number) {
	return invoke<CallNode | null>("get_call_at_step", { id, tid, step, active });
}
