import { controlDependencies, type ControlDependencies } from "./dependencies.ts";
import { findLoops } from "./loops.ts";

export interface Site {
	pc: string; insn: number; mnemonic: string; first: number; last: number; hits: number;
}
export interface Observations {
	sites: Site[];
	control?: { postdom: number[]; arms: ControlDependencies["arms"] };
	edges: [from: number, to: number, resumed: boolean, count: number, ticks: number, timed: number, step: number][];
}
export interface Block {
	pc: string; end: string; tail: string; first: number; last: number;
	insn: number; width: number; hits: number; instructions: number; ticks: number; timed: number;
}
export interface Edge { from: number; to: number; kind: string; count: number; step: number }
export interface Loop { header: number; latches: number[]; traversals: number; natural: boolean }
export interface Graph { blocks: Block[]; edges: Edge[]; loops: Loop[]; control: ControlDependencies; instructions: number }

interface Operation { kind: "linear" | "conditional" | "jump" | "indirect" | "call" | "stop"; target?: bigint }

function operation(site: Site, pc: bigint): Operation {
	const word = site.insn >>> 0;
	const name = site.mnemonic.toLowerCase();
	if (word >>> 26 === 0x25 || name.startsWith("blr") || name === "svc") return { kind: "call" };
	if (word >>> 26 === 5) return { kind: "jump", target: pc + BigInt((word << 6 >> 6) * 4) };
	const testBit = (word & 0x7e000000) === 0x36000000;
	if (testBit || word >>> 24 === 0x54 || (word & 0x7e000000) === 0x34000000) {
		const width = testBit ? 14 : 19;
		const displacement = ((word >>> 5) << (32 - width)) >> (32 - width);
		return { kind: "conditional", target: pc + BigInt(displacement * 4) };
	}
	if (name === "br" || name.startsWith("braa") || name.startsWith("brab")) return { kind: "indirect" };
	if (/^(ret|eret|drps|brk|hlt|hvc|smc|udf)/.test(name)) return { kind: "stop" };
	return { kind: "linear" };
}

function transition(op: Operation, pc: bigint, next: bigint, resumed: boolean): string | undefined {
	const sequential = next === pc + 4n;
	if (op.kind === "call") return sequential ? "resume" : undefined;
	if (resumed) return undefined;
	switch (op.kind) {
		case "linear": return sequential ? "next" : undefined;
		case "conditional":
			if (next === op.target) return sequential ? "branch" : "taken";
			return sequential ? "fall-through" : undefined;
		case "indirect": return "indirect";
		case "jump": return next === op.target ? "jump" : undefined;
		case "stop": return undefined;
	}
}

export function buildGraph({ sites, edges: pairs, control }: Observations): Graph {
	const pcs = sites.map(site => BigInt(site.pc));
	const ops = sites.map((site, i) => operation(site, pcs[i]));
	const edges: Edge[] = [];
	const next = new Int32Array(sites.length).fill(-1);
	const prev = new Int32Array(sites.length).fill(-1);
	const intervals = new Float64Array(sites.length), samples = new Float64Array(sites.length);
	for (const [from, to, resumed, count, ticks, timed, step] of pairs) {
		const kind = transition(ops[from], pcs[from], pcs[to], resumed);
		if (!kind) continue;
		edges.push({ from, to, kind, count, step });
		if (kind !== "resume") {
			intervals[from] += ticks;
			samples[from] += timed;
		}
		if (kind === "next" && count === sites[from].hits && count === sites[to].hits) {
			next[from] = to;
			prev[to] = from;
		}
	}

	const blocks: Block[] = [];
	const owner = new Int32Array(sites.length);
	for (let i = 0; i < sites.length; i++) {
		if (prev[i] !== -1) continue;
		const head = sites[i];
		let width = 0, instructions = 0, ticks = 0, timed = 0, tail = head;
		for (let j = i; j !== -1; j = next[j]) {
			owner[j] = blocks.length;
			tail = sites[j];
			width++;
			instructions += tail.hits;
			ticks += intervals[j];
			timed += samples[j];
		}
		blocks.push({ pc: head.pc, end: tail.pc, tail: tail.mnemonic, insn: tail.insn, width, instructions, ticks, timed,
			first: head.first, last: head.last, hits: head.hits });
	}
	const links: Edge[] = [];
	const bySource = blocks.map(() => new Map<string, Edge>());
	for (const edge of edges) {
		if (next[edge.from] === edge.to) continue;
		const from = owner[edge.from], to = owner[edge.to];
		const key = to + "/" + edge.kind;
		const existing = bySource[from].get(key);
		if (existing) { existing.count += edge.count; existing.step = Math.min(existing.step, edge.step); }
		else {
			const link = { ...edge, from, to };
			bySource[from].set(key, link);
			links.push(link);
		}
	}
	const dependencies = () => {
		if (!control || control.postdom.length !== blocks.length + 1) return controlDependencies(blocks, links);
		const positions = new Map(links.map((link, i) => [link.step, i]));
		const arms: ControlDependencies["arms"] = [];
		for (const arm of control.arms) {
			const edge = positions.get(pairs[arm.edge][6]);
			if (edge === undefined) return controlDependencies(blocks, links);
			arms.push({ edge, count: arm.count });
		}
		return { postdom: Int32Array.from(control.postdom), arms };
	};
	return { blocks, edges: links, loops: findLoops(blocks, links), control: dependencies(),
		instructions: blocks.reduce((n, block) => n + block.instructions, 0) };
}
