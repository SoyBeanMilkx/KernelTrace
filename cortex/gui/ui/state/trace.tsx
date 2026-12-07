import { createContext, useCallback, useContext, useMemo, useRef, useState } from "react";
import { loadDemoWorkspace, openKtrFile } from "../lib/client";
import { hexCompact } from "../lib/format";
import { MemorySnapshot, buildMemorySnapshot } from "../lib/memory";
import {
	CallGraph,
	CallNode,
	FilterKind,
	LoadedWorkspace,
	MemoryHighlight,
	REC_FLAG_ATOMIC_SKIP,
	REC_FLAG_CALL_RETURN,
	REC_FLAG_EXT_RETURN,
	REC_FLAG_FUNC_RETURN,
	REC_FLAG_LOOP_BREAK,
	TraceStep,
} from "../lib/types";

const EMPTY_GRAPH: CallGraph = { nodes: [], edges: [] };

export interface TraceState {
	workspace: LoadedWorkspace;
	activeTid: number | null;
	selectedStep: number;
	selectedCallId: number | null;
	filterKind: FilterKind;
	searchQuery: string;
	showMetaModal: boolean;
	showSettingsModal: boolean;
	memoryBase: number;
	memoryHighlight: MemoryHighlight | null;
	statusMessage: string | null;
	steps: TraceStep[];
	filteredSteps: TraceStep[];
	selectedRow: TraceStep | null;
	callGraph: CallGraph;
	selectedCall: CallNode | null;
	memorySnapshot: MemorySnapshot;
	setActiveTid: (tid: number) => void;
	setSelectedStep: (step: number) => void;
	selectCall: (callId: number | null, jumpToStep?: boolean) => void;
	setFilterKind: (kind: FilterKind) => void;
	setSearchQuery: (q: string) => void;
	setShowMetaModal: (open: boolean) => void;
	setShowSettingsModal: (open: boolean) => void;
	setStatusMessage: (msg: string | null) => void;
	focusMemory: (addr: number, length?: number, kind?: "cursor" | "match") => void;
	clearMemoryHighlight: () => void;
	registerMemoryReveal: (fn: (() => void) | null) => void;
	handleOpenFile: () => Promise<void>;
	handleLoadDemo: () => void;
}

export const TraceContext = createContext<TraceState | null>(null);

export function useTrace(): TraceState {
	const ctx = useContext(TraceContext);
	if (!ctx) {
		throw new Error("useTrace must be used within TraceContext");
	}
	return ctx;
}

function matchesFilter(row: TraceStep, kind: FilterKind): boolean {
	if (kind === "all") {
		return true;
	} else if (kind === "calls") {
		return row.call_target !== null || row.mnemonic === "ret";
	} else if (kind === "mem") {
		return row.mem.length > 0;
	} else if (kind === "svc") {
		return row.svc !== null;
	}
	const mask =
		REC_FLAG_ATOMIC_SKIP |
		REC_FLAG_EXT_RETURN |
		REC_FLAG_LOOP_BREAK |
		REC_FLAG_CALL_RETURN |
		REC_FLAG_FUNC_RETURN;
	return (row.flags & mask) !== 0;
}

function matchesSearch(row: TraceStep, rawQuery: string): boolean {
	const q = rawQuery.trim().toLowerCase();
	if (!q) {
		return true;
	}
	if (row.mnemonic.toLowerCase().includes(q) || row.operands.toLowerCase().includes(q)) {
		return true;
	}
	if (hexCompact(row.offset).includes(q) || hexCompact(row.pc).includes(q)) {
		return true;
	}
	if (row.call_target && row.call_target.toLowerCase().includes(q)) {
		return true;
	}
	if (row.svc && (row.svc.name.toLowerCase().includes(q) || String(row.svc.number) === q)) {
		return true;
	}
	for (const d of row.deltas) {
		if (d.name.toLowerCase().includes(q) || hexCompact(d.after).includes(q)) {
			return true;
		}
	}
	for (const m of row.mem) {
		if (hexCompact(m.addr).includes(q) || hexCompact(m.value).includes(q)) {
			return true;
		}
	}
	return false;
}

function alignRow(addr: number): number {
	return Math.floor(addr / 16) * 16;
}

