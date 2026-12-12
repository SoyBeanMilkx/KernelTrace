import { type ReactNode, useId, useLayoutEffect, useMemo, useRef } from "react";
import { GraphPaper, GraphZoomControls } from "../panels/GraphViewport";
import { graphHome } from "../panels/graphLayout";
import { INITIAL_VIEW, useGraphViewport } from "../panels/useGraphViewport";
import { Maximize } from "lucide-react";
import { BLOCK_ROW, edgesInRows, railX, type RoutedGraph } from "./routes";
import type { Block } from "./analysis";

export function location(pc: string, base: string) {
	const offset = BigInt(pc) - BigInt(base);
	return offset >= 0n ? "+0x" + offset.toString(16) : pc;
}

export function Diagram({ graph, base, jump, tools }: {
	graph: RoutedGraph; base: string; jump: (block: Block) => void; tools: ReactNode;
}) {
	const marker = useId().replace(/:/g, "");
	const { lanes, width } = graph.layout;
	const height = graph.blocks.length * BLOCK_ROW;
	const camera = useGraphViewport();
	const { size, setView, view } = camera;
	const home = useMemo(() => graphHome(size.width, size.height, { width, height }), [size.width, size.height, width, height]);
	const previousHome = useRef(INITIAL_VIEW);
	useLayoutEffect(() => {
		if (!size.width || !size.height) return;
		const previous = previousHome.current;
		previousHome.current = home;
		setView(current => current === previous ? home : current);
	}, [home, setView, size.width, size.height]);
	const first = Math.max(0, Math.floor(view.y / BLOCK_ROW) - 1);
	const end = Math.max(0, Math.min(graph.blocks.length, Math.ceil((view.y + size.height / view.scale) / BLOCK_ROW) + 1));
	const detailed = view.scale >= .25;
	function fit() {
		const scale = Math.min(1.12, (size.width - 24) / width, (size.height - 24) / height);
		if (scale > 0) setView({ x: (width - size.width / scale) / 2, y: (height - size.height / scale) / 2, scale });
	}
	return <>
		<div className="cfg-tools">{tools}<div className="ml-auto flex shrink-0 items-center gap-2">
			<md-icon-button aria-label="Fit entire graph" title="Fit entire graph" onClick={fit}><Maximize size={14}/></md-icon-button>
			<GraphZoomControls camera={camera} onReset={() => setView(home)}/>
		</div></div>
		<GraphPaper camera={camera} label="Control flow graph" onKeyDown={e => {
			if (e.key === "End") {
				setView(v => ({ ...v, y: Math.max(home.y, height - size.height / v.scale + 12 / v.scale) }));
				e.preventDefault();
			} else camera.navigate(e, home);
		}}>
			<svg className="block h-full w-full" role="group" aria-label="Observed control flow">
				<defs><marker id={marker} viewBox="0 0 9 9" refX="8" refY="4.5" markerWidth="6" markerHeight="6" orient="auto-start-reverse"><path d="M0 0 L9 4.5 L0 9" fill="var(--color-accent)"/></marker></defs>
				<g transform={`scale(${view.scale}) translate(${-view.x},${-view.y})`}>
					{lanes.flatMap((lane, i) => edgesInRows(lane, first, end).map(e => {
						const y = e.from * BLOCK_ROW + 43, end = e.to * BLOCK_ROW + 23;
						const x = railX(i);
						return <g key={e.from + "/" + e.to + e.kind} className="cfg-link">
							<title>{location(graph.blocks[e.from].pc, base)} → {location(graph.blocks[e.to].pc, base)} · {e.kind} × {e.count}</title>
							<path d={`M209 ${y} H${x} V${end} H211`} markerEnd={`url(#${marker})`}/>
							{detailed && <text x={x + 4} y={(y + end) / 2}>{e.kind} ×{e.count.toLocaleString()}</text>}
						</g>;
					}))}
					{graph.blocks.slice(first, end).map((b, i) => <g key={first + i} className="cfg-node" role="button" tabIndex={0}
						aria-label={`Block ${location(b.pc, base)}, trace step ${b.first}`} transform={`translate(9,${(first + i) * BLOCK_ROW + 9})`}
						onClick={() => jump(b)} onKeyDown={e => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); jump(b); } }}>
						<title>{b.pc} – {b.end} · Jump to first visit #{b.first}</title>
						<rect width="200" height="48" rx="6"/>
						{detailed && <><text x="10" y="19" className="cfg-address">{location(b.pc, base)}</text>
						<text x="10" y="37">{b.width} insn · {b.hits.toLocaleString()} visits · {b.tail}</text></>}
					</g>)}
				</g>
			</svg>
		</GraphPaper>
	</>;
}
