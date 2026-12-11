import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { getKtrSteps } from "../lib/client";
import type { TraceStep } from "../lib/types";

interface Detail {
	fileId: number;
	tid: number;
	step: number;
	row: TraceStep | null;
}

export function useSelectedInstruction(fileId: number | undefined, tid: number | null, step: number,
	ready: boolean, demoSteps: TraceStep[], report: (message: string) => void) {
	const [detail, setDetail] = useState<Detail | null>(null);
	const request = useRef<object | null>(null);
	const scoped = detail && detail.fileId === fileId && detail.tid === tid ? detail : null;
	const settled = scoped?.step === step || scoped?.row?.step === step;
	const acceptRow = useCallback((row: TraceStep) => {
		if (fileId === undefined || tid !== row.tid) return;
		request.current = null;
		setDetail({ fileId, tid, step: row.step, row });
	}, [fileId, tid]);

	useLayoutEffect(() => {
		if (!ready || fileId === undefined || tid === null || settled) return;
		const target = { fileId, tid, step };
		request.current = target;
		function finish(row: TraceStep | null, error?: string) {
			if (request.current !== target) return;
			if (error) report(error);
			setDetail(previous => ({
				...target,
				row: row ?? (previous?.fileId === target.fileId && previous.tid === target.tid ? previous.row : null),
			}));
		}
		void getKtrSteps(fileId, tid, step, 1).then(([row]) => finish(row ?? null),
			error => finish(null, String(error)));
		return () => { request.current = null; };
	}, [fileId, tid, step, ready, settled, report]);

	const row = fileId === undefined ? demoSteps.find(row => row.step === step) ?? null : scoped?.row ?? null;
	return { row, acceptRow, pending: fileId !== undefined && tid !== null && !settled };
}
