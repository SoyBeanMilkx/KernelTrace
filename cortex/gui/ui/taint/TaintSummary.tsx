import { CircleAlert, CircleCheck, CircleDashed } from "lucide-react";
import { Spinner } from "../chrome/Progress";
import { quantity, stepRange } from "./DependencyList";
import type { Counts, Stop } from "./useTaintScan";

const labels: Record<string, string> = {
	boundary: "Recording boundary", gap: "Recording gap", unsupported: "Unsupported operation",
	conflict: "Conflicting evidence", limit: "Analysis limit", unknown: "Unknown cause",
};

export function TaintSummary({ summary, stop, error, busy, forward, go }: {
	summary: Counts; stop: Stop | null; error: string; busy: boolean; forward: boolean; go: (step: number) => void;
}) {
	const interrupted = stop && !stop.complete;
	const state = error ? "Failed" : busy ? "Scanning" : stop?.complete ? "Complete" : interrupted ? "Interrupted" : "Partial";
	const Icon = error || interrupted ? CircleAlert : stop?.complete ? CircleCheck : CircleDashed;
	return <div className="taint-summary">
		<div className="taint-counts" role="status">
			<strong data-interrupted={Boolean(error || interrupted)}>{busy ? <Spinner /> : <Icon size={14} />}{state}</strong>
			<span className="taint-totals">
				<span>{quantity(summary.nodes, "node")}</span>
				<span>{quantity(summary.edges, "edge")}</span>
				<span>{quantity(summary.groups, "group")}</span>
			</span>
			<span className="font-mono-code">{stepRange(summary.min_step, summary.max_step)}</span>
		</div>
		{error ? <div role="alert">{error}</div> : stop && <div className="taint-reason">
			{interrupted && stop.code !== "missing_evidence" && <strong>{labels[stop.code] ?? "Stopped"}</strong>}
			{stop.step !== null
				? <button onClick={() => go(stop.step!)} title="Jump to stop">#{stop.step}</button>
				: <span>{forward ? "Thread end" : "Thread start"}</span>}
			<span>{stop.reason}</span>
			{stop.missing_evidence && <div>Missing · {stop.missing_evidence}</div>}
			{interrupted && !stop.missing_evidence && !["conflict", "limit"].includes(stop.code) && <div>Missing evidence could not be determined.</div>}
		</div>}
	</div>;
}
