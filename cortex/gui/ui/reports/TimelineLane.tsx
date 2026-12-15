import { useMemo, useRef, useState, type PointerEvent } from "react";
import { useNotebook } from "../analysis/Notebook";
import { useCallPanels, useInstruction } from "../state/panelContexts";
import { fmt, Pending, useReport } from "./shared";
import { useReports } from "./Workspace";

interface Bin {
	start: number;
	end: number;
	calls: number;
	memory: number;
	depth: number;
	boundaries: number;
	gap: boolean;
}
interface Series {
	bins: Bin[];
	ticks: string | null;
}
const tracks = ["calls", "memory", "depth"] as const;
export type Span = [number, number];

export function TimelineLane({
	tid,
	active,
	range,
	time,
	hz,
	visible,
}: {
	tid: number;
	active: boolean;
	range: Span;
	time: boolean;
	hz?: number;
	visible: boolean;
}) {
	const { selectRange, jump } = useReports();
	const { selection, setActiveTid } = useCallPanels();
	const { selectedStep } = useInstruction(active);
	const { marks } = useNotebook();
	const { data, error } = useReport<Series>({ kind: "timeline", tid, range, time, bins: 360 }, visible);
	const [hover, setHover] = useState<number>();
	const [drag, setDrag] = useState<Span>();
	const anchor = useRef<number | null>(null);
	const plots = useMemo(
		() =>
			data &&
			tracks.map((key) => {
				const max = Math.max(1, ...data.bins.map((b) => b[key]));
				return data.bins.map((b, i) => "M" + i + " 22v-" + ((22 * b[key]) / max).toFixed(2)).join("");
			}),
		[data]
	);
	if (!data || !plots) return <Pending error={error} />;
	const { bins, ticks } = data;
	const at = (e: PointerEvent) => {
		const box = e.currentTarget.getBoundingClientRect();
		return Math.max(0, Math.min(bins.length - 1, Math.floor(((e.clientX - box.left) * bins.length) / box.width)));
	};
	const pos = (step: number) => {
		const i = bins.findIndex((b) => b.end > step);
		if (i < 0) return 100;
		const b = bins[i];
		return (100 * (i + Math.max(0, (step - b.start) / Math.max(1, b.end - b.start)))) / bins.length;
	};
	const span = drag ?? (active ? selection : undefined);
	const info = hover === undefined ? undefined : bins[hover];
	const duration = ticks ? (hz ? fmt((1000 * Number(ticks)) / hz) + " ms" : fmt(Number(ticks)) + " ticks") : "";
	const summary = info
		? info.start === info.end
			? "No samples"
			: [
					`#${fmt(info.start)}–${fmt(info.end - 1)}`,
					`${fmt(info.calls)} calls`,
					`${fmt(info.memory)} memory rows`,
					`depth ${fmt(info.depth)}`,
					`${info.boundaries} boundaries`,
					info.gap && "discontinuity",
				]
					.filter(Boolean)
					.join(" · ")
		: `#${fmt(range[0])} – ${fmt(range[1] - 1)}  ${duration} · Drag to select · Double-click to jump`;
	const bookmarks = new Set(
		marks.filter((m) => m.tid === tid && m.bookmark && m.step >= range[0] && m.step < range[1]).map((m) => pos(m.step).toFixed(2))
	);
	return (
		<div className="timeline-lane" data-active={active}>
			<button className="text-action" onClick={() => setActiveTid(tid)}>
				T{tid}
			</button>
			<span className="timeline-info" title={summary}>{summary}</span>
			<div className="timeline-labels">
				<span>Calls</span>
				<span>Memory</span>
				<span>Depth</span>
			</div>
			<div
				className="timeline-plot"
				onPointerDown={(e) => {
					if (e.button !== 0) return;
					e.currentTarget.setPointerCapture(e.pointerId);
					anchor.current = at(e);
				}}
				onPointerMove={(e) => {
					const i = at(e);
					setHover(i);
					const a = anchor.current;
					if (a !== null) setDrag([bins[Math.min(i, a)].start, bins[Math.max(i, a)].end]);
				}}
				onPointerUp={(e) => {
					const a = anchor.current,
						i = at(e);
					if (a !== null && a !== i) selectRange(tid, bins[Math.min(i, a)].start, bins[Math.max(i, a)].end);
					anchor.current = null;
					setDrag(undefined);
				}}
				onLostPointerCapture={() => {
					anchor.current = null;
					setDrag(undefined);
				}}
				onPointerLeave={() => setHover(undefined)}
				onDoubleClick={(e) => {
					const box = e.currentTarget.getBoundingClientRect();
					const x = Math.max(0, Math.min(bins.length - 0.00001, ((e.clientX - box.left) / box.width) * bins.length));
					const b = bins[Math.floor(x)];
					if (b.start < b.end) jump(tid, b.start + Math.floor((b.end - b.start) * (x % 1)));
				}}
			>
				{plots.map((path, i) => (
					<svg key={i} viewBox={"-0.5 0 " + bins.length + " 22"} preserveAspectRatio="none">
						<path d={path} />
					</svg>
				))}
				{bins.map(
					(b, i) =>
						b.boundaries > 0 && (
							<i
								className={b.gap ? "lane-gap" : "lane-boundary"}
								key={i}
								title={b.gap ? "Discontinuity" : "Recording segment"}
								style={{ left: (100 * i) / bins.length + "%" }}
							/>
						)
				)}
				{Array.from(bookmarks, (v) => (
					<i className="lane-mark" key={v} title="Bookmark" style={{ left: v + "%" }} />
				))}
				{active && selectedStep >= range[0] && selectedStep < range[1] && (
					<i className="lane-current" style={{ left: pos(selectedStep) + "%" }} />
				)}
				{span && <span className="lane-selection" style={{ left: pos(span[0]) + "%", width: pos(span[1]) - pos(span[0]) + "%" }} />}
			</div>
		</div>
	);
}
