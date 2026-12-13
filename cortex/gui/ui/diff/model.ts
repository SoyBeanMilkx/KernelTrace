import type { Confidence, ThreadSummary } from "../lib/types";

let sequence = Date.now() * 16;
export const nextJob = () => sequence += 2;

export interface Selection { tid?: number; start: string; end: string }
export interface Site { step: number; location: string; instruction: string; function: string; target: string | null }
export interface Pair { left: Site | null; right: Site | null }
export const reasons = {
	path: "First different instruction address",
	instruction: "Different instruction at the same address",
	context: "Different calling context",
	call_target: "Different call target",
	boundary: "Recording or invocation boundary",
	unmapped: "Addresses could not be aligned across recordings",
	left_end: "Left range ended first",
	right_end: "Right range ended first",
	equal: "Recorded paths match",
};
export interface Diff { confidence: Confidence; reason: keyof typeof reasons; matched: number; previous: Pair | null; at: Pair }
interface Counts { calls: number; child_calls: number; self_steps: number; first: number | null }
export interface FunctionDelta { confidence: Confidence; location: string; name: string; left: Counts; right: Counts }

export function selectThread(threads: ThreadSummary[], chosen?: number, preferred?: number) {
	return threads.find(t => t.tid === chosen) ?? threads.find(t => t.tid === preferred) ?? threads[0];
}

export function stepRange(selection: Selection, thread?: ThreadSummary) {
	const start = Number(selection.start), end = selection.end === "" ? null : Number(selection.end);
	if (!thread || !/^\d+$/.test(selection.start) || !Number.isSafeInteger(start) || start >= thread.step_count
		|| (end !== null && (!/^\d+$/.test(selection.end) || !Number.isSafeInteger(end) || end < start || end >= thread.step_count))) return null;
	return { tid: thread.tid, start, end };
}
