import assert from "node:assert/strict";
import test from "node:test";
import { branchDecision } from "../ui/analysis/branch.ts";
import { callDestination } from "../ui/analysis/navigation.ts";

const registers = Array(33).fill("0x0");
function branch(insn, regs = registers, pc = "0x1000") {
	return branchDecision({ pc, insn, regs });
}

test("B.cond evaluates all sixteen predicates for every NZCV state", () => {
	for (let flags = 0; flags < 16; flags++) {
		const z = !!(flags & 4), c = !!(flags & 2), signedLess = !!(flags & 8) !== !!(flags & 1);
		const pairs = [z, c, !!(flags & 8), !!(flags & 1), c && !z, !signedLess, !z && !signedLess];
		const expected = [...pairs.flatMap(value => [value, !value]), true, true];
		const regs = registers.with(32, "0x" + flags.toString(16) + "0000000");
		for (const [cond, taken] of expected.entries()) {
			const decision = branch(0x54000040 + cond, regs);
			assert.equal(decision.taken, taken);
			assert.equal(decision.source, cond < 14 ? 32 : null);
			assert.equal(decision.target, "0x1008");
		}
	}
});

test("compares W/X widths, zero registers, backward targets and high bit branches", () => {
	const regs = registers.with(2, "0x8000000000000000").with(31, "0xffff");
	assert.equal(branch(0x34000042, regs).taken, true);
	assert.equal(branch(0xb4000042, regs).taken, false);
	const bit = branch(0xb7ffffe2, regs);
	assert.deepEqual([bit.taken, bit.source, bit.target], [true, 2, "0xffc"]);
	assert.match(bit.test, /bit 63=1/);
	assert.equal(branch(0x3500005f, regs).taken, false);
	assert.equal(branch(0x3600005f, regs).source, null);
	assert.equal(branch(0x54ffffe0, regs, "0x0").target, "0xfffffffffffffffc");
	assert.equal(branch(0x54000050, regs, "0xfffffffffffffffc").fall, "0x0");
	assert.equal(branch(0xd503201f), null);
});

function recording() {
	const frames = [
		{id: 2, parent_id: null, depth: 0, start_step: 0, end_step: 7},
		{id: 3, parent_id: 2, depth: 1, start_step: 1, end_step: 5},
		{id: 4, parent_id: 3, depth: 2, start_step: 2, end_step: 4},
	];
	const rows = [
		[2,"1000"],[2,"1004","bl"],[3,"1100","bl"],[4,"1200"],[4,"1204","ret"],
		[3,"1104","ret"],[2,"1008"],[2,"100c","ret"],
	].map(([id, pc, op], step) => ({tid:23, invocation_id:10, step, call_id:id, depth:id-2,
		pc:"0x"+pc, mnemonic:op??"nop", call_target:op==="bl" ? "callee" : null, flags:0}));
	return { rows, frames, reader: {
		row: async step => rows[step], frame: async id => frames.find(f=>f.id===id),
		callee: async r => frames.find(f=>f.start_step===r.step && f.parent_id===r.call_id),
	}};
}

test("forward and reverse over use the same nested call boundary", async () => {
	const {rows, reader} = recording();
	for (const [start,mode,end] of [[0,"over",1],[1,"over",6],[6,"reverse",1],[2,"over",5],[5,"reverse",2],
		[3,"out",5],[3,"caller",2],[5,"caller",1],[5,"out",6],[0,"out",7],[0,"caller",null],[0,"reverse",null],[7,"over",null]]) {
		assert.equal(await callDestination(rows[start],mode,reader),end,mode+" at "+start);
	}
});

test("navigation refuses missing returns, mismatched invocations and truncated roots", async () => {
	const {rows, frames, reader} = recording();
	rows[6].pc = "0x2000";
	assert.equal(await callDestination(rows[1],"over",reader),null);
	assert.equal(await callDestination(rows[6],"reverse",reader),null);
	rows[6].pc = "0x1008";
	rows[6].invocation_id++;
	assert.equal(await callDestination(rows[5],"out",reader),null);
	rows.length = 5;
	frames[0].end_step = 4;
	assert.equal(await callDestination(rows[0],"out",reader),null);
	assert.equal(await callDestination(rows[1],"over",reader),null);
});
