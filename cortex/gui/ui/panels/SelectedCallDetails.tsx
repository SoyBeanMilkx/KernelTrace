import { Confidence } from "../chrome/Confidence";
import { useNotebook } from "../analysis/Notebook";
import { useContext, useEffect, useState } from "react";
import { getCallAtStep } from "../lib/client";
import { demoInspection } from "../lib/demoInspection";
import { bodyStart, type CallNode } from "../lib/types";
import { CallInstruction } from "../state/panelContexts";
import { CallInspection } from "./CallInspection";

interface Props {
	fileId?: number;
	tid: number | null;
	pinned: CallNode | null;
	demoNodes?: CallNode[];
	onJumpStep: (step: number, keepCall?: boolean) => void;
}

export function SelectedCallDetails({ fileId, tid, pinned, demoNodes, onJumpStep }: Props) {
	const notebook = useNotebook();
	const row = useContext(CallInstruction);
	const [preview, setPreview] = useState<{ fileId: number; tid: number; step: number; node: CallNode | null }>();
	const inspectRow = !!row?.call_target && row.tid === tid && row.step !== pinned?.start_step;
	const step = row?.step;
	const active = row?.call_id;
	useEffect(() => {
		if (!inspectRow || fileId === undefined || tid === null || step === undefined || active === undefined) return;
		let live = true;
		getCallAtStep(fileId, tid, step, active).then(node => {
			if (live) setPreview({ fileId, tid: tid, step, node });
		}, () => { if (live) setPreview(undefined); });
		return () => { live = false; };
	}, [inspectRow, fileId, tid, step, active]);
	const atStep = fileId === undefined ? demoNodes?.find(n => n.parent_id !== null && n.start_step === step)
		: preview?.fileId === fileId && preview.tid === tid && preview.step === step ? preview.node : null;
	const inspected = inspectRow && atStep ? atStep : pinned;
	if (!inspected) return null;
	return <section key={inspected.tid + "/" + inspected.id} className="call-inspector" aria-label="Selected call details">
		<header>
			<strong className={`font-mono-code ${inspected.is_external ? "text-external" : "text-ink"}`}>{notebook.name(inspected)}</strong>
			<div className="mt-0.5 break-all font-mono-code text-muted">{inspected.module} · <Confidence level={inspected.body_confidence ?? "derived"} /> · {inspected.total_steps ? `#${bodyStart(inspected)}–#${inspected.end_step} · ${inspected.self_steps.toLocaleString()} self steps` : "Body not recorded"}</div>
		</header>
		<div className="inspector-body">
			<CallInspection key={inspected.id} fileId={fileId} tid={inspected.tid} target={{ call: inspected.id }}
				fallback={() => demoInspection(inspected)} />
		</div>
		<footer className="flex flex-wrap gap-1.5">
			{inspected.parent_id !== null && <md-filled-tonal-button className="flex-1" onClick={() => onJumpStep(inspected.start_step)}>Call site</md-filled-tonal-button>}
			{inspected.total_steps > 0 && <>
				<md-filled-tonal-button className="flex-1" onClick={() => onJumpStep(bodyStart(inspected), inspected === pinned)}>Entry</md-filled-tonal-button>
				<md-filled-tonal-button className="flex-1" onClick={() => onJumpStep(inspected.return_step ?? inspected.end_step, inspected === pinned && inspected.return_step != null)}>{inspected.return_step == null ? "Last record" : "Return"}</md-filled-tonal-button>
			</>}
		</footer>
	</section>;
}
