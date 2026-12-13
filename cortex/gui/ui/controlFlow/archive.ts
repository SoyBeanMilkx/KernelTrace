import type { Edge, Graph } from "./analysis";
import type { RoutedGraph } from "./routes";

export const graphVersion = 2;

type StoredGraph = Omit<Graph, "control"> & {
	control: { postdom: number[]; arms: Graph["control"]["arms"] };
	layout: { width: number; lanes: number[][] };
};

export function packGraph(graph: RoutedGraph) {
	const ids = new Map(graph.edges.map((edge, i) => [edge, i]));
	return JSON.stringify({
		...graph,
		control: { ...graph.control, postdom: Array.from(graph.control.postdom) },
		layout: { width: graph.layout.width, lanes: graph.layout.lanes.map(lane => lane.map(edge => ids.get(edge))) },
	});
}

const count = (n: number) => Number.isInteger(n) && n >= 0;
const index = (n: number, length: number) => count(n) && n < length;
const address = (s: string) => typeof s === "string" && /^0x[0-9a-f]{1,16}$/i.test(s);

export function unpackGraph(text: string): RoutedGraph | null {
	try {
		const { blocks, edges, loops, control, layout, instructions }: StoredGraph = JSON.parse(text);
		const n = blocks.length;
		if (!count(instructions) || !blocks.every(b => address(b.pc) && address(b.end) && typeof b.tail === "string" &&
			[b.first, b.last, b.width, b.insn, b.hits, b.instructions, b.ticks, b.timed].every(count)) ||
			!edges.every(e => index(e.from, n) && index(e.to, n) && typeof e.kind === "string" && count(e.step) && count(e.count)) ||
			!loops.every(l => index(l.header, n) && l.latches.every(i => index(i, n)) && count(l.traversals) && typeof l.natural === "boolean") ||
			control.postdom.length !== n + 1 || !control.postdom.every(p => p === -1 || index(p, n + 1)) ||
			!control.arms.every(a => index(a.edge, edges.length) && count(a.count)) || !count(layout.width)) return null;

		const lanes: Edge[][] = [], seen = new Uint8Array(edges.length);
		let routed = 0;
		for (const ids of layout.lanes) {
			const lane: Edge[] = [];
			let end = -1;
			for (const i of ids) {
				if (!index(i, edges.length) || seen[i]) return null;
				const e = edges[i];
				if (Math.min(e.from, e.to) <= end) return null;
				end = Math.max(e.from, e.to);
				seen[i] = 1;
				lane.push(e);
				routed++;
			}
			lanes.push(lane);
		}
		if (routed !== edges.length) return null;
		return { blocks, edges, loops, instructions, control: { arms: control.arms, postdom: Int32Array.from(control.postdom) },
			layout: { lanes, width: layout.width } };
	} catch {
		return null;
	}
}
