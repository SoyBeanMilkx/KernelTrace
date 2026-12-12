import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import ts from "typescript";

test("workspace selectors use the themed picker for both the trigger and the menu", () => {
	const ui = fileURLToPath(new URL("../ui/", import.meta.url));
	const offenders = [];
	for (const path of readdirSync(ui, { recursive: true }).filter(name => name.endsWith(".tsx"))) {
		const source = ts.createSourceFile(path, readFileSync(join(ui, path), "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
		function visit(node) {
			if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && node.tagName.getText(source) === "select") {
				offenders.push(path);
			}
			ts.forEachChild(node, visit);
		}
		visit(source);
	}
	assert.deepEqual(offenders, [], "Use ChoiceField for dropdowns in the workspace");
});
