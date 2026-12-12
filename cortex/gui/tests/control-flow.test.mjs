import assert from "node:assert/strict";
import test from "node:test";
import { buildGraph } from "../ui/controlFlow/analysis.ts";
import { findLoops } from "../ui/controlFlow/loops.ts";

test("late branch targets split earlier straight-line runs, retaining exact visit steps and counts", () => {
	const site = (pc, insn, mnemonic, first, hits, last = first) => ({pc, insn, mnemonic, first, hits, last});
	const graph = buildGraph({
		sites: [site("0x20000000000004", 0xd503201f, "nop", 9, 1),
			site("0x20000000000008", 0xd503201f, "nop", 10, 3, 14),
			site("0x2000000000000c", 0x54ffffe1, "b.ne", 11, 3, 15),
			site("0x20000000000010", 0xd65f03c0, "ret", 16, 1)],
		edges: [[0,1,false,1,10,1,9], [1,2,false,3,30,3,10], [2,1,false,2,20,2,11], [2,3,false,1,10,1,15]]
	});
	assert.deepEqual(graph.blocks.map(b=>[b.first,b.width,b.hits,b.instructions,b.ticks]), [[9,1,1,1,10],[10,2,3,6,60],[16,1,1,1,0]]);
	assert.deepEqual(graph.edges.map(e=>[e.from,e.to,e.kind,e.count]), [[0,1,"next",1],[1,1,"taken",2],[1,2,"fall-through",1]]);
	assert.deepEqual(graph.loops, [{header:1,latches:[1],traversals:2,natural:true}]);
	assert.equal(graph.instructions, 8);
	assert.equal(graph.edges.find(e=>e.kind==="fall-through").step,15);
});

test("nested loops, merged latches, and multi-entry cycles", () => {
	const edge = (from,to,count=1) => ({from,to,count,kind:"jump"});
	const edges = [edge(0,1),edge(1,2,4),edge(2,3,6),edge(3,2,2),edge(3,4,4),
		edge(4,1,2),edge(4,5,2),edge(5,1),edge(5,6)];
	const blocks = [1,4,6,6,4,2,1].map(hits=>({hits}));
	const loops = findLoops(blocks,edges);
	assert.deepEqual(loops.map(l=>[l.header,l.traversals,l.latches,l.natural]),[[1,3,[4,5],true],[2,2,[3],true]]);
	assert.equal(findLoops([1,2,2].map(hits=>({hits})),[edge(0,1),edge(1,2),edge(2,1)])[0].natural,false);
	assert.equal(findLoops([{hits:1},{hits:1}],[edge(1,0)]).length,0);
});

test("unobserved jumps and crossed gaps do not join blocks; calls have an untimed continuation", () => {
	const sites = [0x1000,0x1100,0x1104,0x1108].map((pc,i)=>({
		pc:"0x"+pc.toString(16), insn:i===2?0x94000008:0xd503201f, mnemonic:i===2?"bl":"nop", first:i, last:i, hits:1
	}));
	const result = buildGraph({ sites, edges: [[0,1,false,1,30,1,0],[1,2,true,1,0,0,1],[2,3,true,1,0,0,2]] });
	assert.equal(result.blocks.length,4);
	assert.deepEqual(result.edges,[{from:2,to:3,kind:"resume",count:1,step:2}]);
	assert.equal(result.blocks.reduce((sum,b)=>sum+b.ticks,0),0);
});

test("routing preserves every edge across older page boundaries and offscreen endpoints", async () => {
	const { routeEdges, edgesInRows } = await import("../ui/controlFlow/routes.ts");
	const edges = [[0, 621], [620, 22], [19, 20], [20, 19], [40, 40], [1, 2], [300, 301]]
		.map(([from, to]) => ({ from, to, count: 1, kind: "jump" }));
	const { lanes } = routeEdges(edges);
	assert.deepEqual(new Set(lanes.flat()), new Set(edges));
	for (const [first, end] of [[0, 622], [20, 21], [40, 41], [150, 152], [618, 622], [630, 632]]) {
		const expected = edges.filter(e => Math.min(e.from, e.to) < end && Math.max(e.from, e.to) >= first);
		assert.deepEqual(new Set(lanes.flatMap(lane => edgesInRows(lane, first, end))), new Set(expected));
	}
});
