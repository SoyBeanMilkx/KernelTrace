import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { filteredPosition, getKtrSteps, getKtrCalls } from "../lib/client";
import { BYTES_PER_ROW, MAX_MEMORY_ROWS, alignRow } from "../lib/memory";
import { useTraceFilter } from "./fileIndex";
import { useSelectedInstruction } from "./useSelectedInstruction";
import { useWorkspaceFiles } from "./useWorkspaceFiles";
import {
	bodyStart,
	CallNode,
	FilterKind,
	Invocation,
	LoadedWorkspace,
	MemoryHighlight,
	TraceStep,
	TraceString,
} from "../lib/types";

import { RowSource } from "../workbench/ContinuousList";

export function useTraceStore() {
	const [invocation, setInvocation] = useState<Invocation>();
	const [selection, setSelection] = useState<[number, number]>();
	const invocationRange = useMemo<[number, number] | undefined>(() =>
		invocation && [invocation.first, invocation.last + 1], [invocation]);
	const range = selection ?? invocationRange;
	const clearScope = useCallback(() => {
		setInvocation(undefined);
		setSelection(undefined);
	}, []);
	const setRange = useCallback((next?: [number, number]) => {
		if ((!next && !selection) || (next && invocation && (next[0] < invocation.first || next[1] > invocation.last + 1))) {
			setInvocation(undefined);
		}
		setSelection(next);
	}, [invocation, selection]);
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
		clearScope();
		setRequestedTid(null);
		setSelectedStepState(0);
		setCallSelection(null);
		setFilterKind("all");
		setSearchQuery("");
		setMemoryBase(alignRow(BigInt(loaded?.session.module_base ?? 0)));
		setMemoryHighlight(null);
	}, [clearScope]);

	const files = useWorkspaceFiles(resetSelection, setStatusMessage);
	const { workspace, workspaceReady } = files;
	const file = workspace?.file;
	const threads = workspace?.session.threads;
	const largest = useMemo(() => threads?.reduce((best, thread) => thread.step_count > best.step_count ? thread : best, threads[0]), [threads]);
	const activeTid = requestedTid ?? largest?.tid ?? null;
	const activeThread = workspace?.session.threads.find((thread) => thread.tid === activeTid);
	const stepCount = activeThread?.step_count ?? 0;
	const selectedCall = callSelection;
	const traceScope = selectedCall?.total_steps ? selectedCall : null;
	const start = Math.max(range?.[0] ?? 0, traceScope ? bodyStart(traceScope) : 0);
	const onlyCall = includeChildren ? null : traceScope?.id ?? null;
	const end = Math.min(stepCount, range?.[1] ?? stepCount, traceScope ? traceScope.end_step + 1 : stepCount);
	const filter = useTraceFilter(file?.id, activeTid, filterKind, searchQuery, start, end, onlyCall);
	const token = filter.token;
	const traceSource = useMemo(() => {
		let buffered: TraceStep[] = [];
		return {
			async load(offset: number, count: number) {
				const rows = file && activeTid !== null
					? await getKtrSteps(file.id, activeTid, token === undefined ? start + offset : offset, count, token ?? null)
					: [];
				if (count > 1) buffered = rows;
				return rows;
			},
			findStep: (step: number) => buffered.find(row => row.step === step),
		};
	}, [file, activeTid, token, start]);
	const rowCount = filter.count;
	const traceRows = useMemo(() => ({ ...traceSource, count: rowCount }), [traceSource, rowCount]);
	const callRows = useMemo<RowSource<CallNode>>(() => ({
		count: activeThread?.call_count ?? 0,
		load: (offset, count, stride = 1) => file && activeTid !== null
			? getKtrCalls(file.id, activeTid, offset, count, stride)
			: Promise.resolve([]),
	}), [file, activeTid, activeThread?.call_count]);
	const { row: detail, acceptRow, pending } = useSelectedInstruction(file?.id, activeTid, selectedStep, workspaceReady, setStatusMessage);
	const selectedRow = detail && (!invocation || (detail.step >= invocation.first && detail.step <= invocation.last)) ? detail : null;
	const currentRow = selectedRow?.step === selectedStep ? selectedRow : null;
	const [restored, restoreStep] = useState<number | null>(null);
	const [position, setPosition] = useState<{ token: number; step: number; ordinal: number }>();
	useEffect(() => {
		if (!file || token === undefined || filter.searching || (restored === null && onlyCall === null)) return;
		let active = true;
		void filteredPosition(file.id, token, selectedStep).then(ordinal => {
			if (active && ordinal !== null) setPosition({ token, step: selectedStep, ordinal });
		}, e => { if (active) setStatusMessage(String(e)); });
		return () => { active = false; };
	}, [file, token, restored, selectedStep, onlyCall, filter.searching]);
	const filteredOrdinal = position && position.token === token && position.step === selectedStep ? position.ordinal : undefined;
	const rowOrdinal = filter.filtered ? filteredOrdinal : selectedStep - start;

	const setSelectedStep = useCallback((step: number, row = traceSource.findStep(step)) => {
		restoreStep(null);
		if (row) acceptRow(row);
		setSelectedStepState(step);
		setStepNavigation(n => n + 1);
		setMemoryHighlight(prev => prev?.kind === "match" ? prev : null);
	}, [traceSource, acceptRow]);
	const selectRow = useCallback((row: TraceStep) => setSelectedStep(row.step, row), [setSelectedStep]);

	const setActiveTid = useCallback((tid: number) => {
		if (tid === activeTid) {
			return;
		}
		clearScope();
		setRequestedTid(tid);
		setSelectedStep(0);
		setCallSelection(null);
		setMemoryHighlight(null);
	}, [activeTid, setSelectedStep, clearScope]);

	const selectInvocation = useCallback((next?: Invocation) => {
		setSelection(undefined);
		setInvocation(next);
		setCallSelection(null);
		setMemoryHighlight(null);
		setSelectedStep(next?.first ?? selectedStep);
	}, [selectedStep, setSelectedStep]);

	const selectCall = useCallback((call: CallNode | null) => {
		setCallSelection(call);
		if (call) {
			const step = call.total_steps ? bodyStart(call) : call.start_step;
			if (!call.total_steps) {
				setFilterKind("all");
				setSearchQuery("");
			}
			if (call.tid !== activeTid || (range && (call.end_step < range[0] || step >= range[1]))) {
				setSelection(undefined);
				if (call.tid !== activeTid || !invocation || step < invocation.first || step > invocation.last) setInvocation(undefined);
				setRequestedTid(call.tid);
				setSelectedStepState(step);
			} else {
				setSelectedStep(Math.max(step, range?.[0] ?? 0));
			}
		}
	}, [setSelectedStep, activeTid, range, invocation]);

	const jumpToStep = useCallback((step: number, keepCall = false) => {
		if (!Number.isSafeInteger(step) || step < 0 || step >= stepCount) {
			return;
		}
		if (!keepCall) setCallSelection(null);
		if (range && (step < range[0] || step >= range[1])) setSelection(undefined);
		if (invocation && (step < invocation.first || step > invocation.last)) setInvocation(undefined);
		setFilterKind("all");
		setSearchQuery("");
		setSelectedStep(step);
	}, [stepCount, setSelectedStep, range, invocation]);

	function visitReference(tid: number, step: number, restore = false) {
		if (tid !== activeTid || (range && (step < range[0] || step >= range[1]))) setSelection(undefined);
		if (tid !== activeTid || (invocation && (step < invocation.first || step > invocation.last))) setInvocation(undefined);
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
			setSelection(selection);
			setInvocation(invocation);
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
			setSelection(undefined);
			if (row.tid !== activeTid || (invocation && (row.step < invocation.first || row.step > invocation.last))) setInvocation(undefined);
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
	}, [focusMemory, setSelectedStep, activeTid, invocation]);

	const clearMemoryHighlight = useCallback(() => {
		setMemoryHighlight(null);
	}, []);

	const refreshSoImage = useCallback(() => setSoRevision(n => n + 1), []);
	const session = useMemo(() => workspace && ({
		workspace, workspaceReady, soRevision, refreshSoImage, inspectString, focusMemory, setStatusMessage,
	}), [workspace, workspaceReady, soRevision, refreshSoImage, inspectString, focusMemory]);
	const calls = useMemo(() => ({
		range, setRange, selection, setSelection, invocation, setInvocation, selectInvocation, invocationRange,
		callRows, activeTid, selectedCall, selectCall, setActiveTid, setSelectedStep, includeChildren, setIncludeChildren,
	}), [range, setRange, selection, invocation, selectInvocation, invocationRange, callRows, activeTid, selectedCall, selectCall, setActiveTid, setSelectedStep, includeChildren]);
	const memory = useMemo(() => ({
		memoryBase, memoryRows, memoryImage, memoryHighlight, setMemoryImage, setMemoryRows, clearMemoryHighlight,
	}), [memoryBase, memoryRows, memoryImage, memoryHighlight, clearMemoryHighlight]);
	const traceView = useMemo(() => ({
		traceRows, traceScope, rowOrdinal, selectedStep, stepNavigation, stepCount, filterKind, searchQuery, searching: filter.searching,
		searchProgress: filter.progress, searchError: filter.error, retrySearch: filter.retry,
		jumpToStep, selectRow, setFilterKind, setSearchQuery,
	}), [traceRows, traceScope, rowOrdinal, selectedStep, stepNavigation, stepCount, filterKind, searchQuery, filter.searching, filter.progress, filter.error, filter.retry, jumpToStep, selectRow]);
	const instruction = useMemo(() => ({ selectedStep, selectedRow, currentRow, pending }), [selectedStep, selectedRow, currentRow, pending]);

	return {
		...files, captureLocation, visitReference, session, calls, memory, traceView, instruction, registerMemoryReveal,
		showMetaModal, setShowMetaModal, showSettingsModal, setShowSettingsModal, statusMessage, setStatusMessage,
	};
}
