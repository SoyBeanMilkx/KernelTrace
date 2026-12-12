import assert from "node:assert/strict";
import test from "node:test";
import { selectThread, stepRange } from "../ui/diff/model.ts";

test("comparison uses each selected thread's own inclusive steps", () => {
	const threads = [{tid:7,step_count:100}, {tid:8,step_count:35}];
	assert.equal(selectThread(threads,8,7), threads[1]);
	assert.equal(selectThread(threads,undefined,8), threads[1]);
	assert.equal(selectThread([],undefined,8), undefined);
	assert.deepEqual(stepRange({start:"34",end:""},threads[1]), {tid:8,start:34,end:null});
	assert.deepEqual(stepRange({start:"34",end:"34"},threads[1]), {tid:8,start:34,end:34});
	for (const [start,end] of [["-1",""],["1","0"],["35",""],["0","35"],["1e1",""],["",""]]) {
		assert.equal(stepRange({start,end},threads[1]), null);
	}
});
