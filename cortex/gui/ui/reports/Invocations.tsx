import { useState } from "react";
import { useNotebook } from "../analysis/Notebook";
import { InstanceTable } from "./InstanceTable";
import { useCallPanels } from "../state/panelContexts";
import type { CallNode } from "../lib/types";
import { PairView } from "./PairView";
import { Export, fmt, Pager, Pending, useReport } from "./shared";
import { useReports, type Location } from "./Workspace";

interface Instance {
	at: Location;
	start: number;
	own: number;
	total: number;
	children: number;
	full: boolean;
}
interface Edge {
	first: Location;
	name: string;
	calls: number;
	steps: number;
}
export interface Page {
	outlier_above: number | null;
	count: number;
	rows: Instance[];
	histogram: [number, number][];
	callers: Edge[];
	callees: Edge[];
}
const views = ["Calls", "Callers", "Callees"] as const;

export function Invocations({ visible }: { visible: boolean }) {
	const { target, reveal, allThreads } = useReports();
	const { selectedCall, range, invocation, activeTid } = useCallPanels();
	const node = invocation && target?.tid !== activeTid ? selectedCall : target ?? selectedCall;
	if (!node)
		return (
			<div className="cfg-empty graph-paper">
				<strong>No function selected</strong>
				<button className="text-action" onClick={() => reveal("profiler")}>
					Choose a function in Profiler
				</button>
			</div>
		);
	return <Instances key={JSON.stringify([node.tid, node.target_va, range, allThreads])} node={node} visible={visible} />;
}

function Instances({ node, visible }: { node: CallNode; visible: boolean }) {
	const { id, load, baseline, candidate, setCandidate, compare, setBaseline, allThreads } = useReports();
	const { activeTid, range } = useCallPanels();
	const { name } = useNotebook();
	const [view, setView] = useState<(typeof views)[number]>("Calls");
	const [ordered, setOrdered] = useState(false);
	const [all, setAll] = useState(allThreads);
	const [offset, setOffset] = useState(0);
	const scoped = node.tid === activeTid ? range : undefined;
	const scope = { tid: all && !scoped ? null : node.tid, range: scoped };
	const focus = { tid: node.tid, id: node.id };
	const { data, error } = useReport<Page>({ kind: "instances", scope, focus, ordered, offset }, visible);
	const base = baseline?.target_va === node.target_va ? baseline : undefined;
	const edges = view === "Callers" ? data?.callers : data?.callees;
	const contribution = edges?.reduce((s, e) => s + e.steps, 0) ?? 0;
	const maximum = Math.max(1, ...(data?.histogram.map((h) => h[1]) ?? []));
	const rows = data?.rows.map(({ at, ...r }) => ({ tid: at.tid, call: at.id, ...r })) ?? [];
	return (
		<>
			<div className="report-tools">
				<strong title={node.module}>{name(node)}</strong>
				<div className="segments">
					{views.map((v) => (
						<button key={v} aria-pressed={view === v} onClick={() => setView(v)}>
							{v}
						</button>
					))}
				</div>
				{!scoped && (
					<button
						className="text-action"
						onClick={() => {
							setAll(!all);
							setOffset(0);
						}}
					>
						{all ? "All threads" : "T" + node.tid} ⇄
					</button>
				)}
				{base && (
					<button
						className="text-action"
						onClick={() => {
							setBaseline(undefined);
							setCandidate(undefined);
						}}
					>
						Baseline #{fmt(base.start_step)} ×
					</button>
				)}
			</div>
			{!data ? (
				<Pending error={error} />
			) : view !== "Calls" ? (
				<div className="report-scroll" key={view}>
					<p className="report-caption">
						Inclusive contribution per direct relationship. Repeated nested spans count once per edge.
					</p>
					<table>
						<thead>
							<tr>
								<th>Function</th>
								<th>Calls</th>
								<th>Steps</th>
								<th>Share of edge steps</th>
							</tr>
						</thead>
						<tbody>
							{edges?.map((e) => (
								<tr key={e.first.tid + "/" + e.first.id}>
									<td>
										<button
											className="report-link"
											onClick={() =>
												void load(e.first, (n) => {
													setView("Calls");
													compare(n, false, all);
												})
											}
										>
											{e.name}
										</button>
									</td>
									<td>{fmt(e.calls)}</td>
									<td>{fmt(e.steps)}</td>
									<td>{contribution ? fmt((100 * e.steps) / contribution) + "%" : "—"}</td>
								</tr>
							))}
						</tbody>
					</table>
					{!edges?.length && <p className="report-message">No {view.toLowerCase()} in this scope</p>}
				</div>
			) : (
				<>
					{base && candidate && candidate.target_va === base.target_va && (
						<PairView key={[id, base.tid, base.id, candidate.tid, candidate.id].join("/")} left={base} right={candidate} />
					)}
					<div className="report-tools">
						<button
							className="text-action"
							onClick={() => {
								setOrdered(!ordered);
								setOffset(0);
							}}
						>
							{ordered ? "Steps ↓" : "Call order"} ⇄
						</button>
						<Pager count={data.count} offset={offset} change={setOffset} />
						<Export rows={rows} name="invocations-page" />
					</div>
					<div className="report-scroll">
						<div className="report-caption">
							Inclusive steps per call · logarithmic buckets · {fmt(data.count)} calls{scoped && " · * clipped to selection"}
						</div>
						<div className="report-hist">
							{data.histogram.map(([n, count]) => (
								<div key={n} title={fmt(n) + "–" + fmt(Math.max(0, n * 2 - 1)) + " steps · " + fmt(count) + " calls"}>
									<span style={{ height: Math.max(2, (100 * count) / maximum) + "%" }} />
									<small>{fmt(n)}</small>
								</div>
							))}
						</div>
						<InstanceTable key={offset} data={data} base={base} />
					</div>
				</>
			)}
		</>
	);
}
