import type { RoutedGraph } from "./routes";

type Analyze = (tid: number, call: number, slot: number, signal: AbortSignal) => Promise<RoutedGraph>;

interface Job {
	slot: number;
	controller: AbortController;
	result: Promise<RoutedGraph>;
}

export class ControlFlowCache {
	private ready = new Map<string, { graph: RoutedGraph; weight: number }>();
	private pending = new Map<string, Job>();
	private weight = 0;
	private analyze: Analyze;

	constructor(analyze: Analyze) {
		this.analyze = analyze;
	}

	peek(tid: number, call: number) {
		return this.ready.get(tid + "/" + call)?.graph;
	}

	get(tid: number, call: number): Promise<RoutedGraph> {
		const key = tid + "/" + call;
		const hit = this.ready.get(key);
		if (hit) {
			this.ready.delete(key);
			this.ready.set(key, hit);
			return Promise.resolve(hit.graph);
		}
		const running = this.pending.get(key);
		if (running) {
			this.pending.delete(key);
			this.pending.set(key, running);
			return running.result;
		}
		const oldest = this.pending.entries().next().value;
		let slot = 0;
		if (oldest) {
			if (this.pending.size === 2) {
				this.pending.delete(oldest[0]);
				oldest[1].controller.abort();
				slot = oldest[1].slot;
			} else {
				slot = 1 - oldest[1].slot;
			}
		}
		const controller = new AbortController();
		const { signal } = controller;
		const result = Promise.resolve().then(() => {
			signal.throwIfAborted();
			return this.analyze(tid, call, slot, signal);
		}).then(graph => {
			signal.throwIfAborted();
			this.remember(key, graph);
			return graph;
		}).finally(() => {
			if (!signal.aborted) this.pending.delete(key);
		});
		this.pending.set(key, { controller, result, slot });
		return result;
	}

	private remember(key: string, graph: RoutedGraph) {
		const weight = graph.blocks.length + graph.edges.length + graph.loops.length +
			graph.control.arms.length + graph.loops.reduce((n, loop) => n + loop.latches.length, 0);
		this.ready.set(key, { graph, weight });
		this.weight += weight;
		while (this.ready.size > 32 || (this.weight > 250_000 && this.ready.size > 2)) {
			const [oldest, entry] = this.ready.entries().next().value!;
			this.ready.delete(oldest);
			this.weight -= entry.weight;
		}
	}

	clear() {
		for (const job of this.pending.values()) job.controller.abort();
		this.pending.clear();
		this.ready.clear();
		this.weight = 0;
	}
}
