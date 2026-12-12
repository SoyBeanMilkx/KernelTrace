import type { Block, Edge } from "./analysis";
import { immediateDominators, reversePostorder } from "./dominators.ts";

export interface Arm { edge: number; count: number }
export interface ControlDependencies { postdom: Int32Array; arms: Arm[] }

export function controlDependencies(blocks: Block[], edges: Edge[]): ControlDependencies {
	const exit = blocks.length;
	const next: number[][] = Array.from({ length: exit + 1 }, () => []);
	const prev: number[][] = next.map(() => []);
	const observed = new Float64Array(exit);
	for (const e of edges) {
		next[e.from].push(e.to);
		prev[e.to].push(e.from);
		observed[e.from] += e.count;
	}
	const outcomes = new Uint8Array(exit);
	const firstTarget = new Map<number, string>();
	for (const e of edges) {
		if (e.kind === "taken") outcomes[e.from] |= 1;
		if (e.kind === "fall-through") outcomes[e.from] |= 2;
		if (e.kind !== "indirect") continue;
		const pc = blocks[e.to].pc;
		if (!firstTarget.has(e.from)) firstTarget.set(e.from, pc);
		else if (firstTarget.get(e.from) !== pc) outcomes[e.from] = 3;
	}
	for (let i = 0; i < exit; i++) {
		if (!next[i].length || blocks[i].hits > observed[i]) {
			next[i].push(exit);
			prev[exit].push(i);
		}
	}
	const order = reversePostorder(prev, exit);
	const { dom: postdom } = immediateDominators(order, next);
	const open = new Uint8Array(exit + 1);
	const pending: number[] = [];
	for (let i = 0; i < exit; i++) {
		if (postdom[i] < 0) { open[i] = 1; pending.push(i); }
	}
	while (pending.length) {
		for (const id of prev[pending.pop()!]) if (!open[id]) { open[id] = 1; pending.push(id); }
	}
	const depth = new Uint32Array(exit + 1);
	for (const id of order.slice(1)) depth[id] = depth[postdom[id]] + 1;
	const arms: Arm[] = [];
	edges.forEach((edge, i) => {
		if (outcomes[edge.from] !== 3 || open[edge.from]) return;
		const count = depth[edge.to] - depth[postdom[edge.from]];
		if (count > 0) arms.push({ edge: i, count });
	});
	return { postdom, arms };
}

export function dependentBlocks(control: ControlDependencies, edge: Edge) {
	const blocks: number[] = [];
	if (control.postdom[edge.from] < 0 || control.postdom[edge.to] < 0) return blocks;
	for (let id = edge.to; id !== control.postdom[edge.from] && id >= 0; id = control.postdom[id]) {
		if (blocks.length >= control.postdom.length || id === control.postdom[id]) return [];
		blocks.push(id);
	}
	return blocks;
}

export function predicateRegister(word: number) {
	const op = word >>> 0;
	if ((op >>> 24) === 0x54) return { register: 32, width: 8 };
	if (((op & 0xfffffc1f) >>> 0) === 0xd61f0000) {
		const register = (op >>> 5) & 31;
		if (register !== 31) return { register, width: 8 };
	}
	if ((op & 0x7e000000) === 0x34000000 || (op & 0x7e000000) === 0x36000000) {
		const register = op & 31;
		if (register !== 31) return { register, width: op >>> 31 ? 8 : 4 };
	}
	return undefined;
}
