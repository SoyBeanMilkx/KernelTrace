import { ArrowRight, ChevronLeft, ChevronRight } from "lucide-react";
import { useState } from "react";
import type { TaintNode } from "./useTaintScan";

type Jump = (step: number) => void;
type Link = number | null;

export function stepRange(first: number | null, last: number | null) {
	if (first === null || last === null) return "No step range";
	return first === last ? `#${first}` : `#${Math.min(first, last)}–#${Math.max(first, last)}`;
}

export function quantity(value: number, name: string) {
	return `${value.toLocaleString()} ${name}${value === 1 ? "" : "s"}`;
}

interface Group {
	head: TaintNode;
	nodes: TaintNode[];
	edges: number;
	links: Set<Link>;
}

export function groupByCall(pages: TaintNode[][]) {
	const groups: Group[] = [];
	let group: Group | undefined;
	for (const page of pages) {
		for (const node of page) {
			if (!group || group.head.group_step !== node.group_step) {
				group = { head: node, nodes: [], edges: 0, links: new Set() };
				groups.push(group);
			}
			group.nodes.push(node);
			group.edges += node.edges.length;
		}
	}
	for (const { nodes, links } of groups) {
		const own = new Set(nodes.map(node => node.step));
		for (const node of nodes) {
			for (const edge of node.edges) {
				for (const step of edge.via) {
					if (step === null || !own.has(step)) links.add(step);
				}
			}
		}
	}
	return groups;
}

function StepLinks({ via, forward, go }: { via: Link[]; forward: boolean; go: Jump }) {
	const [offset, setOffset] = useState(0);
	if (!via.length) return null;
	return <>
		<span className="text-muted">{forward ? "From" : "Used by"}</span>
		{offset > 0 && <button aria-label="Previous linked steps" onClick={() => setOffset(offset - 8)}><ChevronLeft size={12} /></button>}
		{via.slice(offset, offset + 8).map(step => step === null ? <span key="seed">selection</span>
			: <button key={step} title="Jump to linked instruction" onClick={() => go(step)}>#{step}</button>)}
		{offset + 8 < via.length && <button aria-label="More linked steps" onClick={() => setOffset(offset + 8)}>+{via.length - offset - 8}</button>}
	</>;
}

export function NodeList({ nodes, forward, go }: { nodes: TaintNode[]; forward: boolean; go: Jump }) {
	return nodes.map(node => <article key={node.step} className="taint-node">
		<button className="taint-node-head" onClick={() => go(node.step)} title={node.pc + " · " + node.function}>
			<span className="text-accent">#{node.step}</span><strong>{node.instruction}</strong><span className="text-muted">{node.function}</span>
		</button>
		{node.edges.map((edge, index) => <div key={index} className="taint-edge">
			<code>{edge.from}</code><ArrowRight size={12} /><code>{edge.to}</code>
			{edge.relation && <span className="text-muted">{edge.relation}</span>}
			<StepLinks via={edge.via} forward={forward} go={go} />
		</div>)}
	</article>);
}

export const GROUP_PAGE = 48;

export function CallList({ groups, forward, go, expanded, setLimit }: {
	groups: Group[]; forward: boolean; go: Jump; expanded: Map<number, number>; setLimit: (key: number, limit: number) => void;
}) {
	return groups.map(({ head, nodes, edges, links }) => {
		const limit = expanded.get(head.group_step) ?? 0;
		return <section key={head.group_step} className="taint-group">
			<button className="taint-group-head" aria-expanded={limit > 0} onClick={() => setLimit(head.group_step, limit ? 0 : GROUP_PAGE)}>
				<ChevronRight size={15} />
				<strong>{head.function || "Unknown function"}</strong>
				<span>Call #{head.call_id}</span>
				<span className="font-mono-code">{stepRange(head.step, nodes[nodes.length - 1].step)}</span>
				<span>{quantity(nodes.length, "node")} · {quantity(edges, "edge")}</span>
			</button>
			{links.size > 0 && <div className="taint-edge"><StepLinks via={Array.from(links)} forward={forward} go={go} /></div>}
			{limit > 0 && <div className="taint-members">
				<NodeList nodes={nodes.slice(0, limit)} forward={forward} go={go} />
				{nodes.length > limit && <button className="text-action" onClick={() => setLimit(head.group_step, limit + GROUP_PAGE)}>
					Show {quantity(Math.min(nodes.length - limit, GROUP_PAGE), "more node")}
				</button>}
			</div>}
		</section>;
	});
}
