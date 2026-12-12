import { immediateDominators, reversePostorder } from "./dominators.ts";
import type { Block, Edge, Loop } from "./analysis";

export function findLoops(blocks: Block[], edges: Edge[]): Loop[] {
	const root = blocks.length;
	const succ: number[][] = Array.from({ length: root + 1 }, () => []);
	const pred: number[][] = succ.map(() => []);
	const incoming = new Float64Array(root);
	for (const { from, to, count } of edges) {
		succ[from].push(to);
		pred[to].push(from);
		incoming[to] += count;
	}
	blocks.forEach((b, i) => {
		if (b.hits > incoming[i]) { succ[root].push(i); pred[i].push(root); }
	});

	const retreats = new Map<number, Set<number>>();
	const order = reversePostorder(succ, root, (from, to) => {
		if (!retreats.has(to)) retreats.set(to, new Set());
		retreats.get(to)!.add(from);
	});
	if (!retreats.size) return [];
	const { dom, rank } = immediateDominators(order, pred);
	const loops = new Map<string, Loop>();
	for (const edge of edges) {
		if (!retreats.get(edge.to)?.has(edge.from)) continue;
		let parent = edge.from;
		while (rank[parent] > rank[edge.to]) parent = dom[parent];
		const natural = parent === edge.to;
		const key = edge.to + "/" + natural;
		const loop = loops.get(key) ?? { header: edge.to, latches: [], traversals: 0, natural };
		if (!loop.latches.includes(edge.from)) loop.latches.push(edge.from);
		loop.traversals += edge.count;
		loops.set(key, loop);
	}
	return [...loops.values()].sort((a, b) => b.traversals - a.traversals);
}
