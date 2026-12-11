import { useEffect, useRef, useState } from "react";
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
					setResult({ id: workspaceId, status: { threads: [], phase: "parsing", indexed_bytes: 0, done: true, error: String(error) } });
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

let nextQuery = 1;

export function useTraceFilter(id: number | undefined, tid: number | null, kind: FilterKind, text: string, start: number, end: number, report: (s: string) => void) {
	const key = id !== undefined && tid !== null && (kind !== "all" || text.trim()) ? JSON.stringify([id, tid, kind, text, start, end]) : "";
	const completed = useRef("");
	const [result, setResult] = useState<{ key: string; token: number; count: number }>();
	useEffect(() => {
		if (!key || id === undefined || tid === null || key === completed.current) return;
		completed.current = "";
		setResult(undefined);
		const token = nextQuery++;
		let active = true;
		const timer = setTimeout(() => {
			void filterKtrSteps(id, tid, token, kind, text, start, end).then((count) => {
				if (active) { completed.current = key; setResult({ key, token, count }); }
			}, (err) => { if (active) report(String(err)); });
		}, 180);
		return () => {
			active = false;
			clearTimeout(timer);
			if (completed.current !== key) void cancelFilter(token).catch(() => {});
		};
	}, [key, id, tid, kind, text, start, end, report]);
	return { searching: Boolean(key && result?.key !== key), result: key && result?.key === key ? result : undefined };
}
