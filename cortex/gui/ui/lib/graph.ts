import { CallGraph, CallNode } from "./types";

export interface PositionedNode {
	node: CallNode;
	x: number;
	y: number;
	w: number;
	h: number;
}

const NODE_W = 204;
const NODE_H = 54;
const GAP_X = 28;
const GAP_Y = 52;

export function layoutCallGraph(graph: CallGraph): PositionedNode[] {
	const byDepth = new Map<number, CallNode[]>();
	for (const node of graph.nodes) {
		const row = byDepth.get(node.depth) ?? [];
		row.push(node);
		byDepth.set(node.depth, row);
	}

	const depths = [...byDepth.keys()].sort((a, b) => a - b);
	let maxRowWidth = NODE_W;
	for (const d of depths) {
		const count = byDepth.get(d)?.length ?? 0;
		maxRowWidth = Math.max(maxRowWidth, count * NODE_W + Math.max(0, count - 1) * GAP_X);
	}

	const positioned: PositionedNode[] = [];
	for (const d of depths) {
		const list = byDepth.get(d) ?? [];
		const rowW = list.length * NODE_W + Math.max(0, list.length - 1) * GAP_X;
		const startX = Math.round((maxRowWidth - rowW) / 2 + 36);
		const y = 28 + d * (NODE_H + GAP_Y);
		list.forEach((node, idx) => {
			positioned.push({
				node,
				x: startX + idx * (NODE_W + GAP_X),
				y,
				w: NODE_W,
				h: NODE_H,
			});
		});
	}
	return positioned;
}
