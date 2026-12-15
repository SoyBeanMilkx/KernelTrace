import { callDepth, callParent, type CallNode } from "../lib/types";

export const CARD_WIDTH = 232;
export const CARD_HEIGHT = 46;
export const ROW = 60;
export const CARD_TOP = (ROW - CARD_HEIGHT) / 2;
export const TREE_LIMIT = 128;
export const COLUMN_GAP = 46;
export const nodeX = (depth: number) => depth * (CARD_WIDTH + COLUMN_GAP);

export function layoutTree(nodes: CallNode[]) {
	const indices = new Map(nodes.map((node, i) => [node.id, i]));
	const children = nodes.map((): number[] => []);
	nodes.forEach((node, i) => {
		const caller = callParent(node);
		const parent = caller === null ? undefined : indices.get(caller);
		if (parent !== undefined) children[parent].push(i);
	});
	let leaves = 0;
	const points = nodes.map((node, i) => ({
		x: nodeX(callDepth(node)),
		y: children[i].length ? 0 : leaves++ * ROW,
	}));
	const edges: string[] = [];
	for (let i = nodes.length - 1; i >= 0; i--) {
		const group = children[i];
		if (!group.length) continue;
		const first = points[group[0]].y;
		const last = points[group[group.length - 1]].y;
		const p = points[i];
		p.y = (first + last) / 2;
		const start = p.x + CARD_WIDTH;
		const rail = start + COLUMN_GAP / 2;
		const mid = CARD_HEIGHT / 2;
		edges.push(`M${start} ${p.y + mid}H${rail}`);
		if (first !== last) edges.push(`M${rail} ${first + mid}V${last + mid}`);
		for (const child of group) edges.push(`M${rail} ${points[child].y + mid}H${points[child].x}`);
	}
	return { points, edges: edges.join(""), width: Math.max(0, ...points.map(p => p.x)) + CARD_WIDTH,
		height: Math.max(0, leaves - 1) * ROW + CARD_HEIGHT };
}

export function graphHome(width: number, height: number, tree?: { width: number; height: number }) {
	if (!tree) return { x: -Math.max(16, (width - nodeX(2) - CARD_WIDTH) / 2), y: -12, scale: 1 };
	const scale = Math.max(.75, Math.min(1.12, (width - 40) / tree.width, (height - 32) / tree.height));
	return { x: -Math.max(16 / scale, (width / scale - tree.width) / 2),
		y: -Math.max(16 / scale, (height / scale - tree.height) / 2), scale };
}
