import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { getKtrCalls } from "../lib/client";
import type { CallNode } from "../lib/types";
import type { useTraceStore } from "../state/trace";
import type { Start } from "../taint/useTaintScan";
import { ConditionSearch, type RangeSeed } from "./ConditionSearch";
import { NotebookWorkspace } from "./Notebook";

interface SearchSession {
	key: number;
	tid: number;
	call: CallNode | null;
	seed?: RangeSeed;
	visible: boolean;
}
const Search = createContext<((seed?: RangeSeed) => void) | null>(null);
export const useConditionSearch = () => useContext(Search);

export function AnalysisWorkspace({ store, jump, taint, children }: {
	store: ReturnType<typeof useTraceStore>;
	jump: (tid: number, step: number) => void;
	taint: (start: Start) => void;
	children: ReactNode;
}) {
	const [search, setSearch] = useState<SearchSession>();
	const { workspace } = store;
	const file = workspace?.file;
	const tid = store.calls.activeTid;
	const request = useRef(0);
	useEffect(() => () => { request.current++; }, [file?.id, tid]);
	async function open(seed?: RangeSeed) {
		if (!file || tid === null) return;
		const token = ++request.current;
		const pinned = store.calls.selectedCall;
		if (!seed && search?.tid === tid && (!pinned || pinned.id === search.call?.id)) {
			setSearch({ ...search, visible: true });
			return;
		}
		const row = store.instruction.currentRow;
		try {
			const call = pinned ?? (row?.tid === tid ? (await getKtrCalls(file.id, tid, row.call_id, 1))[0] : null);
			if (request.current === token) setSearch({ key: token, tid, call: call ?? null, seed, visible: true });
		} catch (error) {
			if (request.current === token) store.setStatusMessage(String(error));
		}
	}
	const close = () => setSearch(s => s && { ...s, visible: false });
	return <NotebookWorkspace store={store} jump={jump}>
		<Search.Provider value={file && store.workspaceReady && tid !== null ? open : null}>
			{children}
			{workspace && search && <ConditionSearch key={search.key} workspace={workspace} initialTid={search.tid}
				call={search.call} seed={search.seed} visible={search.visible} close={close}
				jump={(t, step) => { close(); jump(t, step); }} taint={start => { close(); taint(start); }}/>}
		</Search.Provider>
	</NotebookWorkspace>;
}
