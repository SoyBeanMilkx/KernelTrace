import { useFunctionMenu } from "../analysis/useFunctionMenu";
import { useNotebook } from "../analysis/Notebook";
import { useMemo } from "react";
import { callDepth, callParent, type CallNode } from "../lib/types";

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
		if (callParent(node) !== null) {
			vertical(callDepth(node) - 1, top, mid);
			path.push(`M${railX(callDepth(node) - 1)} ${mid}H${nodeX(callDepth(node))}`);
		}
		if (node.has_children) {
			path.push(`M${nodeX(callDepth(node)) + CARD_WIDTH} ${mid}H${railX(callDepth(node))}`);
			vertical(callDepth(node), mid, top + ROW);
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

export function CallCard({ node, x, y, selected, onSelect, onFlow }: { node: CallNode; x: number; y: number; selected: boolean; onSelect: (node: CallNode) => void; onFlow: (node: CallNode) => void }) {
	const handlers = useFunctionMenu(onFlow)(node);
	const external = node.is_external;
	const display = useNotebook().name(node);
	const name = external && node.module && !display.startsWith(node.module + "!") ? `${node.module}!${display}` : display;
	const caption = display.startsWith("JNIEnv::") || display.startsWith("JavaVM::") ? display : name;
	const caller = node.caller_name ?? (callParent(node) === null ? "Root" : "#" + callParent(node));
	const steps = node.total_steps.toLocaleString() + (node.total_steps === 1 ? " step" : " steps");
	const hidden = node.folded_library_calls ?? 0;
	const detail = hidden ? `${hidden.toLocaleString()} library ${hidden === 1 ? "call" : "calls"} folded` : "";
	const badge = hidden ? `${hidden.toLocaleString()} lib ${hidden === 1 ? "call" : "calls"}` : "";
	return <g {...handlers} transform={`translate(${x},${y})`} className="graph-card cursor-pointer" role="button" tabIndex={0}
		aria-pressed={selected} aria-label={`Call ${node.id}, ${name}, caller ${caller} (${callParent(node) ?? "root"})${detail ? ", " + detail : ""}`}
		onClick={() => onSelect(node)} onKeyDown={e => { handlers.onKeyDown(e); if (e.defaultPrevented) return; if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onSelect(node); } }}>
		<title>{caller} → {name} · #{node.start_step}–#{node.end_step} · {node.total_steps.toLocaleString()} steps{detail && " · " + detail}</title>
		<rect width={CARD_WIDTH} height={CARD_HEIGHT} rx="12" stroke="var(--color-divider)"
			fill={selected ? "var(--color-chosen)" : external ? "var(--color-external-surface)" : "var(--color-panel)"} />
		<text x="12" y="19" className="font-mono-code text-code font-semibold" fill={external ? "var(--color-external)" : "var(--color-ink)"}>{caption.length > 26 ? caption.slice(0,25) + "…" : caption}</text>
		<g className="font-mono-code text-caption" fill="var(--color-muted)">
			<text x="12" y="36">#{node.start_step}</text>
			<text x={CARD_WIDTH - 12} y="36" textAnchor="end" fill={hidden ? "var(--color-external)" : undefined}>{hidden ? badge : steps}</text>
		</g>
	</g>;
}
