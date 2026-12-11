import type { CallNode, CallSort } from "./types";

export function demoCallView(nodes: CallNode[], foldLibraries = false, query = "", sort: CallSort = "call") {
	const byId = new Map(nodes.map(node => [node.id, node]));
	const lastChild = new Map<number, number>();
	const hidden = new Map<number, number>();
	const visible = [];
	for (let i = nodes.length - 1; i >= 0; i--) {
		const node = nodes[i];
		const parent = node.parent_id;
		if (parent !== null) {
			if (foldLibraries && node.is_external && !lastChild.has(node.id)) {
				hidden.set(parent, (hidden.get(parent) ?? 0) + 1 + (hidden.get(node.id) ?? 0));
				continue;
			}
			if (!lastChild.has(parent)) lastChild.set(parent, node.id);
		}
		visible.push(node);
	}
	const matches = query ? visible.filter(node => {
		const label = node.module && !node.name.startsWith(node.module + "!") ? node.module + "!" + node.name : node.name;
		return label.toLowerCase().includes(query);
	}) : visible;
	matches.reverse();
	if (sort === "name") {
		const compare = (a: string, b: string) => a < b ? -1 : a > b ? 1 : 0;
		matches.sort((a, b) => compare(a.name.toLowerCase(), b.name.toLowerCase()) || compare(a.name, b.name));
	} else if (sort === "steps") {
		matches.sort((a, b) => b.total_steps - a.total_steps);
	}
	const rows = matches.map(node => {
		const parent = node.parent_id === null ? undefined : byId.get(node.parent_id);
		const continuing: number[] = [];
		for (let p = parent; p; p = p.parent_id === null ? undefined : byId.get(p.parent_id)) {
			if ((lastChild.get(p.id) ?? -1) > node.id) continuing.push(p.depth);
		}
		return { ...node, caller_name: parent?.name, has_children: lastChild.has(node.id),
			continuing_depths: continuing, folded_library_calls: hidden.get(node.id) ?? 0 };
	});
	const ordinals = new Map(rows.map((row, index) => [row.id, index]));
	function locate(id: number) {
		for (let n = byId.get(id); n; n = n.parent_id === null ? undefined : byId.get(n.parent_id)) {
			const ordinal = ordinals.get(n.id);
			if (ordinal !== undefined) return { ordinal, id: n.id, depth: n.depth };
			if (query) return null;
		}
		return null;
	}
	return { rows, locate };
}
