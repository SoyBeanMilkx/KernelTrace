import assert from "node:assert/strict";
import test from "node:test";
import { controlDependencies, dependentBlocks, predicateRegister } from "../ui/controlFlow/dependencies.ts";

function outcomes(hits, paths) {
	const edges = paths.map(([from, to, count]) => ({ from, to, count, kind: "indirect" }));
	const cd = controlDependencies(hits.map((hits, i) => ({ hits, pc: i.toString(16) })), edges);
	return cd.arms.map(arm => {
		const edge = edges[arm.edge], blocks = dependentBlocks(cd, edge);
		assert.equal(arm.count, blocks.length);
		return [edge.from, edge.to, blocks];
	});
}

test("nested diamonds stop at the immediate join, including only direct control dependents", () => {
	assert.deepEqual(outcomes([3,2,1,1,2,1,3], [
		[0,1,2], [0,5,1], [1,2,1], [1,3,1], [2,4,1], [3,4,1], [4,6,2], [5,6,1],
	]), [[0,1,[1,4]], [0,5,[5]], [1,2,[2]], [1,3,[3]]]);
});

test("loops, disjoint exits, coincident successors and incomplete recordings", () => {
	assert.deepEqual(outcomes([3,2,1], [[0,1,2],[1,0,2],[0,2,1]]), [[0,1,[1,0]]]);
	assert.deepEqual(outcomes([2,1,1], [[0,1,1],[0,2,1]]), [[0,1,[1]],[0,2,[2]]]);
	assert.deepEqual(outcomes([3,2], [[0,1,1],[0,1,1]]), []);
	assert.deepEqual(outcomes([1,1], [[0,1,1]]), []);
	assert.deepEqual(outcomes([1], [[0,0,1]]), []);
	assert.deepEqual(outcomes([], []), []);
});

test("backward branch-input slices use the correct ARM64 register and operand width", () => {
	assert.deepEqual(predicateRegister(0x54000040), {register:32,width:8});
	assert.deepEqual(predicateRegister(0xb4000047), {register:7,width:8});
	assert.deepEqual(predicateRegister(0x36000045), {register:5,width:4});
	assert.deepEqual(predicateRegister(0xb6000045), {register:5,width:8});
	assert.equal(predicateRegister(0x3400001f), undefined);
	assert.equal(predicateRegister(0xd65f03c0), undefined);
	assert.deepEqual(predicateRegister(0xd61f0060), {register:3,width:8});
});

test("resumes, versions at one indirect target and paths without an observed exit are not alternative outcomes", () => {
	const blocks = [{hits:2,pc:"0x1000"}, {hits:1,pc:"0x2000"}, {hits:1,pc:"0x2000"}];
	const edges = [1,2].map(to => ({from:0,to,count:1,kind:"indirect"}));
	assert.deepEqual(controlDependencies(blocks, edges).arms, []);
	blocks[2].pc = "0x2004";
	assert.deepEqual(controlDependencies(blocks, edges.map(e => ({...e,kind:"resume"}))).arms, []);
	assert.deepEqual(outcomes([2,2,1], [[0,1,1], [0,2,1], [1,1,2]]), []);
});
