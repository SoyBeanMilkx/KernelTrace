import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { filteredPosition, getKtrSteps, getKtrCalls } from "../lib/client";
import { demoCallView } from "../lib/demoCalls";
import { hexCompact } from "../lib/format";
import { BYTES_PER_ROW, MAX_MEMORY_ROWS, alignRow } from "../lib/memory";
import { useTraceFilter } from "./fileIndex";
import { useSelectedInstruction } from "./useSelectedInstruction";
import { useWorkspaceFiles } from "./useWorkspaceFiles";
import {
	bodyStart,
	CallNode,
	FilterKind,
	LoadedWorkspace,
	MemoryHighlight,
	REC_FLAG_ATOMIC_SKIP,
	REC_FLAG_GAP,
	REC_FLAG_CALL_RETURN,
	REC_FLAG_EXT_RETURN,
	REC_FLAG_FUNC_RETURN,
	REC_FLAG_LOOP_BREAK,
	TraceStep,
	TraceString,
} from "../lib/types";

import { RowSource } from "../workbench/ContinuousList";
const EMPTY_STEPS: TraceStep[] = [];
const EMPTY_NODES: CallNode[] = [];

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
		REC_FLAG_GAP | REC_FLAG_ATOMIC_SKIP |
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
		if (hexCompact(m.addr).includes(q) || (m.value !== null && hexCompact(m.value).includes(q))) {
			return true;
		}
	}
	return false;
}

