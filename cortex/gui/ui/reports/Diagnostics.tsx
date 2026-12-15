import { Spinner } from "../chrome/Progress";
import { useState } from "react";
import { recordingInfo } from "../lib/recording";
import { useCallPanels, useSessionPanel } from "../state/panelContexts";
import { useReports } from "./Workspace";
import { Export, fmt, Pager, Pending, useReport } from "./shared";

interface Findings {
	boundaries: number;
	segments: number[];
	unfinished: number;
	returns: number[];
	missing: number | null;
	zeros: number[];
	reversed: number | null;
	regressions: number[];
	gaps: number | null;
	discontinuities: number[];
}
const count = (n?: number | null) => (n == null ? "Unknown" : fmt(n));

export function Diagnostics({ visible }: { visible: boolean }) {
	const { activeTid } = useCallPanels();
	return activeTid === null ? null : <Review key={activeTid} tid={activeTid} visible={visible} />;
}
function Review({ tid, visible }: { tid: number; visible: boolean }) {
	const {
		workspace: { session: s, file },
	} = useSessionPanel();
	const { scan, check, stop, jump, checked } = useReports();
	const [offset, setOffset] = useState(0);
	const [section, setSection] = useState(0);
	const { data, error } = useReport<Findings>({ kind: "diagnostics", tid, offset }, visible);
	const c = s.capture,
		a = c?.accounting;
	const { config, dropped, dropDetail } = recordingInfo(s);
	const equal = a && c?.written_bytes != null ? a.produced_bytes === c.written_bytes : undefined;
	const summary = [
		[
			"Recording",
			c?.integrity ?? "unknown",
			c?.subset ? "Subset of a " + c.subset.source_integrity + " source" : "Capture status is separate from index validity.",
		],
		[
			"Loaded structure",
			file?.archiveVersion ? "ATR v" + file.archiveVersion : "KTR v" + s.version,
			"Index loaded. This is not a content checksum.",
		],
		[
			"Produced / written",
			equal === undefined ? "Unknown" : equal ? "Match" : "Mismatch",
			count(a?.produced_bytes) + " / " + count(c?.written_bytes) + " bytes",
		],
		...config,
		["Dropped records", dropped, dropDetail],
		["Dropped snapshots", count(c?.dropped_snap), "Earlier byte values can be unknown."],
		["Slot failures", count(a?.slot_failures), "Failed reservations can leave gaps."],
		["Record errors", count(a?.record_errors), "Capture may have ended prematurely."],
		["Loop breaks", count(a?.loop_breaks), "Loop counts can be incomplete."],
	];
	const groups = data && [
		{
			title: "Segments",
			count: data.boundaries,
			items: data.segments,
			detail: "Start of each independent segment, including routine invocation boundaries.",
		},
		{
			title: "Unconfirmed exits",
			count: data.unfinished,
			items: data.returns,
			detail: "Last recorded steps of internal calls with no return or unwind evidence. This alone does not prove data loss.",
		},
		{
			title: "Discontinuities",
			count: data.gaps,
			items: data.discontinuities,
			detail: "Gap, atomic skip or loop break. State may reset here.",
		},
		{
			title: "Missing timestamps",
			count: data.missing,
			items: data.zeros,
			detail: "Zero timestamps. Time mode is unavailable if any are found.",
		},
		{
			title: "Clock regressions",
			count: data.reversed,
			items: data.regressions,
			detail: "Timestamp precedes its neighbor. Use step order for this thread.",
		},
	];
	const selected = groups?.[section];
	return (
		<>
			<div className="report-tools">
				<strong>T{tid}</strong>
				{scan ? (
					<>
						<md-linear-progress aria-label="Timestamp scan" value={scan.fraction} max={1} />
						<button className="text-action" onClick={stop}>
							<Spinner/>Stop · T{scan.tid} {fmt(100 * scan.fraction)}%
						</button>
					</>
				) : tid in checked ? (
					<span>Timestamp scan complete</span>
				) : (
					<button className="text-action" onClick={() => void check(tid)}>
						Scan timestamps &amp; gaps
					</button>
				)}
				<Export
					name="diagnostics"
					rows={[
						...summary,
						...(groups ?? []).map((g) => [g.title, g.count === null ? "Not scanned" : fmt(g.count), g.detail]),
					].map(([check, result, detail]) => ({ check, result, detail }))}
				/>
			</div>
			<div className="report-scroll">
				<details className="record-summary" open>
					<summary>File integrity · {c?.integrity ?? "unknown"}</summary>
					<dl>
						{summary.map(([label, value, detail]) => (
							<div key={label}>
								<dt>{label}</dt>
								<dd>{value}</dd>
								<small>{detail}</small>
							</div>
						))}
					</dl>
				</details>
				{!selected ? (
					<Pending error={error} />
				) : (
					<>
						<div className="report-tools">
							{groups?.map((g, i) => (
								<button
									key={g.title}
									aria-pressed={i === section}
									className="text-action"
									onClick={() => {
										setSection(i);
										setOffset(0);
									}}
								>
									{g.title} · {g.count === null ? "Not scanned" : fmt(g.count)}
								</button>
							))}
						</div>
						<div className="report-tools">
							<span>{selected.detail}</span>
							{!!selected.count && <Pager offset={offset} count={selected.count} change={setOffset} />}
						</div>
						<div className="report-tools" key={section + "/" + offset}>
							{selected.items.map((step, i) => (
								<button className="text-action" key={i} onClick={() => jump(tid, step)}>
									#{fmt(step)}
								</button>
							))}
						</div>
					</>
				)}
			</div>
		</>
	);
}
