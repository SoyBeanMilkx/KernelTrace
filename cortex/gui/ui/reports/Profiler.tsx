import { ChartNoAxesColumn, Flame } from "lucide-react";
import { useMemo, useState } from "react";
import { SearchField } from "../chrome/SearchField";
import { StatsTable } from "../controlFlow/StatsTable";
import { useCallPanels } from "../state/panelContexts";
import { useReports, type Location } from "./Workspace";
import { FlameGraph } from "./FlameGraph";
import { Export, fmt, Pending, useReport } from "./shared";

interface Metric {
	name: string;
	module: string;
	address: string;
	first: Location;
	calls: number;
	own: number;
	total: number;
	min: number;
	max: number;
	median: number;
	p95: number;
}
type Group = "function" | "module" | "thread";
const columns = { calls: "Calls", own: "Self", total: "Inclusive", mean: "Mean", median: "Median", p95: "P95", min: "Min", max: "Max" };
type Column = keyof typeof columns;
function metric(m: Metric, key: Column) {
	return key === "mean" ? m.own / m.calls : m[key];
}

export function Profiler({ visible }: { visible: boolean }) {
	const { activeTid, range, setRange, setActiveTid } = useCallPanels();
	const { load, compare, reveal } = useReports();
	const [all, setAll] = useState(false);
	const [flame, setFlame] = useState(false);
	const [group, setGroup] = useState<Group>("function");
	const [module, setModule] = useState<string>();
	const [query, setQuery] = useState("");
	const [selected, setSelected] = useState(new Set<Metric>());
	const [order, setOrder] = useState<{ key: Column; reverse: boolean }>({ key: "own", reverse: true });
	const scope = { tid: range || !all ? activeTid : null, range };
	const { data, error } = useReport<{ rows: Metric[]; steps: number }>({ kind: "profile", scope, group }, visible && !flame);
	const rows = useMemo(() => {
		const q = query.trim().toLowerCase();
		return (
			data?.rows
				.filter(
					(r) =>
						(module === undefined || module === r.module) &&
						[r.name, ...(group === "function" ? [r.module, r.address] : [])].some((s) => s.toLowerCase().includes(q))
				)
				.sort((a, b) => (metric(a, order.key) - metric(b, order.key)) * (order.reverse ? -1 : 1)) ?? []
		);
	}, [data, query, module, order, group]);
	function drill(r: Metric) {
		if (group === "function") void load(r.first, (n) => compare(n, false, scope.tid === null));
		else {
			if (group === "thread") {
				setActiveTid(r.first.tid);
				setAll(false);
			} else setModule(r.module);
			setQuery("");
			setGroup("function");
		}
	}
	const picked = useMemo(() => rows.filter((r) => selected.has(r)), [rows, selected]);
	const exported = useMemo(
		() =>
			(picked.length ? picked : rows).map(({ first, name, module, address, ...m }) => ({
				name,
				...(group === "function" && { module, address }),
				...m,
				mean: m.own / m.calls,
				share: m.own / Math.max(1, data?.steps ?? 0),
				first_tid: first.tid,
				first_call: first.id,
			})),
		[rows, picked, data, group]
	);
	return (
		<>
			<div className="report-tools">
				<div className="segments">
					<button aria-pressed={!flame} onClick={() => setFlame(false)}>
						<ChartNoAxesColumn size={14} />
						Statistics
					</button>
					<button aria-pressed={flame} onClick={() => setFlame(true)}>
						<Flame size={14} />
						Flame graph
					</button>
				</div>
				{range ? (
					<button className="text-action" title="Clear range" onClick={() => setRange(undefined)}>
						T{activeTid} · #{fmt(range[0])}–{fmt(range[1] - 1)} ×
					</button>
				) : (
					<div className="segments">
						<button aria-pressed={!all} onClick={() => setAll(false)}>
							T{activeTid}
						</button>
						<button aria-pressed={all} onClick={() => setAll(true)}>
							All threads
						</button>
					</div>
				)}
				<button className="text-action" onClick={() => reveal("timeline")}>
					Timeline
				</button>
			</div>
			{flame ? (
				<FlameGraph scope={scope} visible={visible} />
			) : (
				<>
					<div className="report-tools">
						<div className="segments">
							{(["function", "module", "thread"] as const).map((k) => (
								<button
									key={k}
									aria-pressed={group === k}
									onClick={() => {
										setGroup(k);
										setModule(undefined);
										setQuery("");
										if (k === "thread" && !range) setAll(true);
									}}
								>
									{k.slice(0, 1).toUpperCase() + k.slice(1)}
								</button>
							))}
						</div>
						{module !== undefined && (
							<button className="text-action" onClick={() => setModule(undefined)}>
								{module || "Unmapped"} ×
							</button>
						)}
						<SearchField className="min-w-24 flex-1" label="Filter statistics" value={query} onChange={setQuery} />
						{picked.length > 0 && (
							<button className="text-action" onClick={() => setSelected(new Set())}>
								{picked.length} selected ×
							</button>
						)}
						<Export name="profile" rows={exported} />
					</div>
					{!data ? (
						<Pending error={error} />
					) : (
						<div className="report-content" key={group}>
							<div className="report-caption">
								{fmt(rows.length)} groups · {fmt(data.steps)} observed steps · Distribution uses self steps. Inclusive
								counts overlapping steps once per group.
							</div>
							<StatsTable
								header={
									<>
										<th>Group</th>
										<th>Self %</th>
										{(Object.keys(columns) as Column[]).map((key) => (
											<th key={key}>
												<button onClick={() => setOrder({ key, reverse: order.key !== key || !order.reverse })}>
													{columns[key]} {order.key === key && (order.reverse ? "↓" : "↑")}
												</button>
											</th>
										))}
									</>
								}
								columns={10}
								count={rows.length}
								cells={(i) => {
									const r = rows[i],
										share = (100 * r.own) / Math.max(1, data.steps);
									return (
										<>
											<td title={group === "function" ? [r.module, r.name, r.address].join(" · ") : r.name}>
												<div className="report-name">
													<md-checkbox
														touch-target="none"
														aria-label={"Select " + (r.name || r.address)}
														checked={selected.has(r)}
														onInput={e => {
															const next = new Set(picked);
															if (e.currentTarget.checked) next.add(r);
															else next.delete(r);
															setSelected(next);
														}}
													/>
													<button className="report-link" onClick={() => drill(r)}>
														{r.name || r.address}
													</button>
												</div>
											</td>
											<td>
												<span className="report-meter" style={{ "--share": share + "%" } as React.CSSProperties}>
													{fmt(share)}%
												</span>
											</td>
											{(Object.keys(columns) as Column[]).map((k) => (
												<td key={k}>{fmt(metric(r, k))}</td>
											))}
										</>
									);
								}}
							/>
						</div>
					)}
				</>
			)}
		</>
	);
}
