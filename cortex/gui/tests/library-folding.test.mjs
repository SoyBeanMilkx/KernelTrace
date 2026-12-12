import assert from "node:assert/strict";
import test from "node:test";
import { demoCallView } from "../ui/lib/demoCalls.ts";

test("library frames with callbacks disappear from folded and sorted results without losing callbacks", () => {
	const nodes = [
		[1, null, 0, false, "entry"], [2, 1, 1, true, "fread"], [3, 2, 2, true, "read"],
		[4, 3, 3, false, "callback"], [5, 4, 4, true, "close"], [6, 1, 1, false, "last"],
		[7, null, 0, true, "library_root"], [8, 7, 1, false, "callback"],
	].map(([id, parent_id, depth, is_external, name]) => ({
		id, parent_id, depth, is_external, name, module: is_external ? "libc.so" : "app.so", total_steps: 100 - id,
	}));
	for (const sort of ["call", "steps", "name"]) {
		const { rows, locate } = demoCallView(nodes, true, "", sort);
		assert.equal(rows.length, 4);
		assert.ok(rows.every(row => !row.is_external));
		assert.equal(rows.find(row => row.id === 1).folded_library_calls, 2);
		const child = rows.find(row => row.id === 4);
		assert.equal(child.parent_id, 3);
		assert.equal(child.folded_library_calls, 1);
		assert.deepEqual(child.folded_branch, {parent_id: 1, depth: 1});
		assert.deepEqual(child.continuing_depths, [0]);
		assert.deepEqual(rows.find(row => row.id === 8).folded_branch, {parent_id: null, depth: 0});
		assert.equal(locate(3).id, 1);
		assert.equal(locate(5).id, 4);
		assert.equal(locate(7), null);
		assert.equal(demoCallView(nodes, true, "fread", sort).rows.length, 0);
		assert.equal(demoCallView(nodes, false, "fread", sort).rows.length, 1);
	}
});
