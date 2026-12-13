import { REC_FLAG_ATOMIC_SKIP, REC_FLAG_CALL_RETURN, REC_FLAG_EXT_RETURN, REC_FLAG_FUNC_RETURN, REC_FLAG_LOOP_BREAK, type TraceStep } from "../lib/types";
import type { Observations } from "./analysis";

export function demoObservations(rows: TraceStep[], call: number, includeChildren: boolean): Observations {
	const sites: Observations["sites"] = [], edges: Observations["edges"] = [];
	const ids = new Map<string, number>(), pairs = new Map<string, number>();
	let previous = -1, last = -1, time = 0n;
	const first = rows.findIndex(row => row.call_id === call);
	if (first < 0) return { sites, edges };
	let end = rows.length;
	while (end > first && rows[end - 1].call_id !== call) end--;
	for (const row of rows.slice(first, end)) {
		if (!includeChildren && row.call_id !== call) continue;
		if (row.flags & (REC_FLAG_LOOP_BREAK | REC_FLAG_FUNC_RETURN)) { previous = -1; continue; }
		const key = row.pc + "/" + row.insn;
		let id = ids.get(key);
		if (id === undefined) {
			id = sites.length;
			ids.set(key, id);
			sites.push({ pc: row.pc, insn: row.insn, mnemonic: row.mnemonic, first: row.step, last: row.step, hits: 0 });
		}
		sites[id].hits++;
		sites[id].last = row.step;
		if (previous >= 0 && !(row.flags & REC_FLAG_ATOMIC_SKIP)) {
			const resumed = row.step !== last + 1 || Boolean(row.flags & (REC_FLAG_EXT_RETURN | REC_FLAG_CALL_RETURN));
			const pair = previous + "/" + id + "/" + resumed;
			const index = pairs.get(pair);
			const edge = index === undefined ? edges.length : index;
			if (index === undefined) { pairs.set(pair, edge); edges.push([previous, id, resumed, 0, 0, 0, last]); }
			edges[edge][3]++;
			const delta = BigInt(row.timestamp) - time;
			if (!resumed && delta >= 0n) { edges[edge][4] += Number(delta); edges[edge][5]++; }
		}
		previous = id;
		last = row.step;
		time = BigInt(row.timestamp);
	}
	return { sites, edges };
}
