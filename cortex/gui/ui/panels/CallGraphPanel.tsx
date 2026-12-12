import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { CallCard, CallEdges } from "./graphDrawing";
import { CARD_HEIGHT, CARD_TOP, CARD_WIDTH, graphHome, layoutTree, nodeX, ROW, TREE_LIMIT } from "./graphLayout";
import { useCallRows } from "../state/callRows";
import { useLibraryFolding } from "../state/libraryFolding";
import { FoldLibrariesButton } from "../chrome/FoldLibrariesButton";
import { callDepth, type CallNode } from "../lib/types";
import { RowSource } from "../workbench/ContinuousList";
import { useGraphViewport } from "./useGraphViewport";
import { GraphPaper, GraphZoomControls } from "./GraphViewport";

interface Props {
	source: RowSource<CallNode>;
	selectedCall: CallNode | null;
	fileId?: number;
	tid: number | null;
	demoNodes?: CallNode[];
	onSelectCall: (node: CallNode) => void;
	onControlFlow: (node: CallNode) => void;
}

export function CallGraphPanel({ source: expanded, fileId, tid, demoNodes, selectedCall, onSelectCall, onControlFlow }: Props) {
	const { folded, toggle } = useLibraryFolding(saveAnchor);
	const [anchor, setAnchor] = useState<{ source: typeof expanded; node: CallNode; screenY: number }>();
	const focus = selectedCall ?? (anchor?.source === expanded ? anchor.node : null);
	const { source, location, pending, error: foldError } = useCallRows(expanded, fileId, tid, demoNodes, folded, focus);
	const camera = useGraphViewport();
	const { view, size, setView } = camera;
	const { scale } = view;
	const compact = source.count > 0 && source.count <= TREE_LIMIT;
	const screenRow = ROW * scale;
	const stride = compact ? 1 : Math.min(Math.max(1, source.count), Math.max(1, Math.ceil(Math.max(2, size.height / 400) / screenRow)));
	const visible = Math.max(0, Math.floor(view.y / ROW));
	const start = compact ? 0 : Math.floor(visible / (32 * stride)) * 32 * stride;
	const count = compact ? source.count : size.height && view.y + size.height / scale > 0
		? Math.max(0, Math.min(Math.ceil((source.count - start) / stride), 34 + Math.ceil(size.height / (screenRow * stride)))) : 0;
	const [loaded, setLoaded] = useState<{ source: typeof source; start: number; stride: number; nodes: CallNode[] }>();
	const [error, setError] = useState("");
	useEffect(() => {
		let active = true;
		setError("");
		if (count > 0) void source.load(start, count, stride).then(nodes => {
			if (active) setLoaded({ source, start, stride, nodes });
		}, err => { if (active) setError(String(err)); });
		return () => { active = false; };
	}, [source, start, count, stride]);
	const page = loaded?.source === source && loaded.stride === stride ? loaded : undefined;
	const tree = useMemo(() => compact && page?.nodes.length === source.count ? layoutTree(page.nodes) : undefined, [compact, page, source.count]);
	const worldHeight = tree?.height ?? source.count * ROW;
	const followRows = useRef(false);
	const first = !compact && page ? Math.max(0, Math.floor((view.y / ROW - page.start) / stride)) : 0;
	const end = page ? (compact ? page.nodes.length : Math.max(first, Math.ceil(((view.y + size.height / scale) / ROW - page.start) / stride))) : 0;
	const visibleNodes = useMemo(() => page?.nodes.slice(first, end) ?? [], [page, first, end]);
	const firstOrdinal = (page?.start ?? 0) + first * stride;
	const screenY = ((compact ? 0 : firstOrdinal * ROW) - view.y) * scale;
	const home = useMemo(() => graphHome(size.width, size.height, tree), [size, tree]);
	const previousHome = useRef<{ source: typeof expanded; view: typeof home } | undefined>(undefined);
	useLayoutEffect(() => {
		if (!size.width || !size.height || pending || (compact && !tree)) return;
		const previous = previousHome.current;
		previousHome.current = { source: expanded, view: home };
		setView(v => !previous || previous.source !== expanded || previous.view === v ? home : v);
	}, [expanded, home, size, compact, tree, pending, setView]);
	useEffect(() => { if (selectedCall) setAnchor(undefined); }, [selectedCall]);
	function saveAnchor() {
		if (selectedCall || view === home) {
			setAnchor(undefined);
			return;
		}
		let i = Math.floor(visibleNodes.length / 2);
		if (tree) {
			const cx = view.x + size.width / (2 * scale) - CARD_WIDTH / 2;
			const cy = view.y + size.height / (2 * scale) - CARD_HEIGHT / 2;
			i = tree.points.reduce((best, p, n, points) =>
				Math.hypot(p.x - cx, p.y - cy) < Math.hypot(points[best].x - cx, points[best].y - cy) ? n : best, 0);
		}
		const node = visibleNodes[i];
		setAnchor(node ? { source: expanded, node, screenY: screenY + (tree?.points[i].y ?? i * stride * ROW + CARD_TOP) * scale } : undefined);
	}
	const ordinal = location?.ordinal;
	const depth = location?.depth;
	const anchorY = !selectedCall && anchor?.source === expanded ? anchor.screenY : undefined;
	useLayoutEffect(() => {
		if (ordinal === undefined || depth === undefined || !size.height || !size.width || (compact && !tree)) return;
		const point = tree ? tree.points[ordinal] : { x: nodeX(depth), y: ordinal * ROW + CARD_TOP };
		if (!point) return;
		setView(v => {
			const w = size.width / v.scale, h = size.height / v.scale;
			const x = point.x < v.x || point.x + CARD_WIDTH > v.x + w ? point.x - Math.max(12, (w - CARD_WIDTH) / 2) : v.x;
			const y = anchorY !== undefined ? point.y - anchorY / v.scale :
				point.y < v.y || point.y + CARD_HEIGHT > v.y + h ? point.y - Math.max(12, (h - CARD_HEIGHT) / 2) : v.y;
			return x === v.x && y === v.y ? v : { ...v, x, y };
		});
	}, [ordinal, depth, anchorY, tree, compact, size.height, size.width, setView]);
	useLayoutEffect(() => {
		if (!followRows.current || !visibleNodes.length || page?.start !== start) return;
		followRows.current = false;
		if (compact) return;
		setView(v => {
			const width = size.width / v.scale;
			const xs = visibleNodes.map(node => nodeX(callDepth(node)));
			const middle = xs[Math.floor(xs.length / 2)];
			if (middle >= v.x && middle + CARD_WIDTH <= v.x + width) return v;
			const left = Math.min(...xs), right = Math.max(...xs) + CARD_WIDTH;
			return { ...v, x: right - left <= width ? (left + right - width) / 2 : middle - (width - CARD_WIDTH) / 2 };
		});
	}, [visibleNodes, start, page, compact, size.width, setView]);
	const maxTop = Math.max(0, worldHeight - size.height / scale);
	const thumb = Math.min(size.height, Math.max(24, size.height * (size.height / scale) / Math.max(1, worldHeight)));
	const travel = size.height - thumb;
	const thumbTop = maxTop ? Math.min(1, Math.max(0, view.y / maxTop)) * travel : 0;
	const grip = useRef(0);
	function scrub(y: number) {
		followRows.current = true;
		if (travel > 0) setView(v => ({ ...v, y: Math.min(1, Math.max(0, (y - grip.current) / travel)) * maxTop }));
	}
	function key(e: React.KeyboardEvent) {
		if (e.key === "End") {
			followRows.current = true;
			setView(v => maxTop ? { ...v, y: maxTop } : v);
			e.preventDefault();
			return;
		}
		if (e.key === "Home") followRows.current = false;
		if (["PageUp", "PageDown", "ArrowUp", "ArrowDown"].includes(e.key)) followRows.current = true;
		camera.navigate(e, home);
	}
	return <section className="graph-canvas flex h-full flex-col">
		<header className="panel-tools graph-controls justify-between text-xs">
			<span className="graph-count">{expanded.count.toLocaleString()} calls{folded && (source.count > 0 || expanded.count === 0) ? ` · ${(expanded.count - source.count).toLocaleString()} folded` : ""}{stride > 1 ? " · Overview" : ""}</span>
			<div className="flex items-center gap-2">
				<FoldLibrariesButton folded={folded} onToggle={toggle} />
				<GraphZoomControls camera={camera} onReset={() => setView(home)}/>
			</div>
		</header>
		<div className="select-none relative flex min-h-0 flex-1">
			<GraphPaper camera={camera} label="Call graph" onKeyDown={key} onPanStart={() => { followRows.current = false; }}>
				<svg className="block h-full w-full" aria-label="Function calls">
					<g transform={`translate(${-view.x * scale},${screenY}) scale(${scale})`}>
						{tree ? <path d={tree.edges} fill="none" stroke="var(--md-sys-color-outline)" /> : stride === 1 && <CallEdges nodes={visibleNodes} />}
						{visibleNodes.map((node, i) => stride === 1
							? <CallCard key={node.id} node={node} x={tree?.points[i].x ?? nodeX(callDepth(node))} y={tree?.points[i].y ?? i * ROW + CARD_TOP} selected={!!selectedCall && node.id === location?.id} onSelect={onSelectCall} onFlow={onControlFlow} />
							: <rect key={node.id} x={nodeX(callDepth(node))} y={i * stride * ROW} width={Math.max(2 / scale, CARD_WIDTH)}
								height={Math.max(1 / scale, ROW * stride)} fill={node.is_external ? "var(--color-external)" : "var(--color-call)"} />)}
					</g>
				</svg>
				{!source.count && !pending && !error && !foldError && <p className="graph-empty">No calls in this thread</p>}
				{(error || foldError) && <div role="alert" className="absolute left-2 top-2 text-xs text-error">{error || foldError}</div>}
			</GraphPaper>
			{maxTop > 0 && <div role="scrollbar" aria-label="Call graph position" aria-orientation="vertical" aria-valuemin={0} aria-valuemax={Math.ceil(maxTop)}
				aria-valuenow={Math.round(Math.max(0, Math.min(maxTop, view.y)))} tabIndex={0} onKeyDown={key} className="relative w-3 shrink-0 touch-none scroll-rail"
				onPointerDown={e => {
					if (e.button !== 0 || !e.isPrimary) return;
					e.preventDefault();
					e.currentTarget.focus();
					const y = e.clientY - e.currentTarget.getBoundingClientRect().top;
					grip.current = y >= thumbTop && y <= thumbTop + thumb ? y - thumbTop : thumb / 2;
					e.currentTarget.setPointerCapture(e.pointerId);
					scrub(y);
				}}
				onPointerMove={e => { if (e.currentTarget.hasPointerCapture(e.pointerId)) scrub(e.clientY - e.currentTarget.getBoundingClientRect().top); }}>
				<div className="absolute inset-x-0.5 rounded" style={{ top: thumbTop, height: thumb }} />
			</div>}
		</div>
	</section>;
}
