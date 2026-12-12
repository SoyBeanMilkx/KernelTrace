import { LocateFixed, Minus, Plus } from "lucide-react";
import type { KeyboardEventHandler, ReactNode } from "react";
import type { useGraphViewport } from "./useGraphViewport";

type Camera = ReturnType<typeof useGraphViewport>;

export function GraphZoomControls({ camera, onReset }: { camera: Camera; onReset: () => void }) {
	const percent = camera.view.scale * 100;
	const label = percent < 1 ? Number(percent.toPrecision(2)).toString() : Math.round(percent).toLocaleString();
	return <>
		<md-icon-button aria-label="Reset graph view" title="Reset graph view (Home)" onClick={onReset}><LocateFixed size={14} /></md-icon-button>
		<div className="graph-zoom">
			<md-icon-button aria-label="Zoom out" title="Zoom out" onClick={() => camera.zoom(1 / 1.25)}><Minus size={14} /></md-icon-button>
			<button type="button" className="text-action font-mono-code" title="Reset zoom to 100%" onClick={() => camera.zoom(1 / camera.view.scale)}>{label}%</button>
			<md-icon-button aria-label="Zoom in" title="Zoom in" onClick={() => camera.zoom(1.25)}><Plus size={14} /></md-icon-button>
		</div>
	</>;
}

export function GraphPaper({ camera, label, onKeyDown, onPanStart, children }: {
	camera: Camera; label: string; onKeyDown: KeyboardEventHandler<HTMLDivElement>; onPanStart?: () => void; children: ReactNode;
}) {
	const { x, y, scale } = camera.view;
	return <div ref={camera.surface} tabIndex={0} role="region" aria-label={label}
		aria-description="Drag to pan. Scroll or pinch to zoom. Home resets the view."
		style={{ backgroundPosition: `${(-x * scale) % 20}px ${(-y * scale) % 20}px` }}
		className={`graph-canvas graph-paper relative min-h-0 min-w-0 flex-1 touch-none select-none overflow-hidden outline-none ${camera.dragging ? "cursor-grabbing" : "cursor-grab"}`}
		onPointerDown={e => { onPanStart?.(); camera.pointerDown(e); }} onPointerMove={camera.pointerMove}
		onPointerUp={camera.pointerUp} onPointerCancel={camera.pointerUp} onKeyDown={onKeyDown}
		onClickCapture={e => { if (camera.moved.current && e.detail) { e.preventDefault(); e.stopPropagation(); } }}>
		{children}
	</div>;
}
