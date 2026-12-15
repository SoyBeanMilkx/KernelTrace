import { Channel, invoke } from "../lib/invoke";
import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { getKtrCalls } from "../lib/client";
import type { CallNode, PanelId } from "../lib/types";
import type { useTraceStore } from "../state/trace";
import { useJournal } from "./useJournal";

export interface Location {
	tid: number;
	id: number;
}
export interface ResultTab {
	title: string;
	tid: number;
	rows: { step: number; instruction: string; function: string }[];
}
type Store = ReturnType<typeof useTraceStore>;
type Reveal = (id: PanelId) => void;
let serial = Date.now() * 8;

function useWorkspace(store: Store, reveal: Reveal) {
	const { workspace, calls, setStatusMessage } = store;
	const id = workspace?.file?.id;
	const ready = id !== undefined && store.workspaceReady;
	const journal = useJournal(store, () => reveal("trace"));
	const [baseline, setBaseline] = useState<CallNode>();
	const [target, setTarget] = useState<CallNode>();
	const [allThreads, setAllThreads] = useState(false);
	const [candidate, setCandidate] = useState<CallNode>();
	const [tabs, setTabs] = useState<ResultTab[]>([]);
	const [tab, setTab] = useState<ResultTab>();
	const [scanned, setScanned] = useState<Record<number, boolean>>({});
	const checked = useMemo(() => ({ ...store.clocks, ...scanned }), [store.clocks, scanned]);
	const [scan, setScan] = useState<{ tid: number; fraction: number }>();
	const active = useRef(0);
	const version = useRef(0);
	function stop() {
		if (active.current) void invoke("cancel_recording_scan", { token: active.current });
		active.current = 0;
		setScan(undefined);
	}
	useEffect(
		() => () => {
			version.current++;
			stop();
		},
		[]
	);
	async function check(tid: number) {
		const token = (active.current = ++serial);
		const update = (fraction: number) => {
			if (token === active.current) setScan({ tid, fraction });
		};
		update(0);
		try {
			const usable = await invoke<boolean>("scan_recording", { id, tid, token, progress: new Channel<number>(update) });
			if (token === active.current) setScanned((v) => ({ ...v, [tid]: usable }));
		} catch (e) {
			if (token === active.current) setStatusMessage(String(e));
		} finally {
			if (token === active.current) stop();
		}
	}
	function jump(tid: number, step: number) {
		store.visitReference(tid, step);
		reveal("trace");
	}
	function selectRange(tid: number, start: number, end: number) {
		if (start >= end) return;
		store.visitReference(tid, start);
		calls.setRange([start, end]);
	}
	async function load(at: Location, action: (n: CallNode) => void) {
		if (!ready) return;
		const token = ++version.current;
		try {
			const [node] = await getKtrCalls(id, at.tid, at.id, 1);
			if (node && token === version.current) action(node);
		} catch (e) {
			if (token === version.current) setStatusMessage(String(e));
		}
	}
	function compare(n: CallNode, pair = false, all = false) {
		setAllThreads(all);
		setTarget(n);
		setCandidate(pair ? n : undefined);
		reveal("compare");
	}
	function pin(result: ResultTab) {
		setTabs((v) => [...v, result]);
		setTab(result);
		reveal("journal");
	}
	return {
		id,
		ready,
		journal,
		jump,
		selectRange,
		reveal,
		load,
		baseline,
		setBaseline,
		target,
		candidate,
		setCandidate,
		allThreads,
		compare,
		tabs,
		setTabs,
		tab,
		setTab,
		pin,
		checked,
		scan,
		check,
		stop,
	};
}

const Context = createContext<ReturnType<typeof useWorkspace> | null>(null);
export function useReports() {
	const state = useContext(Context);
	if (!state) throw new Error("Analysis workspace unavailable");
	return state;
}
export function ReportsWorkspace({ store, reveal, children }: { store: Store; reveal: Reveal; children: ReactNode }) {
	return <Context value={useWorkspace(store, reveal)}>{children}</Context>;
}
