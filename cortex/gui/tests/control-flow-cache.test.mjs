import assert from "node:assert/strict";
import test from "node:test";
import { ControlFlowCache } from "../ui/controlFlow/cache.ts";
import { buildGraph } from "../ui/controlFlow/analysis.ts";
import { routeEdges } from "../ui/controlFlow/routes.ts";

function graph(pc = "0x1000", step = 0) {
	const data = buildGraph({ sites: [{ pc, insn: 0xd65f03c0, mnemonic: "ret", first: step, last: step, hits: 1 }], edges: [] });
	return { ...data, layout: routeEdges(data.edges) };
}

test("revisiting a call shares the scan, completed graph, and layout, with independent thread and workspace results", async () => {
	const scans = [];
	const load = async (tid, call) => {
		scans.push([tid, call]);
		return graph("0x1000", tid * 100 + call);
	};
	const cache = new ControlFlowCache(load);
	const first = cache.get(1, 0);
	const next = cache.get(1, 1);
	assert.equal(cache.get(1, 0), first);
	const [a, b] = await Promise.all([first, next]);
	assert.equal(cache.peek(1, 0), a);
	assert.equal(await cache.get(1, 0), a);
	assert.equal(b.blocks[0].first, 101);
	assert.equal((await cache.get(2, 0)).blocks[0].first, 200);
	assert.deepEqual(scans, [[1, 0], [1, 1], [2, 0]]);
	assert.notEqual(await new ControlFlowCache(load).get(1, 0), a);
});

test("at most two distinct scans run, and superseded jobs cannot populate or remove a replacement", async () => {
	const jobs = [];
	const cache = new ControlFlowCache((tid, call, slot, signal) => new Promise(resolve => {
		jobs.push({ call, slot, signal, resolve });
	}));
	const a = cache.get(1, 1), b = cache.get(1, 2);
	await Promise.resolve();
	assert.notEqual(jobs[0].slot, jobs[1].slot);
	assert.equal(cache.get(1, 1), a);
	const c = cache.get(1, 3);
	await Promise.resolve();
	assert.equal(jobs[1].signal.aborted, true);
	assert.equal(jobs[1].slot, jobs[2].slot);
	assert.equal(jobs[0].signal.aborted, false);
	jobs[0].resolve(graph());
	await a;
	const retry = cache.get(1, 2);
	await Promise.resolve();
	jobs[1].resolve(graph());
	await assert.rejects(b, { name: "AbortError" });
	assert.equal(cache.peek(1, 2), undefined);
	assert.equal(cache.get(1, 2), retry);
	cache.clear();
	jobs[2].resolve(graph());
	jobs[3].resolve(graph());
	await Promise.all([assert.rejects(c, { name: "AbortError" }), assert.rejects(retry, { name: "AbortError" })]);
	assert.equal(cache.peek(1, 1), undefined);
	assert.equal(cache.peek(1, 3), undefined);
});

test("failures can be retried and eviction preserves the two most recent large graphs", async () => {
	let fail = true;
	const cache = new ControlFlowCache(async (_, call) => {
		if (fail) { fail = false; throw new Error("read failed"); }
		const data = graph();
		if (call >= 50) data.blocks = Array(260_000).fill(data.blocks[0]);
		return data;
	});
	await assert.rejects(cache.get(1, 0), /read failed/);
	for (let i = 0; i < 32; i++) await cache.get(1, i);
	const first = await cache.get(1, 0);
	await cache.get(1, 32);
	assert.equal(cache.peek(1, 0), first);
	assert.equal(cache.peek(1, 1), undefined);
	const large = await cache.get(1, 50);
	const other = await cache.get(1, 51);
	assert.equal(await cache.get(1, 50), large);
	assert.equal(cache.peek(1, 51), other);
	assert.equal(cache.peek(1, 32), undefined);
});
