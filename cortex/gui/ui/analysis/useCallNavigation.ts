import { useEffect, useRef } from "react";
import { getCallAtStep, getKtrCalls, getKtrSteps } from "../lib/client";
import type { useTraceStore } from "../state/trace";
import { callDestination, type Motion } from "./navigation";

export function useCallNavigation(store: ReturnType<typeof useTraceStore>) {
	const { workspace, instruction: { currentRow: row }, traceView: { stepCount, jumpToStep }, setStatusMessage } = store;
	const request = useRef(0);
	useEffect(() => () => { request.current++; }, [workspace, row]);
	if (!workspace || !row) return undefined;
	return async (mode: Motion) => {
		const token = ++request.current;
		const file = workspace.file, tid = row.tid, nodes = workspace.callGraphsByTid[tid]?.nodes;
		try {
			const step = await callDestination(row, mode, {
				row: async s => s < 0 || s >= stepCount ? undefined : file ? (await getKtrSteps(file.id, tid, s, 1))[0] : workspace.stepsByTid[tid]?.[s],
				frame: async id => file ? (await getKtrCalls(file.id, tid, id, 1))[0] : nodes?.find(n => n.id === id),
				callee: async r => file ? getCallAtStep(file.id, tid, r.step, r.call_id) : nodes?.find(n => n.parent_id === r.call_id && n.start_step === r.step),
			});
			if (token !== request.current) return;
			if (step !== null) jumpToStep(step);
			else setStatusMessage("No recorded destination for this call step.");
		} catch (e) { if (token === request.current) setStatusMessage(String(e)); }
	};
}
