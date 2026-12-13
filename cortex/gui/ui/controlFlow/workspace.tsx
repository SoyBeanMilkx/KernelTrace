import { useCallPanels } from "../state/panelContexts";
import { invoke } from "@tauri-apps/api/core";
import { createContext, useContext, useEffect, useMemo, type ReactNode } from "react";
import type { LoadedWorkspace, TraceStep } from "../lib/types";
import { graphVersion } from "./archive";
import type { Observations } from "./analysis";
import { ControlFlowCache } from "./cache";
import { demoObservations } from "./demo";
import type { RoutedGraph } from "./routes";

let generation = Date.now() * 16;
const Context = createContext<ControlFlowCache | null>(null);

async function readObservations(id: number, tid: number, callId: number, includeChildren: boolean, slot: number, signal: AbortSignal) {
	const token = generation += 2;
	const cancel = () => { void invoke("cancel_control_flow", { slot, token }).catch(() => {}); };
	signal.addEventListener("abort", cancel, { once: true });
	try {
		return await invoke<Observations>("get_control_flow", { id, tid, callId, includeChildren, slot, token });
	} finally {
		signal.removeEventListener("abort", cancel);
	}
}

interface WorkerResult { graph: RoutedGraph | null; saved?: string }

async function runWorker(input: { saved: string } | { observations: Observations; persist: boolean }, signal: AbortSignal) {
	signal.throwIfAborted();
	const worker = new Worker(new URL("./graph.worker.ts", import.meta.url), { type: "module" });
	let cancel: (() => void) | undefined;
	try {
		return await new Promise<WorkerResult>((resolve, reject) => {
			cancel = () => reject(signal.reason);
			signal.addEventListener("abort", cancel, { once: true });
			worker.onmessage = (e: MessageEvent<WorkerResult>) => resolve(e.data);
			worker.onerror = e => reject(new Error(e.message));
			worker.onmessageerror = () => reject(new Error("Could not read the control flow graph"));
			worker.postMessage(input);
		});
	} finally {
		worker.terminate();
		if (cancel) signal.removeEventListener("abort", cancel);
	}
}

async function analyze(file: number | undefined, rows: TraceStep[], includeChildren: boolean, tid: number, call: number, slot: number, signal: AbortSignal,
	report: (message: string) => void) {
	const key = { id: file, tid, callId: call, version: graphVersion + Number(includeChildren) };
	if (file !== undefined) {
		const saved = await invoke<string | null>("get_saved_control_flow", key).catch(() => null);
		if (saved) {
			const restored = await runWorker({ saved }, signal);
			if (restored.graph) return restored.graph;
		}
	}
	signal.throwIfAborted();
	const observations = file === undefined ? demoObservations(rows, call, includeChildren) : await readObservations(file, tid, call, includeChildren, slot, signal);
	const { graph, saved } = await runWorker({ observations, persist: file !== undefined }, signal);
	if (!graph) throw new Error("Could not build the control flow graph");
	if (saved) {
		try { await invoke("store_control_flow", { ...key, graph: saved }); }
		catch (e) { if (!signal.aborted) report("Control Flow could not be saved · " + String(e)); }
	}
	return graph;
}

export function ControlFlowWorkspace({ workspace, report, children }: { workspace: LoadedWorkspace; report: (message: string) => void; children: ReactNode }) {
	const { includeChildren } = useCallPanels();
	const file = workspace.file?.id, rows = workspace.stepsByTid;
	const cache = useMemo(() => new ControlFlowCache((tid, call, slot, signal) =>
		analyze(file, rows[tid] ?? [], includeChildren, tid, call, slot, signal, report)), [file, rows, includeChildren, report]);
	useEffect(() => () => cache.clear(), [cache]);
	return <Context value={cache}>{children}</Context>;
}

export function useControlFlowCache() {
	const cache = useContext(Context);
	if (!cache) throw new Error("Control Flow requires an open workspace");
	return cache;
}
