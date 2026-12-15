import { Spinner } from "../chrome/Progress";
import { observeElementRect, useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ZoomIn, ZoomOut, RotateCcw } from "lucide-react";
import { TimelineLane, type Span } from "./TimelineLane";
import { useCallPanels, useSessionPanel } from "../state/panelContexts";
import { fmt } from "./shared";
import { useReports } from "./Workspace";

export function Timeline({ visible }: { visible: boolean }) {
	const {
		workspace: { session },
	} = useSessionPanel();
	const { activeTid, selection: range, setSelection, invocationRange } = useCallPanels();
	const { checked, check, scan, stop, reveal } = useReports();
	const [clock, setClock] = useState<number>();
	const [zoom, setZoom] = useState<{ tid: number; span: Span; invocation?: Span }>();
	const viewport = useRef<HTMLDivElement>(null);
	const threads = useMemo(() => session.threads.filter(t => t.step_count && (!invocationRange || t.tid === activeTid)),
		[session.threads, activeTid, invocationRange]);
	const index = threads.findIndex(t => t.tid === activeTid);
	const count = threads[index]?.step_count ?? 0;
	const [laneHeight, setLaneHeight] = useState(90);
	const revealed = useRef<number | undefined>(undefined);
	const keyForLane = useCallback((i: number) => threads[i].tid, [threads]);
	const rows = useVirtualizer({
		count: threads.length,
		getScrollElement: () => viewport.current,
		getItemKey: keyForLane,
		estimateSize: () => laneHeight,
		initialOffset: Math.max(0, index) * laneHeight,
		overscan: 2,
		observeElementRect: (instance, notify) => observeElementRect(instance, rect => {
			if (!rect.height) return;
			const view = instance.scrollElement;
			if (view) setLaneHeight(parseFloat(getComputedStyle(view).getPropertyValue("--lane-height")));
			notify(rect);
		}),
	});
	useLayoutEffect(() => { rows.measure(); }, [rows, laneHeight]);
	useLayoutEffect(() => {
		if (!visible || index < 0) return;
		const view = viewport.current!;
		function restore() {
			if (revealed.current === index) {
				view.scrollTop = rows.scrollOffset ?? 0;
			} else {
				revealed.current = index;
				rows.scrollToIndex(index, { align: "auto" });
			}
		}
		if (view.clientHeight) return restore();
		const frame = requestAnimationFrame(restore);
		return () => cancelAnimationFrame(frame);
	}, [visible, rows, index, laneHeight]);
	const focused = activeTid !== null && zoom?.tid === activeTid && zoom.invocation === invocationRange;
	const hz = session.meta?.cntfrq ?? session.capture?.subset?.cntfrq;
	const timed = activeTid !== null && clock === activeTid;
	return (
		<>
			<div className="report-tools">
				<div className="segments">
					<button aria-pressed={!timed} onClick={() => setClock(undefined)}>
						Steps
					</button>
					{activeTid !== null && activeTid in checked ? (
						checked[activeTid] ? (
							<button aria-pressed={timed} onClick={() => setClock(activeTid)}>
								Time
							</button>
						) : (
							<button title="View timestamp issues" onClick={() => reveal("diagnostics")}>
								Clock unavailable
							</button>
						)
					) : (
						<button
							disabled={activeTid === null || !!scan}
							title="Scan this thread once to validate its clock"
							onClick={() => activeTid !== null && void check(activeTid)}
						>
							Check timestamps
						</button>
					)}
				</div>
				{scan && (
					<button className="text-action" onClick={stop}>
						<Spinner/>Stop · T{scan.tid} {fmt(100 * scan.fraction)}%
					</button>
				)}
				<button
					className="text-action"
					disabled={!range || activeTid === null}
					title="Zoom to selection"
					onClick={() => range && activeTid !== null && setZoom({ tid: activeTid, span: range, invocation: invocationRange })}
				>
					<ZoomIn size={15} /> Selection
				</button>
				<button
					className="text-action"
					disabled={!focused}
					title="Zoom out"
					onClick={() => {
						if (focused) {
							const [a, b] = zoom.span;
							setZoom({ ...zoom, span: [Math.max(invocationRange?.[0] ?? 0, a - (b - a)), Math.min(invocationRange?.[1] ?? count, b + (b - a))] });
						}
					}}
				>
					<ZoomOut size={15} />
				</button>
				<button
					className="text-action"
					disabled={!focused && !range}
					title="Reset zoom and selection"
					onClick={() => {
						setZoom(undefined);
						setSelection(undefined);
					}}
				>
					<RotateCcw size={14} />
				</button>
				<button className="text-action" onClick={() => reveal("profiler")}>
					Profile
				</button>
			</div>
			<div className="report-scroll timeline-scroll" ref={viewport} role="list" aria-label="Thread timelines">
				<div className="relative" style={{ height: rows.getTotalSize() }}>
					{rows.getVirtualItems().map(item => {
						const t = threads[item.index];
						const active = t.tid === activeTid;
						return <div className="absolute inset-x-0 top-0" key={t.tid} role="listitem"
							aria-setsize={threads.length} aria-posinset={item.index + 1}
							style={{ transform: "translateY(" + item.start + "px)", height: item.size }}>
							<TimelineLane tid={t.tid} active={active}
								range={focused && active ? zoom.span : invocationRange ?? [0, t.step_count]}
								time={timed && active} hz={hz ?? undefined} visible={visible} />
						</div>;
					})}
				</div>
			</div>
		</>
	);
}
