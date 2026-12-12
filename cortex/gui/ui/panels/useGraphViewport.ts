import { PointerEvent as ReactPointerEvent, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

type Point = { x: number; y: number };
interface View extends Point { scale: number }

export const INITIAL_VIEW: View = { x: 0, y: 0, scale: 1 };

function zoomAt(view: View, at: Point, scale: number): View {
	if (!Number.isFinite(scale) || scale <= 0) return view;
	const x = view.x + at.x / view.scale - at.x / scale;
	const y = view.y + at.y / view.scale - at.y / scale;
	return Number.isFinite(x) && Number.isFinite(y) ? { x, y, scale } : view;
}

export function useGraphViewport() {
	const surface = useRef<HTMLDivElement>(null);
	const [view, setView] = useState(INITIAL_VIEW);
	const [size, setSize] = useState({ width: 0, height: 0 });
	const [dragging, setDragging] = useState(false);
	const drag = useRef<{ id: number; start: Point; last: Point } | null>(null);
	const moved = useRef(false);
	useLayoutEffect(() => {
		const el = surface.current!;
		const observer = new ResizeObserver(() => setSize({ width: el.clientWidth, height: el.clientHeight }));
		observer.observe(el);
		return () => observer.disconnect();
	}, []);
	const pan = useCallback((dx: number, dy: number) => {
		setView(v => ({ ...v, x: v.x + dx / v.scale, y: v.y + dy / v.scale }));
	}, []);
	const zoom = useCallback((factor: number, point?: Point) => {
		const el = surface.current!;
		const at = point ?? { x: el.clientWidth / 2, y: el.clientHeight / 2 };
		setView(v => zoomAt(v, at, v.scale * factor));
	}, []);
	useEffect(() => {
		const el = surface.current!;
		let gestureScale = 0;
		function point(x: number, y: number) {
			const bounds = el.getBoundingClientRect();
			return { x: x - bounds.left, y: y - bounds.top };
		}
		function wheel(e: WheelEvent) {
			e.preventDefault();
			if (gestureScale) return;
			const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? el.clientHeight : 1;
			if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
				pan((e.deltaX || e.deltaY) * unit, e.shiftKey ? 0 : e.deltaY * unit);
			} else {
				zoom(Math.exp(-e.deltaY * unit * (e.ctrlKey ? .01 : .002)), point(e.clientX, e.clientY));
			}
		}
		type Gesture = MouseEvent & { scale: number };
		function gesture(e: Event) {
			e.preventDefault();
			const g = e as Gesture;
			if (e.type === "gesturestart") gestureScale = 1;
			else if (e.type === "gestureend") gestureScale = 0;
			else if (gestureScale && g.scale > 0) {
				zoom(g.scale / gestureScale, point(g.clientX, g.clientY));
				gestureScale = g.scale;
			}
		}
		el.addEventListener("wheel", wheel, { passive: false });
		const gestures = ["gesturestart", "gesturechange", "gestureend"];
		for (const type of gestures) el.addEventListener(type, gesture, { passive: false });
		return () => {
			el.removeEventListener("wheel", wheel);
			for (const type of gestures) el.removeEventListener(type, gesture);
		};
	}, [pan, zoom]);
	function pointerDown(e: ReactPointerEvent<HTMLDivElement>) {
		if (!e.isPrimary || (e.button !== 0 && e.button !== 1)) return;
		moved.current = false;
		const point = { x: e.clientX, y: e.clientY };
		drag.current = { id: e.pointerId, start: point, last: point };
		(e.target as Element).setPointerCapture(e.pointerId);
		if (e.button === 1) e.preventDefault();
	}
	function pointerMove(e: ReactPointerEvent<HTMLDivElement>) {
		const d = drag.current;
		if (!d || d.id !== e.pointerId) return;
		if (!moved.current) {
			if (Math.hypot(e.clientX - d.start.x, e.clientY - d.start.y) < 3) return;
			moved.current = true;
			setDragging(true);
			e.currentTarget.setPointerCapture(e.pointerId);
		}
		pan(d.last.x - e.clientX, d.last.y - e.clientY);
		d.last = { x: e.clientX, y: e.clientY };
	}
	function pointerUp(e: ReactPointerEvent<HTMLDivElement>) {
		if (drag.current?.id !== e.pointerId) return;
		drag.current = null;
		setDragging(false);
	}
	function navigate(e: React.KeyboardEvent, home: View) {
		switch (e.key) {
			case "Home": setView(home); break;
			case "+": case "=": zoom(1.25); break;
			case "-": zoom(1 / 1.25); break;
			case "ArrowLeft": pan(-40, 0); break;
			case "ArrowRight": pan(40, 0); break;
			case "ArrowUp": pan(0, -40); break;
			case "ArrowDown": pan(0, 40); break;
			case "PageUp": pan(0, -size.height); break;
			case "PageDown": pan(0, size.height); break;
			default: return;
		}
		e.preventDefault();
	}
	return { surface, size, view, setView, zoom, navigate, dragging, moved, pointerDown, pointerMove, pointerUp };
}
