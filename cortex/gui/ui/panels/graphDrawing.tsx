import { useMemo } from "react";
import type { CallNode } from "../lib/types";

import { CARD_HEIGHT, CARD_TOP, CARD_WIDTH, COLUMN_GAP, nodeX, ROW } from "./graphLayout";

function edgePath(nodes: CallNode[]) {
	const lanes = new Map<number, [number, number][]>();
	const path: string[] = [];
	const railX = (depth: number) => nodeX(depth) + CARD_WIDTH + COLUMN_GAP / 2;
	function vertical(depth: number, top: number, bottom: number) {
		const spans = lanes.get(depth);
		if (!spans) {
			lanes.set(depth, [[top, bottom]]);
			return;
		}
		const last = spans[spans.length - 1];
		if (top <= last[1]) last[1] = Math.max(last[1], bottom);
		else spans.push([top, bottom]);
	}
	nodes.forEach((node, i) => {
		const top = i * ROW;
		const mid = top + CARD_TOP + CARD_HEIGHT / 2;
		for (const depth of node.continuing_depths ?? []) vertical(depth, top, top + ROW);
		if (node.parent_id !== null) {
			vertical(node.depth - 1, top, mid);
			path.push(`M${railX(node.depth - 1)} ${mid}H${nodeX(node.depth)}`);
		}
		if (node.has_children) {
			path.push(`M${nodeX(node.depth) + CARD_WIDTH} ${mid}H${railX(node.depth)}`);
			vertical(node.depth, mid, top + ROW);
		}
	});
	for (const [depth, spans] of lanes) {
		for (const [top, bottom] of spans) path.push(`M${railX(depth)} ${top}V${bottom}`);
	}
	return path.join("");
}

export function CallEdges({ nodes }: { nodes: CallNode[] }) {
	const d = useMemo(() => edgePath(nodes), [nodes]);
	return <path d={d} fill="none" stroke="var(--md-sys-color-outline)" pointerEvents="none" aria-hidden="true" />;
}

export function CallCard({ node, x, y, selected, onSelect }: { node: CallNode; x: number; y: number; selected: boolean; onSelect: (node: CallNode) => void }) {
	const external = node.is_external;
	const name = external && node.module && !node.name.startsWith(node.module + "!") ? `${node.module}!${node.name}` : node.name;
	const caption = node.name.startsWith("JNIEnv::") || node.name.startsWith("JavaVM::") ? node.name : name;
	const caller = node.caller_name ?? (node.parent_id === null ? "Root" : "#" + node.parent_id);
	const steps = node.total_steps.toLocaleString() + (node.total_steps === 1 ? " step" : " steps");
	const hidden = node.folded_library_calls ?? 0;
	const detail = hidden ? `${hidden.toLocaleString()} library ${hidden === 1 ? "call" : "calls"} folded` : "";
	const badge = hidden ? `${hidden.toLocaleString()} lib ${hidden === 1 ? "call" : "calls"}` : "";
	return <g transform={`translate(${x},${y})`} className="graph-card cursor-pointer" role="button" tabIndex={0}
		aria-pressed={selected} aria-label={`Call ${node.id}, ${name}, caller ${caller} (${node.parent_id ?? "root"})${detail ? ", " + detail : ""}`}
		onClick={() => onSelect(node)} onKeyDown={e => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onSelect(node); } }}>
		<title>{caller} → {name} · #{node.start_step}–#{node.end_step} · {node.total_steps.toLocaleString()} steps{detail && " · " + detail}</title>
		<rect width={CARD_WIDTH} height={CARD_HEIGHT} rx="8" stroke="var(--color-divider)"
			fill={selected ? "var(--color-chosen)" : external ? "var(--color-external-surface)" : "var(--color-panel)"} />
		<text x="12" y="19" className="font-mono-code text-[12px] font-medium" fill={external ? "var(--color-external)" : "var(--color-ink)"}>{caption.length > 26 ? caption.slice(0,25) + "…" : caption}</text>
		<g className="font-mono-code text-[10px]" fill="var(--color-muted)">
			<text x="12" y="36">#{node.start_step}</text>
			<text x={CARD_WIDTH - 12} y="36" textAnchor="end" fill={hidden ? "var(--color-external)" : undefined}>{hidden ? badge : steps}</text>
		</g>
	</g>;
}
