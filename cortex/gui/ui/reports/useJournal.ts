import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { FilterKind, Invocation } from "../lib/types";
import type { useTraceStore } from "../state/trace";

export interface View {
	tid: number;
	step: number;
	filter: FilterKind;
	query: string;
	range?: [number, number];
	invocation?: Invocation;
}
export interface Saved extends View {
	name: string;
}
type History = { rows: View[]; cursor: number };
type Store = ReturnType<typeof useTraceStore>;

export function useJournal(store: Store, reveal: () => void) {
	const { workspace, workspaceReady, calls, instruction, traceView } = store;
	const session = workspace?.session;
	const key =
		session && workspace?.file ? "cortex.gui.views." + JSON.stringify([session.path, session.file_bytes, session.entry_pc]) : "";
	const [saved, setSaved] = useState<Saved[]>([]);
	const [history, setHistory] = useState<History>({ rows: [], cursor: -1 });
	const current: View = {
		tid: calls.activeTid ?? -1,
		step: instruction.selectedStep,
		filter: traceView.filterKind,
		query: traceView.searchQuery,
		range: calls.selection,
		invocation: calls.invocation,
	};
	const valid = (v: View) => {
		const count = session?.threads.find((t) => t.tid === v?.tid)?.step_count ?? 0;
		return (
			Number.isSafeInteger(v?.step) &&
			v.step >= 0 &&
			v.step < count &&
			typeof v.query === "string" &&
			["all", "mem", "calls", "events", "svc"].includes(v.filter) &&
			(!v.invocation || (Number.isSafeInteger(v.invocation.id) && Number.isSafeInteger(v.invocation.steps)
				&& Number.isSafeInteger(v.invocation.first)
				&& Number.isSafeInteger(v.invocation.last) && v.invocation.first >= 0 && v.invocation.first <= v.step
				&& v.invocation.last >= v.step && v.invocation.last < count)) &&
			(!v.range ||
				(Array.isArray(v.range) &&
					v.range.length === 2 &&
					v.range.every(Number.isSafeInteger) &&
					v.range[0] >= 0 &&
					v.range[0] <= v.step &&
					v.step < v.range[1] &&
					v.range[1] <= count &&
					(!v.invocation || (v.range[0] >= v.invocation.first && v.range[1] <= v.invocation.last + 1))))
		);
	};
	function apply(v: View, show = true) {
		if (!valid(v)) return;
		store.visitReference(v.tid, v.step, true);
		calls.setInvocation(v.invocation);
		calls.setSelection(v.range);
		traceView.setFilterKind(v.filter);
		traceView.setSearchQuery(v.query);
		if (show) reveal();
	}
	const initialized = useRef(false);
	const ready = !!key && workspaceReady;
	const signature = JSON.stringify(current);
	const skip = useRef<string | undefined>(undefined);
	useLayoutEffect(() => {
		if (!ready || initialized.current) return;
		initialized.current = true;
		try {
			const data = JSON.parse(localStorage.getItem(key) ?? "{}");
			if (Array.isArray(data.saved)) setSaved(data.saved.filter(valid));
			if (data.last && valid(data.last) && !store.instruction.selectedStep && store.primary?.file?.id === workspace?.file?.id) {
				if (JSON.stringify(data.last) !== signature) skip.current = signature;
				apply(data.last, false);
			}
		} catch {
			store.setStatusMessage("Could not restore the saved view.");
		}
	}, [ready, key]);
	useEffect(() => {
		if (!ready || !valid(current)) return;
		if (skip.current === signature) {
			skip.current = undefined;
			return;
		}
		try {
			localStorage.setItem(key, JSON.stringify({ last: current, saved }));
		} catch {
			store.setStatusMessage("Could not save this view locally.");
		}
		setHistory((h) => {
			const prev = h.rows[h.cursor];
			if (prev?.tid === current.tid && prev.step === current.step) {
				return { ...h, rows: h.rows.map((v, i) => (i === h.cursor ? current : v)) };
			}
			const rows = [...h.rows.slice(0, h.cursor + 1), current].slice(-128);
			return { rows, cursor: rows.length - 1 };
		});
	}, [ready, signature, saved]);
	function go(cursor: number) {
		const target = history.rows[cursor];
		if (target) {
			setHistory({ ...history, cursor });
			apply(target);
		}
	}
	return { current, history, go, saved, setSaved, apply, key };
}
