import { Spinner } from "../chrome/Progress";
import { Channel, invoke } from "../lib/invoke";
import { useEffect, useRef, useState } from "react";
import { useControlFlowCache } from "../controlFlow/workspace";
import { PathResult } from "../diff/DiffResults";
import { nextJob, type Diff } from "../diff/model";
import { type CallNode, bodyStart } from "../lib/types";
import { useCallPanels } from "../state/panelContexts";
import { fmt } from "./shared";
import { useReports } from "./Workspace";

export function PairView({ left, right }: { left: CallNode; right: CallNode }) {
	const { id, jump } = useReports();
	const { includeChildren } = useCallPanels();
	const cache = useControlFlowCache();
	const [status, setStatus] = useState("");
	const [diff, setDiff] = useState<Diff>();
	const [counts, setCounts] = useState<number[]>();
	const [busy, setBusy] = useState(false);
	const job = useRef(0);
	function stop() {
		if (job.current) void invoke("cancel_trace_diff", { token: job.current });
		job.current = 0;
		setBusy(false);
		setStatus("");
	}
	useEffect(() => {
		setCounts(undefined);
		return stop;
	}, [cache]);
	async function compare(blocks: boolean) {
		const token = (job.current = nextJob());
		setBusy(true);
		setStatus(blocks ? "Building control flow…" : "Comparing…");
		const side = (n: CallNode) => ({ id, tid: n.tid, start: bodyStart(n), end: n.end_step });
		try {
			if (blocks) {
				const result = await Promise.all([left, right].map((n) => cache.get(n.tid, n.id)));
				if (token === job.current) setCounts(result.map((g) => g.blocks.length));
			} else {
				const progress = new Channel<{ compared: number; total: number }>((p) => {
					if (token === job.current) setStatus(fmt(p.compared) + " / " + fmt(p.total));
				});
				const data = await invoke<Diff>("compare_traces", {
					token,
					left: side(left),
					right: side(right),
					includeCode: true,
					progress,
				});
				if (token === job.current) setDiff(data);
			}
			if (token === job.current) setStatus("");
		} catch (e) {
			if (token === job.current) setStatus(String(e));
		} finally {
			if (token === job.current) {
				job.current = 0;
				setBusy(false);
			}
		}
	}
	if (id === undefined) return null;
	const hasBody = left.total_steps && right.total_steps;
	return (
		<div className="report-pair">
			<div className="report-tools">
				{[left, right].map((n, i) => (
					<button key={i} className="text-action" onClick={() => jump(n.tid, n.start_step)}>
						{i ? "B" : "A"} · T{n.tid} #{fmt(n.start_step)} · {fmt(n.total_steps)} steps{" "}
						{counts && "· " + fmt(counts[i]) + " blocks"}
					</button>
				))}
				{!!hasBody && !busy && (
					<>
						<button className="text-action" onClick={() => void compare(false)}>
							Compare full paths
						</button>
						<button className="text-action" onClick={() => void compare(true)}>
							Count blocks · {includeChildren ? "With callees" : "Self only"}
						</button>
					</>
				)}
				{busy && (
					<button className="text-action" onClick={stop}>
						Stop
					</button>
				)}
				<span role="status">{busy && <Spinner/>}{hasBody ? status : "No recorded body for one or both calls"}</span>
			</div>
			{diff && (
				<PathResult
					result={diff}
					left={{ file: id, tid: left.tid }}
					right={{ file: id, tid: right.tid }}
					jumpA={(step) => jump(left.tid, step)}
					jumpB={(step) => jump(right.tid, step)}
				/>
			)}
		</div>
	);
}
