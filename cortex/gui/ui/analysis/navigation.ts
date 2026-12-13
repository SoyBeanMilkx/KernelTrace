import { REC_FLAG_GAP, type CallNode, type TraceStep } from "../lib/types";

export type Motion = "over" | "reverse" | "out" | "caller";
interface Reader {
	row: (step: number) => Promise<TraceStep | undefined>;
	frame: (id: number) => Promise<CallNode | undefined>;
	callee: (row: TraceStep) => Promise<CallNode | null | undefined>;
}

export async function callDestination(current: TraceStep, mode: Motion, reader: Reader): Promise<number | null> {
	function sameInvocation(row?: TraceStep): row is TraceStep {
		return !!row && row.tid === current.tid && row.invocation_id === current.invocation_id;
	}
	async function resume(frame: CallNode) {
		if (frame.parent_id === null) {
			const last = await reader.row(frame.end_step);
			if (!sameInvocation(last) || last.call_id !== frame.id || last.step <= current.step) return null;
			return /^ret\b|^retaa\b|^retab\b/.test(last.mnemonic) || (last.flags & 32) ? last.step : null;
		}
		const [site, next] = await Promise.all([reader.row(frame.start_step), reader.row(frame.end_step + 1)]);
		if (!sameInvocation(site) || !sameInvocation(next) || next.call_id !== frame.parent_id) return null;
		return BigInt(next.pc) === BigInt.asUintN(64, BigInt(site.pc) + 4n) ? next.step : null;
	}
	if (mode === "out" || mode === "caller") {
		const frame = await reader.frame(current.call_id);
		if (!frame) return null;
		if (mode === "out") return resume(frame);
		return frame.parent_id !== null && frame.start_step < current.step ? frame.start_step : null;
	}
	if (mode === "over" && current.call_target) {
		const child = await reader.callee(current);
		if (child?.start_step === current.step && child.parent_id === current.call_id) return resume(child);
	}
	const step = current.step + (mode === "reverse" ? -1 : 1);
	const other = step >= 0 ? await reader.row(step) : undefined;
	if (!sameInvocation(other) || (mode === "reverse" ? current : other).flags & REC_FLAG_GAP) return null;
	if (mode === "reverse" && other.depth > current.depth) {
		let frame = await reader.frame(other.call_id);
		while (frame && frame.parent_id !== null && frame.depth > current.depth) {
			if (frame.parent_id === current.call_id) return await resume(frame) === current.step ? frame.start_step : null;
			frame = await reader.frame(frame.parent_id);
		}
		return null;
	}
	return other.step;
}