export function useTraceStore(): TraceState {
	const [workspace, setWorkspace] = useState<LoadedWorkspace>(() => loadDemoWorkspace());
	const [activeTid, setActiveTidState] = useState<number | null>(
		() => workspace.session.threads[0]?.tid ?? null,
	);
	const [selectedStep, setSelectedStepState] = useState<number>(0);
	const [selectedCallId, setSelectedCallId] = useState<number | null>(null);
	const [filterKind, setFilterKind] = useState<FilterKind>("all");
	const [searchQuery, setSearchQuery] = useState<string>("");
	const [showMetaModal, setShowMetaModal] = useState<boolean>(false);
	const [showSettingsModal, setShowSettingsModal] = useState<boolean>(false);
	const [memoryBase, setMemoryBase] = useState<number>(
		() => workspace.memorySegments[2]?.base ?? workspace.session.module_base,
	);
	const [memoryHighlight, setMemoryHighlight] = useState<MemoryHighlight | null>(null);
	const [statusMessage, setStatusMessage] = useState<string | null>(null);
	const memoryRevealRef = useRef<(() => void) | null>(null);

	const steps = useMemo(
		() => (activeTid === null ? [] : workspace.stepsByTid[activeTid] ?? []),
		[workspace, activeTid],
	);

	const callGraph = useMemo(
		() => (activeTid === null ? EMPTY_GRAPH : workspace.callGraphsByTid[activeTid] ?? EMPTY_GRAPH),
		[workspace, activeTid],
	);

	const filteredSteps = useMemo(() => {
		const scoped =
			selectedCallId !== null
				? callGraph.nodes.find((n) => n.id === selectedCallId) ?? null
				: null;
		return steps.filter((row) => {
			if (scoped && (row.step < scoped.start_step || row.step > scoped.end_step)) {
				return false;
			}
			return matchesFilter(row, filterKind) && matchesSearch(row, searchQuery);
		});
	}, [steps, callGraph.nodes, selectedCallId, filterKind, searchQuery]);

	const selectedRow = useMemo(
		() => steps.find((r) => r.step === selectedStep) ?? filteredSteps[0] ?? null,
		[steps, filteredSteps, selectedStep],
	);

	const selectedCall = useMemo(
		() =>
			selectedCallId === null
				? null
				: callGraph.nodes.find((n) => n.id === selectedCallId) ?? null,
		[callGraph.nodes, selectedCallId],
	);

	const memorySnapshot = useMemo(
		() => buildMemorySnapshot(workspace.memorySegments, steps, selectedStep),
		[workspace.memorySegments, steps, selectedStep],
	);

	const setSelectedStep = useCallback((step: number) => {
		setSelectedStepState(step);
		setMemoryHighlight((prev) => (prev?.kind === "match" ? prev : null));
	}, []);

	const setActiveTid = useCallback((tid: number) => {
		setActiveTidState(tid);
		setSelectedStepState(0);
		setSelectedCallId(null);
		setMemoryHighlight(null);
	}, []);

	const selectCall = useCallback(
		(callId: number | null, jumpToStep = true) => {
			setSelectedCallId(callId);
			if (callId !== null && jumpToStep) {
				const node = callGraph.nodes.find((n) => n.id === callId);
				if (node) {
					setSelectedStep(node.start_step);
				}
			}
		},
		[callGraph.nodes, setSelectedStep],
	);

	const registerMemoryReveal = useCallback((fn: (() => void) | null) => {
		memoryRevealRef.current = fn;
	}, []);

	const focusMemory = useCallback(
		(addr: number, length = 1, kind: "cursor" | "match" = "cursor") => {
			setMemoryBase(alignRow(addr));
			setMemoryHighlight(length > 0 ? { addr, length, kind } : null);
			memoryRevealRef.current?.();
		},
		[],
	);

	const clearMemoryHighlight = useCallback(() => {
		setMemoryHighlight(null);
	}, []);

	const handleOpenFile = useCallback(async () => {
		try {
			const loaded = await openKtrFile();
			if (!loaded) {
				setStatusMessage("请在 Tauri 桌面窗口中打开本地 .ktr 文件");
				return;
			}
			setWorkspace(loaded);
			setActiveTidState(loaded.session.threads[0]?.tid ?? null);
			setSelectedStepState(0);
			setSelectedCallId(null);
			setMemoryBase(alignRow(loaded.session.module_base));
			setMemoryHighlight(null);
			const loadedCount = loaded.session.loaded_steps ?? loaded.session.total_steps;
			if (loaded.session.truncated) {
				setStatusMessage(
					`已加载前 ${loadedCount.toLocaleString()} 步（文件总计 ${loaded.session.total_steps.toLocaleString()} 步）`,
				);
			} else {
				setStatusMessage(`已加载 ${loadedCount.toLocaleString()} 步`);
			}
		} catch (err) {
			setStatusMessage(String(err));
		}
	}, []);

	const handleLoadDemo = useCallback(() => {
		const demo = loadDemoWorkspace();
		setWorkspace(demo);
		setActiveTidState(demo.session.threads[0]?.tid ?? null);
		setSelectedStepState(0);
		setSelectedCallId(null);
		setFilterKind("all");
		setSearchQuery("");
		setMemoryBase(demo.memorySegments[2]?.base ?? demo.session.module_base);
		setMemoryHighlight(null);
		setStatusMessage(null);
	}, []);

	return {
		workspace,
		activeTid,
		selectedStep,
		selectedCallId,
		filterKind,
		searchQuery,
		showMetaModal,
		showSettingsModal,
		memoryBase,
		memoryHighlight,
		statusMessage,
		steps,
		filteredSteps,
		selectedRow,
		callGraph,
		selectedCall,
		memorySnapshot,
		setActiveTid,
		setSelectedStep,
		selectCall,
		setFilterKind,
		setSearchQuery,
		setShowMetaModal,
		setShowSettingsModal,
		setStatusMessage,
		focusMemory,
		clearMemoryHighlight,
		registerMemoryReveal,
		handleOpenFile,
		handleLoadDemo,
	};
}
