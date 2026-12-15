import { useNotebook } from "../analysis/Notebook";
import { useEffect, useMemo, useState } from "react";
import { getFoldedCallPosition, getKtrCalls, searchKtrCalls } from "../lib/client";
import type { CallLocation, CallNode, CallSort } from "../lib/types";
import type { RowSource } from "../workbench/ContinuousList";

export function useCallRows(expanded: RowSource<CallNode>, fileId: number, tid: number | null,
	folded: boolean, focus: CallNode | null, query = "", sort: CallSort = "call", range?: [number, number]) {
	const {aliasKey} = useNotebook();
	const indexed = !!range || sort !== "call" || query.length > 0;
	const projected = folded || indexed;
	const focusId = focus?.id;
	const view = useMemo(() => ({ expanded, fileId, tid, folded, query, sort, aliasKey, range }), [expanded, fileId, tid, folded, query, sort, aliasKey, range]);
	const [result, setResult] = useState<{ view: typeof view; focusId?: number; count: number; location: CallLocation | null; error?: string }>();
	useEffect(() => {
		const { fileId, tid, expanded, query } = view;
		if (!projected || tid === null || !expanded.count) return;
		let active = true;
		const load = () => {
			const info = indexed ? searchKtrCalls(fileId, tid, query, view.folded, 0, 0, focusId, view.sort, view.range) : getFoldedCallPosition(fileId, tid, focusId);
			void info.then(({ count, location }) => {
				if (active) setResult({ view, focusId, count, location });
			}, err => {
				if (active) setResult({ view, focusId, count: 0, location: null, error: String(err) });
			});
		};
		const timer = query ? setTimeout(load, 140) : undefined;
		if (!query) load();
		return () => { active = false; clearTimeout(timer); };
	}, [view, projected, indexed, focusId]);
	const info = result?.view === view ? result : undefined;
	const count = info?.count ?? 0;
	const source = useMemo<RowSource<CallNode>>(() => projected ? {
		count,
		load: (start, n, stride = 1) => {
			if (tid === null) return Promise.resolve([]);
			if (indexed) return searchKtrCalls(fileId, tid, query, folded, start, n, undefined, sort, range, stride).then(page => page.rows);
			return getKtrCalls(fileId, tid, start, n, stride, true);
		},
	} : expanded, [projected, expanded, count, fileId, tid, folded, query, indexed, sort, aliasKey, range]);
	let location: CallLocation | null = null;
	if (focus) {
		if (!projected) {
			location = { ordinal: focus.id, id: focus.id, depth: focus.depth };
		} else {
			location = info?.focusId === focus.id ? info.location : null;
		}
	}
	return { source, location, pending: projected && expanded.count > 0 && !info, error: info?.error };
}
