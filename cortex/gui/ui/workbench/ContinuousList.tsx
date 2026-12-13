import { KeyboardEvent, ReactNode, Ref, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ScrollRail } from "./ScrollRail";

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
	resumeKey?: string;
	alignRevealToTop?: boolean;
	source: RowSource<T>;
	rowHeight: number;
	fitWidth?: boolean;
	reveal?: number;
	label: string;
	render: (row: T, ordinal: number, first: number) => ReactNode;
	onKey?: (event: KeyboardEvent<HTMLDivElement>) => void;
}

export function ContinuousList<T>({ ref, source, rowHeight, reveal, revealKey, resumeKey, alignRevealToTop = false, label, render, onKey, fitWidth }: Props<T>) {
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
	const restored = useRef<string | undefined>(undefined);
	const navigation = useRef<{ source: RowSource<T>; reveal?: number; key?: number } | null>(null);
	useLayoutEffect(() => {
		if (!height) return;
		const previous = navigation.current;
		if (previous?.source === source && previous.reveal === reveal && previous.key === revealKey) {
			setPosition(p => Math.min(p, max));
			return;
		}
		navigation.current = { source, reveal, key: revealKey };
		if (resumeKey && source.count && restored.current !== resumeKey) {
			restored.current = resumeKey;
			try {
				const saved = JSON.parse(localStorage.getItem(resumeKey) ?? "null");
				if (saved && saved.reveal === reveal && saved.count === source.count && Number.isFinite(saved.top)) {
					scroll(saved.top);
					return;
				}
			} catch { /* Ignore invalid scroll state. */ }
		}
		setPosition(p => {
			const current = previous?.source === source ? Math.min(p, max) : 0;
			if (reveal === undefined || reveal < 0 || reveal >= source.count) return current;
			const target = reveal * rowHeight;
			if (alignRevealToTop || target < current) return Math.min(target, max);
			if (target + rowHeight > current + height) return target + rowHeight - height;
			return current;
		});
	}, [source, reveal, revealKey, rowHeight, height, max, alignRevealToTop, resumeKey, scroll]);
	useEffect(() => {
		if (!resumeKey || !height || !source.count) return;
		const save = () => {
			try { localStorage.setItem(resumeKey, JSON.stringify({reveal, top, count: source.count})); }
			catch { /* Scroll restoration is optional. */ }
		};
		const timer = setTimeout(save, 180);
		window.addEventListener("pagehide",save);
		return () => { clearTimeout(timer); window.removeEventListener("pagehide",save); };
	}, [resumeKey, height, source.count, reveal, top]);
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
		const el = viewport.current!.parentElement!;
		function wheel(event: WheelEvent) {
			if (!event.deltaY || event.shiftKey || event.ctrlKey) return;
			event.preventDefault();
			const unit = event.deltaMode === 1 ? rowHeight : event.deltaMode === 2 ? height : 1;
			setPosition((p) => Math.max(0, Math.min(max, p + event.deltaY * unit)));
		}
		el.addEventListener("wheel", wheel, { passive: false });
		return () => el.removeEventListener("wheel", wheel);
	}, [max, height, rowHeight]);
	const available = loaded?.source === source ? loaded : null;
	useImperativeHandle(ref, () => ({
		firstVisibleRow: () => available?.rows[first - available.start],
		rowAt: ordinal => available?.rows[ordinal - available.start],
	}), [available, first]);
	const firstRendered = Math.max(first, available?.start ?? first);
	const items = useMemo(() => {
		const visible: ReactNode[] = [];
		if (!available) return visible;
		const end = Math.min(first + visibleCount, available.start + available.rows.length);
		for (let index = firstRendered; index < end; index++) {
			visible.push(<div role="listitem" aria-posinset={index + 1} aria-setsize={source.count} key={index} style={{ height: rowHeight }}>
				{render(available.rows[index - available.start], index, first)}
			</div>);
		}
		return visible;
	}, [available, first, firstRendered, visibleCount, rowHeight, source.count, render]);
	function keys(e: KeyboardEvent<HTMLDivElement>) {
		if (e.currentTarget === viewport.current) onKey?.(e);
		if (e.defaultPrevented) return;
		const targets: Record<string, number> = { Home: 0, End: max, PageUp: top - height, PageDown: top + height, ArrowUp: top - rowHeight, ArrowDown: top + rowHeight };
		if (e.key in targets) { e.preventDefault(); scroll(targets[e.key]); }
	}
	return <div className="relative flex min-h-0 flex-1">
		<div role="list" aria-label={label} ref={viewport} tabIndex={0} onKeyDown={keys} className="relative min-w-0 flex-1 select-text overflow-x-auto overflow-y-hidden outline-none">
			{available && <div className={`list-content ${fitWidth ? "w-full" : "min-w-full w-max"}`} style={{ transform: `translateY(${(items.length ? firstRendered * rowHeight - top : 0)}px)` }}>{items}</div>}
			{error && <div role="alert" className="p-3 text-xs text-error">{error}</div>}
		</div>
		{height > 0 && max > 0 && <ScrollRail label={label} height={height} fraction={height / (max + height)} position={top / max}
			value={Math.round(top)} max={max} onKeyDown={keys} onScrub={fraction => scroll(fraction * max)} />}
	</div>;
}
