import { KeyboardEvent, ReactNode, Ref, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";

export interface RowSource<T> {
	count: number;
	load: (start: number, count: number, stride?: number) => Promise<T[]>;
}

export interface ListHandle<T> {
	firstVisibleRow: () => T | undefined;
	rowAt: (ordinal: number) => T | undefined;
}

interface Props<T> {
	ref?: Ref<ListHandle<T>>;
	revealKey?: number;
	alignRevealToTop?: boolean;
	source: RowSource<T>;
	rowHeight: number;
	fitWidth?: boolean;
	reveal?: number;
	label: string;
	render: (row: T, ordinal: number, first: number) => ReactNode;
	onKey?: (event: KeyboardEvent<HTMLDivElement>) => void;
}

export function ContinuousList<T>({ ref, source, rowHeight, reveal, revealKey, alignRevealToTop = false, label, render, onKey, fitWidth }: Props<T>) {
	const viewport = useRef<HTMLDivElement>(null);
	const [height, setHeight] = useState(0);
	const [position, setPosition] = useState(0);
	const [loaded, setLoaded] = useState<{ source: RowSource<T>; start: number; rows: T[] }>();
	const [error, setError] = useState("");
	useLayoutEffect(() => {
		const el = viewport.current!;
		const observe = new ResizeObserver(() => setHeight(el.clientHeight));
		observe.observe(el);
		return () => observe.disconnect();
	}, []);
	const max = Math.max(0, source.count * rowHeight - height);
	const top = Math.min(position, max);
	const first = Math.floor(top / rowHeight);
	const visibleCount = Math.ceil(height / rowHeight) + 1;
	const block = Math.floor(first / 128) * 128;
	const start = Math.max(0, block - 32);
	const length = Math.min(source.count, block + 128 + Math.ceil(visibleCount / 16) * 16 + 32) - start;
	const scroll = useCallback((n: number) => setPosition(Math.max(0, Math.min(n, max))), [max]);
	const navigation = useRef<{ source: RowSource<T>; reveal?: number; key?: number } | null>(null);
	useLayoutEffect(() => {
		if (!height) return;
		const previous = navigation.current;
		if (previous?.source === source && previous.reveal === reveal && previous.key === revealKey) return;
		navigation.current = { source, reveal, key: revealKey };
		setPosition(p => {
			const current = previous?.source === source ? p : 0;
			if (reveal === undefined || reveal < 0 || reveal >= source.count) return current;
			const target = reveal * rowHeight;
			if (alignRevealToTop || target < current) return Math.min(target, max);
			if (target + rowHeight > current + height) return target + rowHeight - height;
			return current;
		});
	}, [source, reveal, revealKey, rowHeight, height, max, alignRevealToTop]);
	const ready = height > 0;
	useEffect(() => {
		let active = true;
		setError("");
		if (length > 0 && ready) {
			void source.load(start, length).then((rows) => {
				if (active) setLoaded({ source, start, rows });
			}, (err) => { if (active) setError(String(err)); });
		}
		return () => { active = false; };
	}, [source, start, length, ready]);
	useEffect(() => {
		const el = viewport.current!;
		function wheel(event: WheelEvent) {
			if (!event.deltaY || event.shiftKey || event.ctrlKey) return;
			event.preventDefault();
			const unit = event.deltaMode === 1 ? rowHeight : event.deltaMode === 2 ? height : 1;
			setPosition((p) => Math.max(0, Math.min(max, p + event.deltaY * unit)));
		}
		el.addEventListener("wheel", wheel, { passive: false });
		return () => el.removeEventListener("wheel", wheel);
	}, [max, height, rowHeight]);
	const thumb = Math.min(height, Math.max(24, height * height / Math.max(1, source.count * rowHeight)));
	const travel = height - thumb;
	const thumbTop = max > 0 ? top / max * travel : 0;
	const grip = useRef(0);
	const available = loaded?.source === source ? loaded : null;
	useImperativeHandle(ref, () => ({
		firstVisibleRow: () => available?.rows[first - available.start],
		rowAt: ordinal => available?.rows[ordinal - available.start],
	}), [available, first]);
	const firstRendered = available ? Math.max(first, available.start) : first;
	const items = available ? available.rows.flatMap((row, i) => {
		const index = available.start + i;
		if (index < first || index >= first + visibleCount) return [];
		return [<div role="listitem" aria-posinset={index + 1} aria-setsize={source.count} key={index} style={{ height: rowHeight }}>{render(row, index, first)}</div>];
	}) : [];
	function keys(e: KeyboardEvent<HTMLDivElement>) {
		onKey?.(e);
		if (e.defaultPrevented) return;
		const targets: Record<string, number> = { Home: 0, End: max, PageUp: top - height, PageDown: top + height, ArrowUp: top - rowHeight, ArrowDown: top + rowHeight };
		if (e.key in targets) { e.preventDefault(); scroll(targets[e.key]); }
	}
	return <div className="relative flex min-h-0 flex-1">
		<div role="list" aria-label={label} ref={viewport} tabIndex={0} onKeyDown={keys} className="relative min-w-0 flex-1 select-text overflow-x-auto overflow-y-hidden outline-none">
			{available && <div className={`list-content ${fitWidth ? "w-full" : "min-w-full w-max"}`} style={{ transform: `translateY(${(items.length ? firstRendered * rowHeight - top : 0)}px)` }}>{items}</div>}
			{error && <div role="alert" className="p-3 text-xs text-error">{error}</div>}
		</div>
		{max > 0 && <div role="scrollbar" aria-label={label} aria-orientation="vertical" aria-valuemin={0} aria-valuemax={source.count - 1} aria-valuenow={first}
			tabIndex={0} onKeyDown={keys} className="relative w-3 shrink-0 touch-none select-none scroll-rail"
			onPointerDown={(e) => {
				if (e.button !== 0 || !e.isPrimary) return;
				e.preventDefault();
				e.currentTarget.focus({ preventScroll: true });
				const y = e.clientY - e.currentTarget.getBoundingClientRect().top;
				grip.current = y >= thumbTop && y <= thumbTop + thumb ? y - thumbTop : thumb / 2;
				e.currentTarget.setPointerCapture(e.pointerId);
				if (travel > 0) scroll((y - grip.current) / travel * max);
			}}
			onPointerMove={(e) => {
				if (travel && e.currentTarget.hasPointerCapture(e.pointerId)) scroll((e.clientY - e.currentTarget.getBoundingClientRect().top - grip.current) / travel * max);
			}}>
			<div className="absolute inset-x-0.5 rounded" style={{ top: thumbTop, height: thumb }} />
		</div>}
	</div>;
}
