import { LocateFixed, Minus, Plus } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import { hexCompact } from "../lib/format";
import { PositionedNode, layoutCallGraph } from "../lib/graph";
import { CallGraph } from "../lib/types";

interface CallGraphPanelProps {
	graph: CallGraph;
	selectedCallId: number | null;
	onSelectCall: (callId: number) => void;
}

export function CallGraphPanel({
	graph,
	selectedCallId,
	onSelectCall,
}: CallGraphPanelProps) {
	const [zoom, setZoom] = useState<number>(1);
	const [pan, setPan] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
	const dragRef = useRef<{ startX: number; startY: number; panX: number; panY: number } | null>(
		null,
	);

	const positioned = useMemo(() => layoutCallGraph(graph), [graph]);
	const posMap = useMemo(() => {
		const m = new Map<number, PositionedNode>();
		for (const p of positioned) {
			m.set(p.node.id, p);
		}
		return m;
	}, [positioned]);

	function handleWheel(e: React.WheelEvent<SVGSVGElement>) {
		e.preventDefault();
		const factor = e.deltaY < 0 ? 1.1 : 0.9;
		setZoom((z) => Math.min(2.2, Math.max(0.45, Number((z * factor).toFixed(2)))));
	}

	function handleMouseDown(e: React.MouseEvent<SVGSVGElement>) {
		if ((e.target as HTMLElement).closest("[data-call-node]")) {
			return;
		}
		dragRef.current = {
			startX: e.clientX,
			startY: e.clientY,
			panX: pan.x,
			panY: pan.y,
		};
	}

	function handleMouseMove(e: React.MouseEvent<SVGSVGElement>) {
		if (!dragRef.current) {
			return;
		}
		setPan({
			x: dragRef.current.panX + (e.clientX - dragRef.current.startX),
			y: dragRef.current.panY + (e.clientY - dragRef.current.startY),
		});
	}

	function handleMouseUp() {
		dragRef.current = null;
	}

	function resetView() {
		setZoom(1);
		setPan({ x: 0, y: 0 });
	}

	return (
		<section className="relative flex h-full w-full flex-col bg-[#fafafa]">
			<div className="flex items-center justify-between border-b border-[#e5e7ec] bg-[#f8f9fa] px-3 py-1 text-xs">
				<div className="flex items-center gap-3 text-[11px] text-[#737984]">
					<span className="font-medium text-[#111214]">Call Graph</span>
					<span className="flex items-center gap-1">
						<span className="inline-block h-2 w-2 bg-[#27272a]" />
						Internal
					</span>
					<span className="flex items-center gap-1">
						<span className="inline-block h-2 w-2 bg-[#4d9a7a]" />
						External
					</span>
				</div>

				<div className="flex items-center gap-0.5">
					<button
						type="button"
						onClick={() => setZoom((z) => Math.max(0.45, Number((z - 0.15).toFixed(2))))}
						className="rounded p-1 text-[#525866] hover:bg-[#e8eaee] hover:text-[#111214]"
					>
						<Minus className="h-3.5 w-3.5" />
					</button>
					<span className="w-10 text-center font-mono-code text-[11px] text-[#525866]">
						{Math.round(zoom * 100)}%
					</span>
					<button
						type="button"
						onClick={() => setZoom((z) => Math.min(2.2, Number((z + 0.15).toFixed(2))))}
						className="rounded p-1 text-[#525866] hover:bg-[#e8eaee] hover:text-[#111214]"
					>
						<Plus className="h-3.5 w-3.5" />
					</button>
					<button
						type="button"
						onClick={resetView}
						className="rounded p-1 text-[#525866] hover:bg-[#e8eaee] hover:text-[#111214]"
					>
						<LocateFixed className="h-3.5 w-3.5" />
					</button>
				</div>
			</div>

			{graph.nodes.length === 0 ? (
				<div className="flex flex-1 items-center justify-center text-xs text-[#8b919d]">
					暂无调用图数据
				</div>
			) : (
				<svg
					onWheel={handleWheel}
					onMouseDown={handleMouseDown}
					onMouseMove={handleMouseMove}
					onMouseUp={handleMouseUp}
					onMouseLeave={handleMouseUp}
					className="h-full w-full cursor-grab select-none active:cursor-grabbing"
				>
					<defs>
						<pattern
							id="cortex-mono-grid"
							width="20"
							height="20"
							patternUnits="userSpaceOnUse"
						>
							<path
								d="M 20 0 L 0 0 0 20"
								fill="none"
								stroke="#eff0f3"
								strokeWidth="1"
							/>
						</pattern>
						<marker
							id="arrow-int"
							viewBox="0 0 10 10"
							refX="9"
							refY="5"
							markerWidth="6"
							markerHeight="6"
							orient="auto"
						>
							<path d="M 0 1 L 10 5 L 0 9 z" fill="#9ca2ae" />
						</marker>
						<marker
							id="arrow-int-active"
							viewBox="0 0 10 10"
							refX="9"
							refY="5"
							markerWidth="6"
							markerHeight="6"
							orient="auto"
						>
							<path d="M 0 1 L 10 5 L 0 9 z" fill="#18181b" />
						</marker>
						<marker
							id="arrow-ext"
							viewBox="0 0 10 10"
							refX="9"
							refY="5"
							markerWidth="6"
							markerHeight="6"
							orient="auto"
						>
							<path d="M 0 1 L 10 5 L 0 9 z" fill="#4d9a7a" />
						</marker>
					</defs>

					<rect width="100%" height="100%" fill="url(#cortex-mono-grid)" />

					<g transform={`translate(${pan.x}, ${pan.y}) scale(${zoom})`}>
						{graph.edges.map((edge, idx) => {
							const src = posMap.get(edge.from_id);
							const dst = posMap.get(edge.to_id);
							if (!src || !dst) {
								return null;
							}
							const x1 = Math.round(src.x + src.w / 2);
							const y1 = src.y + src.h;
							const x2 = Math.round(dst.x + dst.w / 2);
							const y2 = dst.y;
							const midY = Math.round((y1 + y2) / 2);
							const active =
								selectedCallId === edge.from_id || selectedCallId === edge.to_id;
							const d = `M ${x1} ${y1} L ${x1} ${midY} L ${x2} ${midY} L ${x2} ${y2 - 2}`;

							const stroke = edge.is_external
								? "#4d9a7a"
								: active
									? "#18181b"
									: "#aeb4c0";
							const marker = edge.is_external
								? "url(#arrow-ext)"
								: active
									? "url(#arrow-int-active)"
									: "url(#arrow-int)";

							return (
								<path
									key={idx}
									d={d}
									fill="none"
									stroke={stroke}
									strokeWidth={active ? 1.6 : 1.15}
									strokeDasharray={edge.is_external ? "4 3" : undefined}
									markerEnd={marker}
								/>
							);
						})}

						{positioned.map(({ node, x, y, w, h }) => {
							const selected = selectedCallId === node.id;
							const borderColor = selected
								? node.is_external
									? "#3d8b6c"
									: "#18181b"
								: node.is_external
									? "#bfe0d0"
									: "#cfd3dc";
							const fillColor = selected
								? node.is_external
									? "#edf7f2"
									: "#f3f4f6"
								: node.is_external
									? "#f7fcf9"
									: "#ffffff";

							return (
								<g
									key={node.id}
									data-call-node="true"
									transform={`translate(${x}, ${y})`}
									onClick={() => onSelectCall(node.id)}
									className="cursor-pointer"
								>
									<rect
										width={w}
										height={h}
										rx={3}
										fill={fillColor}
										stroke={borderColor}
										strokeWidth={selected ? 1.5 : 1}
									/>
									<rect
										x={0}
										y={0}
										width={3}
										height={h}
										rx={1}
										fill={node.is_external ? "#4d9a7a" : "#27272a"}
									/>
									<text
										x={11}
										y={19}
										fill={node.is_external ? "#26604a" : "#111214"}
										fontSize={11.5}
										fontFamily="JetBrains Mono, Consolas, monospace"
										fontWeight={600}
									>
										{node.name.length > 23
											? node.name.slice(0, 22) + "…"
											: node.name}
									</text>
									<text
										x={11}
										y={34}
										fill="#737984"
										fontSize={10}
										fontFamily="JetBrains Mono, Consolas, monospace"
									>
										{node.module}
										{node.target_offset !== null
											? ` +0x${node.target_offset.toString(16)}`
											: ""}
									</text>
									<text
										x={11}
										y={47}
										fill="#525866"
										fontSize={10}
										fontFamily="JetBrains Mono, Consolas, monospace"
									>
										{node.is_external
											? `ret ${node.ret_val !== null ? hexCompact(node.ret_val) : "?"}`
											: `${node.total_steps} steps  ret ${
													node.ret_val !== null ? hexCompact(node.ret_val) : "?"
												}`}
									</text>
								</g>
							);
						})}
					</g>
				</svg>
			)}
		</section>
	);
}
