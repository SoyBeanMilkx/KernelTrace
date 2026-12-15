import { invoke } from "../lib/invoke";
import { useEffect, useRef, useState } from "react";

export type Seed = { kind: "register"; register: number; width: number } | { kind: "memory"; address: string; length: number };
export interface Start { tid: number; step: number; seed: Seed; forward: boolean; after: boolean }
export interface TaintNode {
	step: number; pc: string; instruction: string; function: string; call_id: number; group_step: number;
	edges: { from: string; to: string; relation?: string; via: (number | null)[] }[];
}
export interface Stop {
	step: number | null; reason: string; code: string; complete: boolean; missing_evidence: string | null;
}
export interface Counts { nodes: number; edges: number; groups: number; min_step: number | null; max_step: number | null }
interface Batch { nodes: TaintNode[]; scanned: number; stop: Stop | null; summary: Counts }
interface Runner { job: Promise<number>; live: boolean; busy: boolean; paused: boolean; released: boolean }

export function useTaintScan(id: number, request: Start) {
	const [pages, setPages] = useState<TaintNode[][]>([]);
	const [scanned, setScanned] = useState(0);
	const [summary, setSummary] = useState<Counts>({ nodes: 0, edges: 0, groups: 0, min_step: null, max_step: null });
	const [busy, setBusy] = useState(true);
	const [stop, setStop] = useState<Stop | null>(null);
	const [error, setError] = useState("");
	const [page, setPage] = useState(0);
	const current = useRef<Runner | null>(null);

	function release(run: Runner) {
		if (run.released) return;
		run.released = true;
		void run.job.then(job => invoke("close_taint", { id, job })).catch(() => {});
	}

	async function load(run: Runner) {
		if (run.busy || !run.live) return;
		run.busy = true;
		run.paused = false;
		setBusy(true);
		try {
			const job = await run.job;
			while (run.live && !run.paused) {
				const batch = await invoke<Batch>("advance_taint", { id, job });
				if (!run.live) return;
				setScanned(n => n + batch.scanned);
				setSummary(batch.summary);
				if (batch.stop) { setStop(batch.stop); release(run); }
				if (batch.nodes.length) {
					setPages(previous => [...previous, batch.nodes]);
					if (!run.paused) setPage(pages.length);
				}
				if (batch.nodes.length || batch.stop) break;
			}
		} catch (e) {
			if (run.live) setError(String(e));
			release(run);
		} finally {
			run.busy = false;
			if (run.live) setBusy(false);
		}
	}
	useEffect(() => {
		const run: Runner = { job: invoke<number>("start_taint", { id, request }), live: true, busy: false, paused: false, released: false };
		current.current = run;
		void load(run);
		return () => {
			run.live = false;
			current.current = null;
			release(run);
		};
	}, [id, request]);

	return { pages, page, setPage, scanned, summary, busy, stop, error,
		pause: () => { if (current.current) current.current.paused = true; },
		more: () => { if (current.current && !error && !stop) void load(current.current); },
	};
}
