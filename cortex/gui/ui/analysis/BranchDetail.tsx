import { Spinner } from "../chrome/Progress";
import { GitBranch } from "lucide-react";
import { useEffect, useState } from "react";
import { invoke } from "../lib/invoke";
import type { TraceStep } from "../lib/types";
import { REC_FLAG_GAP, REC_FLAG_ATOMIC_SKIP, REC_FLAG_CALL_RETURN, REC_FLAG_EXT_RETURN, REC_FLAG_FUNC_RETURN, REC_FLAG_LOOP_BREAK } from "../lib/types";
import { getKtrSteps } from "../lib/client";
import type { Page } from "../references/types";
import { useSessionPanel, useTraceView } from "../state/panelContexts";
import { DialogHeader, SurfaceDialog } from "../chrome/SurfaceDialog";
import { branchDecision } from "./branch";

interface BranchProps {
	row: TraceStep;
	next?: TraceStep;
	file: number;
	jump: (step: number) => void;
}
const gap = REC_FLAG_GAP | REC_FLAG_ATOMIC_SKIP | REC_FLAG_CALL_RETURN | REC_FLAG_EXT_RETURN | REC_FLAG_FUNC_RETURN | REC_FLAG_LOOP_BREAK;

function BranchDetail({ row, next, file, jump }: BranchProps) {
	const decision = branchDecision(row);
	const source = decision?.source;
	const [result, setResult] = useState<Page>();
	const [error, setError] = useState("");
	useEffect(() => {
		setResult(undefined);
		setError("");
		if (source == null) return;
		let live = true;
		async function read() {
			let cursor: number | null = null;
			const query = { type: "register", register: source, step: row.step, source: true, after: false };
			while (live) {
				const page: Page = await invoke("trace_references", { id: file, tid: row.tid, query, cursor });
				if (!live) return;
				if (page.hits.length || page.next === null) {
					setResult(page);
					return;
				}
				cursor = page.next;
			}
		}
		void read().catch(e => { if (live) setError(String(e)); });
		return () => { live = false; };
	}, [file, row.tid, row.step, source]);
	if (!decision) return <small>{row.mnemonic} {row.operands}</small>;
	const expected = decision.taken ? decision.target : decision.fall;
	const observed = next && next.tid === row.tid && next.invocation_id === row.invocation_id && !(next.flags & gap) ? BigInt(next.pc) : null;
	const hit = result?.hits[0];
	return <div className="branch-detail">
		<strong>{decision.taken ? "Taken" : "Fall-through"}</strong> · {decision.test}
		<small>Expected {expected} · {observed === null ? "Successor unavailable" : "Recorded 0x" + observed.toString(16)}
			{observed !== null && observed !== BigInt(expected) && " (different successor)"}</small>
		{source != null && <small>{hit
			? <button className="text-action" onClick={() => jump(hit.step)}>Definition #{hit.step} · {hit.instruction}</button>
			: error || (result ? result.reason || "No definition found" : <><Spinner/>Finding reaching definition…</>)}</small>}
	</div>;
}

export function BranchAt({ file, tid, step, jump }: {
	file: number; tid: number; step: number; jump: (step: number) => void;
}) {
	const [rows, setRows] = useState<TraceStep[]>();
	const [error, setError] = useState("");
	useEffect(() => {
		let live = true;
		setRows(undefined);
		setError("");
		getKtrSteps(file, tid, step, 2).then(value => {
			if (live) setRows(value);
		}, e => { if (live) setError(String(e)); });
		return () => { live = false; };
	}, [file, tid, step]);
	if (error) return <small role="alert">{error}</small>;
	if (!rows) return <small role="status" className="wait-delayed"><Spinner/>Reading step…</small>;
	if (rows[0]?.step !== step || rows[0].tid !== tid) return null;
	return <BranchDetail key={file + "/" + tid + "/" + step} row={rows[0]} next={rows[1]} file={file} jump={jump}/>;
}

export function BranchDialog({ row, close }: { row: TraceStep; close: () => void }) {
	const { workspace } = useSessionPanel();
	const { jumpToStep } = useTraceView();
	const jump = (step: number) => { close(); jumpToStep(step); };
	return <SurfaceDialog label="Branch decision" className="annotation-editor" onDismiss={close}>
		<DialogHeader title="Branch decision" icon={<GitBranch size={21} />} onClose={close}/>
		<div className="annotation-fields"><p className="annotation-target">T{row.tid} · #{row.step.toLocaleString()} · {row.mnemonic} {row.operands}</p>
			<BranchAt file={workspace.file.id} tid={row.tid} step={row.step} jump={jump}/>
		</div>
	</SurfaceDialog>;
}
