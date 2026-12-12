export function reversePostorder(succ: number[][], root: number, onBackEdge?: (from: number, to: number) => void) {
	const state = new Uint8Array(succ.length);
	const post: number[] = [];
	const stack = [{ id: root, at: 0 }];
	state[root] = 1;
	while (stack.length) {
		const top = stack[stack.length - 1];
		if (top.at === succ[top.id].length) {
			post.push(top.id);
			state[top.id] = 2;
			stack.pop();
			continue;
		}
		const child = succ[top.id][top.at++];
		if (!state[child]) {
			state[child] = 1;
			stack.push({ id: child, at: 0 });
		} else if (state[child] === 1) {
			onBackEdge?.(top.id, child);
		}
	}
	return post.reverse();
}

export function immediateDominators(order: number[], pred: number[][]) {
	const root = order[0];
	const rank = new Int32Array(pred.length);
	order.forEach((id, i) => { rank[id] = i; });
	const dom = new Int32Array(pred.length).fill(-1);
	dom[root] = root;
	let changed = true;
	while (changed) {
		changed = false;
		for (let i = 1; i < order.length; i++) {
			const id = order[i];
			let common = -1;
			for (let p of pred[id]) {
				if (dom[p] === -1) continue;
				if (common === -1) { common = p; continue; }
				while (p !== common) {
					if (rank[p] > rank[common]) p = dom[p];
					else common = dom[common];
				}
			}
			if (common !== dom[id]) { dom[id] = common; changed = true; }
		}
	}
	return { dom, rank };
}
