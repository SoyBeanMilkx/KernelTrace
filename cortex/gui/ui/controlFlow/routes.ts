import type { Edge, Graph } from "./analysis";

export type RoutedGraph = Graph & { layout: ReturnType<typeof routeEdges> };

export const BLOCK_ROW = 72;
export const railX = (lane: number) => 244 + lane * 88;

const top = (edge: Edge) => Math.min(edge.from, edge.to);
const bottom = (edge: Edge) => Math.max(edge.from, edge.to);

export function routeEdges(edges: Edge[]) {
	const starts = edges.map((_, i) => i).sort((a, b) => top(edges[a]) - top(edges[b]) || bottom(edges[a]) - bottom(edges[b]));
	const ends = starts.slice().sort((a, b) => bottom(edges[a]) - bottom(edges[b]));
	const assigned = new Uint32Array(edges.length);
	const lanes: Edge[][] = [];
	const free: number[] = [];
	let released = 0, width = 218;
	for (const id of starts) {
		const edge = edges[id];
		while (released < ends.length && bottom(edges[ends[released]]) < top(edge)) {
			free.push(assigned[ends[released++]]);
		}
		const lane = free.pop() ?? lanes.length;
		(lanes[lane] ??= []).push(edge);
		assigned[id] = lane;
		width = Math.max(width, railX(lane) + 12 + (edge.kind.length + 2 + edge.count.toLocaleString().length) * 7);
	}
	return { lanes, width };
}

export function edgesInRows(lane: Edge[], first: number, end: number) {
	let low = 0, high = lane.length;
	while (low < high) {
		const mid = Math.floor((low + high) / 2);
		if (bottom(lane[mid]) < first) low = mid + 1;
		else high = mid;
	}
	let stop = low;
	while (stop < lane.length && top(lane[stop]) < end) stop++;
	return lane.slice(low, stop);
}
