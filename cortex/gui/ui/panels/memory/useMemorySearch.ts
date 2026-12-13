import { invoke } from "@tauri-apps/api/core";
import { useEffect, useMemo, useRef, useState } from "react";
import { memoryPattern, searchMemory, type MemorySnapshot } from "../../lib/memory";
import type { MemorySearchHit, MemorySearchMode, TraceStep } from "../../lib/types";
import { useSessionPanel } from "../../state/panelContexts";

interface Result {
	hits: { address: string; last_step: number | null }[];
	next: string | null;
}

export function useMemorySearch(snapshot: MemorySnapshot, image: boolean, row: TraceStep | null, mode: MemorySearchMode, query: string) {
	const { workspace, soRevision, setStatusMessage } = useSessionPanel();
	const id = workspace.file?.id;
	const tid = image ? null : row?.tid;
	const step = image ? 0 : row?.step;
	const [all, setAll] = useState(false);
	const [pages, setPages] = useState<{ hits: MemorySearchHit[]; next: string | null }[]>([]);
	const [page, setPage] = useState(0);
	const [busy, setBusy] = useState(false);
	const serial = useRef(0);
	const local = useMemo(() => all ? [] : searchMemory(snapshot, mode, query), [all, snapshot, mode, query]);
	const pattern = useMemo(() => mode === "addr" ? null : memoryPattern(mode, query), [mode, query]);
	const canScan = id !== undefined && tid !== undefined && !!pattern?.length;
	function stop() { serial.current++; setBusy(false); }
	useEffect(() => {
		stop(); setAll(false); setPages([]); setPage(0);
		return () => { serial.current++; };
	}, [id, tid, step, soRevision, pattern]);
	useEffect(() => { if (!all) setPage(0); }, [local, all]);

	async function scan(cursor: string) {
		if (!canScan || !pattern) return;
		const token = ++serial.current;
		setBusy(true);
		try {
			while (token === serial.current) {
				const result: Result = await invoke("find_memory", { id, tid, step, cursor, pattern });
				if (token !== serial.current) return;
				if (result.hits.length || !result.next) {
					const hits = result.hits.map(h => ({
						addr: BigInt(h.address), length: pattern.length, lastStep: h.last_step, preview: h.address,
					}));
					setPages(prev => [...prev, { hits, next: result.next }]);
					setPage(pages.length);
					break;
				}
				cursor = result.next;
			}
		} catch (e) {
			if (token === serial.current) {
				setAll(false);
				setStatusMessage(String(e));
			}
		} finally {
			if (token === serial.current) setBusy(false);
		}
	}

	const current = pages[page];
	return {
		all, canScan, busy, page,
		hits: all ? current?.hits ?? [] : local.slice(page * 64, (page + 1) * 64),
		total: all ? null : local.length,
		hasNext: all ? !!current?.next : (page + 1) * 64 < local.length,
		previous: () => setPage(page - 1),
		next: () => all && !pages[page + 1] && current?.next ? void scan(current.next) : setPage(page + 1),
		toggle: () => {
			stop(); setAll(!all); setPage(0);
			if (!all && !pages.length) void scan("0");
		},
	};
}
