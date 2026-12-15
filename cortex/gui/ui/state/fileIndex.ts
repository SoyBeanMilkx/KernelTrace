import { useCallback, useEffect, useRef, useState } from "react";
import { getKtrStatus, filterKtrSteps, cancelFilter } from "../lib/client";
import { FilterKind, IndexStatus } from "../lib/types";

export function useIndexStatus(id: number | undefined, report: (message: string) => void) {
	const [result, setResult] = useState<{ id: number; status: IndexStatus }>();
	useEffect(() => {
		if (id === undefined) {
			return;
		}
		let active = true;
		let timer: ReturnType<typeof setTimeout>;
		async function poll(workspaceId: number) {
			try {
				const status = await getKtrStatus(workspaceId);
				if (active) {
					setResult({ id: workspaceId, status });
					if (!status.done) {
						timer = setTimeout(() => void poll(workspaceId), 750);
					}
				}
			} catch (error) {
				if (active) {
					setResult({ id: workspaceId, status: { threads: [], clocks: {}, phase: "parsing", indexed_bytes: 0, done: true, error: String(error) } });
					report(String(error));
				}
			}
		}
		void poll(id);
		return () => {
			active = false;
			clearTimeout(timer);
		};
	}, [id, report]);
	return result?.id === id ? result?.status : undefined;
}

let nextQuery = Date.now() * 8;

export interface SearchProgress {
	scanned: number;
	total: number;
}

export function useTraceFilter(id: number | undefined, tid: number | null, kind: FilterKind, input: string, start: number, end: number, call: number | null) {
	const text = input.trim();
	const key = id !== undefined && tid !== null && (kind !== "all" || text || call !== null) ? JSON.stringify([id, tid, kind, text, start, end, call]) : "";
	const completed = useRef("");
	const [outcome, setOutcome] = useState<{ key: string; result: { token: number; count: number; progress?: SearchProgress } } | { key: string; error: string }>();
	const [attempt, setAttempt] = useState(0);
	const retry = useCallback(() => setAttempt(n => n + 1), []);
	useEffect(() => {
		if (!key || id === undefined || tid === null || key === completed.current) return;
		completed.current = "";
		setOutcome(undefined);
		const token = nextQuery++;
		let active = true;
		let running = false;
		const timer = setTimeout(() => {
			running = true;
			const update = (scanned: number, total: number, count: number) => {
				if (active && running) setOutcome({ key, result: { token, count, progress: { scanned, total } } });
			};
			void filterKtrSteps(id, tid, token, kind, text, start, end, call, update).then((count) => {
				running = false;
				if (!active) return;
				completed.current = key;
				setOutcome({ key, result: { token, count } });
			}, err => {
				running = false;
				if (active) setOutcome({ key, error: String(err) || "Search failed" });
			});
		}, 180);
		return () => {
			active = false;
			clearTimeout(timer);
			if (running) void cancelFilter(token).catch(() => {});
		};
	}, [key, id, tid, kind, text, start, end, call, attempt]);
	const current = outcome?.key === key ? outcome : undefined;
	const result = current && "result" in current ? current.result : undefined;
	return {
		filtered: !!key,
		searching: Boolean(key && (!current || result?.progress)),
		progress: result?.progress,
		count: key ? result?.count ?? 0 : Math.max(0, end - start),
		token: result?.token,
		error: current && "error" in current ? current.error : undefined,
		retry,
	};
}