export function useTraceStore() {
	const [range, setRange] = useState<[number, number]>();
	const [requestedTid, setRequestedTid] = useState<number | null>(null);
	const [selectedStep, setSelectedStepState] = useState(0);
	const [stepNavigation, setStepNavigation] = useState(0);
	const [callSelection, setCallSelection] = useState<CallNode | null>(null);
	const [includeChildren, setIncludeChildren] = useState(false);
	const [filterKind, setFilterKind] = useState<FilterKind>("all");
	const [searchQuery, setSearchQuery] = useState("");
	const [showMetaModal, setShowMetaModal] = useState(false);
	const [showSettingsModal, setShowSettingsModal] = useState(false);
	const [memoryBase, setMemoryBase] = useState(0n);
	const [memoryImage, setMemoryImage] = useState(false);
	const [soRevision, setSoRevision] = useState(0);
	const [memoryRows, setMemoryRows] = useState(64);
	const [memoryHighlight, setMemoryHighlight] = useState<MemoryHighlight | null>(null);
	const [statusMessage, setStatusMessage] = useState<string | null>(null);
	const memoryRevealRef = useRef<(() => void) | null>(null);
	const resetSelection = useCallback((loaded: LoadedWorkspace | null) => {
		setMemoryImage(false);
		setRange(undefined);
		setRequestedTid(null);
		setSelectedStepState(0);
		setCallSelection(null);
		setFilterKind("all");
		setSearchQuery("");
		setMemoryBase(alignRow(loaded?.memorySegments[2]?.base ?? BigInt(loaded?.session.module_base ?? 0)));
		setMemoryHighlight(null);
	}, []);

	const files = useWorkspaceFiles(resetSelection, setStatusMessage);
	const { workspace, workspaceReady } = files;
	const file = workspace?.file;
	const activeTid = requestedTid ?? workspace?.session.threads[0]?.tid ?? null;
	const activeThread = workspace?.session.threads.find((thread) => thread.tid === activeTid);
	const stepCount = activeThread?.step_count ?? 0;
	const selectedCall = callSelection;
	const start = Math.max(range?.[0] ?? 0, selectedCall ? bodyStart(selectedCall) : 0);
	const onlyCall = includeChildren ? null : selectedCall?.id ?? null;
	const end = Math.min(stepCount, range?.[1] ?? stepCount, selectedCall ? selectedCall.end_step + 1 : stepCount);
	const filter = useTraceFilter(file?.id, activeTid, filterKind, searchQuery, start, end, onlyCall);
	const token = filter.token;
	const demoSteps = activeTid === null ? EMPTY_STEPS : workspace?.stepsByTid[activeTid] ?? EMPTY_STEPS;
	const demoNodes = activeTid === null ? EMPTY_NODES : workspace?.callGraphsByTid[activeTid]?.nodes ?? EMPTY_NODES;
	const demoFiltered = useMemo(() => demoSteps.filter(row => row.step >= start && row.step < end && (onlyCall === null || row.call_id === onlyCall) && matchesFilter(row, filterKind) && matchesSearch(row, searchQuery)), [demoSteps, start, end, onlyCall, filterKind, searchQuery]);
	const traceRows = useMemo(() => {
		let buffered: TraceStep[] = [];
		return {
			count: file ? filter.count : demoFiltered.length,
			async load(offset: number, count: number) {
				const rows = file && activeTid !== null
					? await getKtrSteps(file.id, activeTid, token === undefined ? start + offset : offset, count, token ?? null)
					: demoFiltered.slice(offset, offset + count);
				if (count > 1) buffered = rows;
				return rows;
			},
			findStep: (step: number) => buffered.find(row => row.step === step),
		};
	}, [file, activeTid, token, filter.count, start, demoFiltered]);
	const demoCallRows = useMemo(() => demoCallView(demoNodes).rows, [demoNodes]);
	const callRows = useMemo<RowSource<CallNode>>(() => ({
		count: file ? activeThread?.call_count ?? 0 : demoCallRows.length,
		load: (offset, count, stride = 1) => file && activeTid !== null
			? getKtrCalls(file.id, activeTid, offset, count, stride)
			: Promise.resolve(Array.from({ length: Math.min(count, Math.max(0, Math.ceil((demoCallRows.length - offset) / stride))) }, (_, i) => demoCallRows[offset + i * stride])),
	}), [file, activeTid, activeThread?.call_count, demoCallRows]);
	const { row: selectedRow, acceptRow, pending } = useSelectedInstruction(file?.id, activeTid, selectedStep, workspaceReady, demoSteps, setStatusMessage);
	const currentRow = selectedRow?.step === selectedStep ? selectedRow : null;
	const [restored, restoreStep] = useState<number | null>(null);
	const [position, setPosition] = useState<{ token: number; step: number; ordinal: number }>();
	useEffect(() => {
		if (!file || token === undefined || (restored === null && onlyCall === null)) return;
		let active = true;
		void filteredPosition(file.id, token, selectedStep).then(ordinal => {
			if (active && ordinal !== null) setPosition({ token, step: selectedStep, ordinal });
		}, e => { if (active) setStatusMessage(String(e)); });
		return () => { active = false; };
	}, [file, token, restored, selectedStep, onlyCall]);
	const filteredOrdinal = position && position.token === token && position.step === selectedStep ? position.ordinal : undefined;
	const rowOrdinal = file
		? filter.filtered ? filteredOrdinal : selectedStep - start
		: demoFiltered.findIndex(row => row.step === selectedStep);

	const setSelectedStep = useCallback((step: number, row = traceRows.findStep(step)) => {
		restoreStep(null);
		if (row) acceptRow(row);
		setSelectedStepState(step);
		setStepNavigation(n => n + 1);
		setMemoryHighlight(prev => prev?.kind === "match" ? prev : null);
	}, [traceRows, acceptRow]);
	const selectRow = useCallback((row: TraceStep) => setSelectedStep(row.step, row), [setSelectedStep]);

	const setActiveTid = useCallback((tid: number) => {
		if (tid === activeTid) {
			return;
		}
		setRange(undefined);
		setRequestedTid(tid);
		setSelectedStep(0);
		setCallSelection(null);
		setMemoryHighlight(null);
	}, [activeTid, setSelectedStep]);

	const selectCall = useCallback((call: CallNode | null) => {
		setCallSelection(call);
		if (call) {
			const step = Math.min(bodyStart(call), call.end_step);
			if (call.tid !== activeTid || (range && (call.end_step < range[0] || step >= range[1]))) {
				setRange(undefined);
				setRequestedTid(call.tid);
				setSelectedStepState(step);
			} else {
				setSelectedStep(Math.max(step, range?.[0] ?? 0));
			}
		}
	}, [setSelectedStep, activeTid, range]);

	const jumpToStep = useCallback((step: number, keepCall = false) => {
		if (!Number.isSafeInteger(step) || step < 0 || step >= stepCount) {
			return;
		}
		if (!keepCall) setCallSelection(null);
		if (range && (step < range[0] || step >= range[1])) setRange(undefined);
		setFilterKind("all");
		setSearchQuery("");
		setSelectedStep(step);
	}, [stepCount, setSelectedStep, range]);

	function visitReference(tid: number, step: number, restore = false) {
		if (tid !== activeTid || (range && (step < range[0] || step >= range[1]))) setRange(undefined);
		restoreStep(restore ? step : null);
		setRequestedTid(tid);
		setCallSelection(null);
		setFilterKind("all");
		setSearchQuery("");
		setSelectedStepState(step);
		setStepNavigation(n => n + 1);
		setMemoryHighlight(null);
	}

	function captureLocation() {
		return () => {
			restoreStep(selectedStep);
			setRange(range);
			setRequestedTid(activeTid);
			setCallSelection(selectedCall);
			setIncludeChildren(includeChildren);
			setFilterKind(filterKind);
			setSearchQuery(searchQuery);
			setSelectedStepState(selectedStep);
			setStepNavigation(n => n + 1);
			setMemoryBase(memoryBase);
			setMemoryRows(memoryRows);
			setMemoryImage(memoryImage);
			setMemoryHighlight(memoryHighlight);
		};
	}

	const registerMemoryReveal = useCallback((fn: (() => void) | null) => {
		memoryRevealRef.current = fn;
	}, []);

	const focusMemory = useCallback(
		(addr: bigint, length = 1, kind: "cursor" | "match" = "cursor", image = false) => {
			setMemoryImage(image);
			setMemoryBase(alignRow(addr));
			setMemoryHighlight(length > 0 ? { addr, length, kind } : null);
			memoryRevealRef.current?.();
		},
		[],
	);

	const inspectString = useCallback((row: TraceString, byteOffset: number, byteLength: number) => {
		if (row.step !== null) {
			setRange(undefined);
			setRequestedTid(row.tid);
			setCallSelection(null);
			setFilterKind("all");
			setSearchQuery("");
			setSelectedStep(row.step);
		}
		const addr = BigInt(row.address) + BigInt(byteOffset);
		const rows = Math.ceil((Number(addr - alignRow(addr)) + byteLength) / BYTES_PER_ROW);
		setMemoryRows(current => Math.max(current, Math.min(rows, MAX_MEMORY_ROWS)));
		focusMemory(addr, byteLength, "match", row.step === null);
	}, [focusMemory, setSelectedStep]);

	const clearMemoryHighlight = useCallback(() => {
		setMemoryHighlight(null);
	}, []);

	const refreshSoImage = useCallback(() => setSoRevision(n => n + 1), []);
	const session = useMemo(() => workspace && ({
		workspace, workspaceReady, soRevision, refreshSoImage, inspectString, focusMemory, setStatusMessage,
	}), [workspace, workspaceReady, soRevision, refreshSoImage, inspectString, focusMemory]);
	const calls = useMemo(() => ({
		range, setRange, callRows, activeTid, selectedCall, selectCall, setActiveTid, setSelectedStep, includeChildren, setIncludeChildren,
	}), [range, setRange, callRows, activeTid, selectedCall, selectCall, setActiveTid, setSelectedStep, includeChildren]);
	const memory = useMemo(() => ({
		memoryBase, memoryRows, memoryImage, memoryHighlight, setMemoryImage, setMemoryRows, clearMemoryHighlight,
	}), [memoryBase, memoryRows, memoryImage, memoryHighlight, clearMemoryHighlight]);
	const traceView = useMemo(() => ({
		traceRows, rowOrdinal, selectedStep, stepNavigation, stepCount, filterKind, searchQuery, searching: filter.searching,
		searchError: filter.error, retrySearch: filter.retry,
		jumpToStep, selectRow, setFilterKind, setSearchQuery,
	}), [traceRows, rowOrdinal, selectedStep, stepNavigation, stepCount, filterKind, searchQuery, filter.searching, filter.error, filter.retry, jumpToStep, selectRow]);
	const instruction = useMemo(() => ({ selectedStep, selectedRow, currentRow, pending }), [selectedStep, selectedRow, currentRow, pending]);

	return {
		...files, captureLocation, visitReference, session, calls, memory, traceView, instruction, registerMemoryReveal,
		showMetaModal, setShowMetaModal, showSettingsModal, setShowSettingsModal, statusMessage, setStatusMessage,
	};
}
