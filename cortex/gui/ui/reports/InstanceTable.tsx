import { Spinner } from "../chrome/Progress";
import { useState } from "react";
import { useControlFlowCache } from "../controlFlow/workspace";
import { useCallPanels, useSessionPanel } from "../state/panelContexts";
import type { CallNode } from "../lib/types";
import { fmt } from "./shared";
import { useReports, type Location } from "./Workspace";
import type { Page } from "./Invocations";

function Blocks({ at }: { at: Location }) {
	const cache = useControlFlowCache();
	const { includeChildren } = useCallPanels();
	const { setStatusMessage } = useSessionPanel();
	const [busy, setBusy] = useState(false);
	const value = cache.peek(at.tid, at.id)?.blocks.length;
	async function count() {
		setBusy(true);
		try {
			await cache.get(at.tid, at.id);
		} catch (e) {
			if (!(e instanceof DOMException && e.name === "AbortError")) setStatusMessage(String(e));
		} finally {
			setBusy(false);
		}
	}
	return (
		<button
			className="text-action"
			disabled={busy}
			title={includeChildren ? "Full call with callees" : "Full call, self only"}
			onClick={() => void count()}
		>
			{busy ? <><Spinner/>Counting…</> : value === undefined ? "Count" : fmt(value)}
		</button>
	);
}

export function InstanceTable({ data, base }: { data: Page; base?: CallNode }) {
	const { jump, load, setCandidate, setBaseline } = useReports();
	return (
		<table>
			<thead>
				<tr>
					<th>Call site</th>
					<th>Self</th>
					<th>Inclusive</th>
					<th>Subcalls</th>
					<th>Blocks</th>
					<th>Δ steps</th>
					<th>Compare</th>
				</tr>
			</thead>
			<tbody>
				{data.rows.map((r) => {
					const isBase = base?.id === r.at.id && base.tid === r.at.tid;
					return (
						<tr key={r.at.tid + "/" + r.at.id} data-selected={isBase}>
							<td>
								<button className="report-link" onClick={() => jump(r.at.tid, r.start)}>
									T{r.at.tid} #{fmt(r.start)}
								</button>
							</td>
							<td>{fmt(r.own)}</td>
							<td>
								{fmt(r.total)}
								{!r.full && "*"}
								{r.full && data.outlier_above != null && r.total > data.outlier_above && (
									<span className="report-outlier" title={"Above Q3 + 1.5 × IQR · " + fmt(data.outlier_above) + " steps"}>
										{" "}
										High
									</span>
								)}
							</td>
							<td>{fmt(r.children)}</td>
							<td>{r.total && r.full ? <Blocks at={r.at} /> : "—"}</td>
							<td>{base && r.full ? fmt(r.total - base.total_steps) : "—"}</td>
							<td>
								<button
									className="text-action"
									onClick={() =>
										void load(r.at, (n) => {
											setBaseline(n);
											setCandidate(undefined);
										})
									}
								>
									{isBase ? "Baseline" : "Set A"}
								</button>
								{base && !isBase && (
									<button className="text-action" onClick={() => void load(r.at, setCandidate)}>
										Compare B
									</button>
								)}
							</td>
						</tr>
					);
				})}
			</tbody>
		</table>
	);
}
