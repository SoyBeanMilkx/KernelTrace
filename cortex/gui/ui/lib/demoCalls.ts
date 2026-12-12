import { callDepth, callParent, type CallNode, type CallSort } from "./types.ts";

export function demoCallView(nodes: CallNode[], foldLibraries = false, query = "", sort: CallSort = "call") {
	const byId = new Map<number, CallNode>();
	const lastChild = new Map<number, number>();
	const hidden = new Map<number, number>();
	const visible: CallNode[] = [];
	for (const raw of nodes) {
		const caller = raw.parent_id === null ? undefined : byId.get(raw.parent_id);
		const parent = caller && foldLibraries && caller.is_external ? callParent(caller) : raw.parent_id;
		const ancestor = parent === null ? undefined : byId.get(parent);
		const node = foldLibraries ? { ...raw, folded_branch: { parent_id: parent, depth: ancestor ? callDepth(ancestor) + 1 : 0 } } : raw;
		byId.set(node.id, node);
		if (foldLibraries && node.is_external) {
			if (parent !== null) hidden.set(parent, (hidden.get(parent) ?? 0) + 1);
		} else {
			if (parent !== null) lastChild.set(parent, node.id);
			visible.push(node);
		}
	}
	function parentOf(node: CallNode) {
		const id = callParent(node);
		return id === null ? undefined : byId.get(id);
	}
	const matches = query ? visible.filter(node => {
		const label = node.module && !node.name.startsWith(node.module + "!") ? node.module + "!" + node.name : node.name;
		return label.toLowerCase().includes(query);
	}) : visible;
	if (sort === "name") {
		const compare = (a: string, b: string) => a < b ? -1 : a > b ? 1 : 0;
		matches.sort((a, b) => compare(a.name.toLowerCase(), b.name.toLowerCase()) || compare(a.name, b.name));
	} else if (sort === "steps") {
		matches.sort((a, b) => b.total_steps - a.total_steps);
	}
	const rows = matches.map(node => {
		const parent = parentOf(node);
		const continuing: number[] = [];
		for (let p = parent; p; p = parentOf(p)) {
			if ((lastChild.get(p.id) ?? -1) > node.id) continuing.push(callDepth(p));
		}
		return { ...node, caller_name: parent?.name, has_children: lastChild.has(node.id),
			continuing_depths: continuing, folded_library_calls: hidden.get(node.id) ?? 0 };
	});
	const ordinals = new Map(rows.map((row, index) => [row.id, index]));
	function locate(id: number) {
		for (let n = byId.get(id); n; n = parentOf(n)) {
			const ordinal = ordinals.get(n.id);
			if (ordinal !== undefined) return { ordinal, id: n.id, depth: callDepth(n) };
			if (query) return null;
		}
		return null;
	}
	return { rows, locate };
}
