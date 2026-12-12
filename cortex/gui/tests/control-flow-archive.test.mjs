import assert from "node:assert/strict";
import test from "node:test";
import { buildGraph } from "../ui/controlFlow/analysis.ts";
import { packGraph, unpackGraph } from "../ui/controlFlow/archive.ts";
import { routeEdges } from "../ui/controlFlow/routes.ts";

test("persisted graphs preserve exact block steps, loop counts, postdominators and routed edge identity", () => {
	const raw = buildGraph({
		sites: [
			{ pc: "0xf000000000000000", insn: 0xd503201f, mnemonic: "nop", first: 100, last: 100, hits: 1 },
			{ pc: "0xf000000000000004", insn: 0x54000001, mnemonic: "b.ne", first: 101, last: 109, hits: 9 },
			{ pc: "0xf000000000000008", insn: 0xd65f03c0, mnemonic: "ret", first: 110, last: 110, hits: 1 }
		],
		edges: [[0, 1, false, 1, 7, 1, 100], [1, 1, false, 8, 80, 8, 101], [1, 2, false, 1, 4, 1, 109]],
	});
	const graph = { ...raw, layout: routeEdges(raw.edges) };
	const text = packGraph(graph);
	const restored = unpackGraph(text);
	assert.deepEqual(restored, graph);
	for (const lane of restored.layout.lanes) for (const edge of lane) assert.ok(restored.edges.includes(edge));
	assert.deepEqual(unpackGraph(packGraph(restored)), graph);
	for (const corrupt of [
		g => { g.layout.lanes = [[999]]; }, g => { g.control.postdom = [0]; },
		g => { g.blocks[0].pc = "invalid"; }, g => { g.edges[0].to = -1; },
	]) {
		const data = JSON.parse(text); corrupt(data);
		assert.equal(unpackGraph(JSON.stringify(data)), null);
	}
	assert.equal(unpackGraph("broken"), null);
});
