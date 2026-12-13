import { useState } from "react";
import { ZoomIn, ZoomOut, RotateCcw } from "lucide-react";
import { TimelineLane, type Span } from "./TimelineLane";
import { useCallPanels, useSessionPanel } from "../state/panelContexts";
import { fmt } from "./shared";
import { useReports } from "./Workspace";

export function Timeline({ visible }: { visible: boolean }) {
	const {
		workspace: { session },
	} = useSessionPanel();
	const { activeTid, range, setRange } = useCallPanels();
	const { checked, check, scan, stop, reveal } = useReports();
	const [clock, setClock] = useState<number>();
	const [zoom, setZoom] = useState<{ tid: number; span: Span }>();
	const count = session.threads.find((t) => t.tid === activeTid)?.step_count ?? 0;
	const focused = activeTid !== null && zoom?.tid === activeTid;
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
						Stop · T{scan.tid} {fmt(100 * scan.fraction)}%
					</button>
				)}
				<button
					className="text-action"
					disabled={!range || activeTid === null}
					title="Zoom to selection"
					onClick={() => range && activeTid !== null && setZoom({ tid: activeTid, span: range })}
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
							setZoom({ tid: zoom.tid, span: [Math.max(0, a - (b - a)), Math.min(count, b + (b - a))] });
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
						setRange(undefined);
					}}
				>
					<RotateCcw size={14} />
				</button>
				<button className="text-action" onClick={() => reveal("profiler")}>
					Profile
				</button>
			</div>
			<div className="report-scroll">
				{session.threads
					.filter((t) => t.step_count)
					.map((t) => (
						<TimelineLane
							key={t.tid}
							tid={t.tid}
							active={t.tid === activeTid}
							range={focused && t.tid === activeTid ? zoom.span : [0, t.step_count]}
							time={timed && t.tid === activeTid}
							hz={hz ?? undefined}
							visible={visible}
						/>
					))}
			</div>
		</>
	);
}
