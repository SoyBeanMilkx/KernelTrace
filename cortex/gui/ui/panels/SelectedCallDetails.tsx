import { CornerDownRight, CornerUpLeft, MapPin, StepForward, type LucideIcon } from "lucide-react";
import { Confidence } from "../chrome/Confidence";
import { useNotebook } from "../analysis/Notebook";
import { useContext, useEffect, useState } from "react";
import { getCallAtStep } from "../lib/client";
import { compactFunctionName } from "../lib/format";
import { bodyStart, type CallNode } from "../lib/types";
import { CallInstruction } from "../state/panelContexts";
import { CallInspection } from "./CallInspection";

interface Props {
	fileId: number;
	tid: number | null;
	pinned: CallNode | null;
	onJumpStep: (step: number, keepCall?: boolean) => void;
}

function CallJump({ label, icon: Icon, step, jump, keepCall, hint }: {
	label: string; icon: LucideIcon; step: number; jump: Props["onJumpStep"]; keepCall?: boolean; hint?: string;
}) {
	return <md-filled-tonal-button aria-label={label} title={`${hint ?? label} · #${step}`} onClick={() => jump(step, keepCall)}>
		<Icon size={15} aria-hidden="true" />
		<span>{label}</span>
	</md-filled-tonal-button>;
}

export function SelectedCallDetails({ fileId, tid, pinned, onJumpStep }: Props) {
	const notebook = useNotebook();
	const row = useContext(CallInstruction);
	const [preview, setPreview] = useState<{ fileId: number; tid: number; step: number; node: CallNode | null }>();
	const inspectRow = !!row?.call_target && row.tid === tid && row.step !== pinned?.start_step;
	const step = row?.step;
	const active = row?.call_id;
	useEffect(() => {
		if (!inspectRow || tid === null || step === undefined || active === undefined) return;
		let live = true;
		getCallAtStep(fileId, tid, step, active).then(node => {
			if (live) setPreview({ fileId, tid: tid, step, node });
		}, () => { if (live) setPreview(undefined); });
		return () => { live = false; };
	}, [inspectRow, fileId, tid, step, active]);
	const atStep = preview?.fileId === fileId && preview.tid === tid && preview.step === step ? preview.node : null;
	const inspected = inspectRow && atStep ? atStep : pinned;
	if (!inspected) return null;
	const entry = bodyStart(inspected);
	const last = inspected.return_step ?? inspected.end_step;
	const hasReturn = inspected.return_step != null;
	const name = notebook.name(inspected);
	const hasBody = inspected.total_steps > 0;
	return <section key={inspected.tid + "/" + inspected.id} className="call-inspector" aria-label="Selected call details">
		<header>
			<strong title={name} className={`block truncate font-mono-code ${inspected.is_external ? "text-external" : "text-ink"}`}>{compactFunctionName(name)}</strong>
			<div className="call-meta font-mono-code text-muted">
				<span className="truncate" title={inspected.module}>{inspected.module}</span>
				{hasBody ? <Confidence level={inspected.body_confidence ?? "derived"} /> :
					<button className="call-site-link" aria-label={`Call site #${inspected.start_step}`}
						title="Go to call site · function body not recorded" onClick={() => onJumpStep(inspected.start_step)}>
						<MapPin size={11} />#{inspected.start_step}
					</button>}
			</div>
			{hasBody && <div className="flex flex-wrap gap-x-2 font-mono-code text-muted">
				<span>#{entry}–<wbr />#{inspected.end_step}</span>
				<span>{inspected.self_steps.toLocaleString()} self steps</span>
			</div>}
		</header>
		<div className="inspector-body">
			<CallInspection key={inspected.id} fileId={fileId} tid={inspected.tid} target={{ call: inspected.id }}
				onJumpStep={onJumpStep} />
		</div>
		{hasBody && <footer className="call-jumps">
			{inspected.parent_id !== null && <CallJump label="Call site" icon={MapPin} step={inspected.start_step} jump={onJumpStep} />}
			<CallJump label="Entry" icon={CornerDownRight} step={entry} jump={onJumpStep} keepCall={inspected === pinned} />
			<CallJump label={hasReturn ? "Return" : "Last record"} icon={hasReturn ? CornerUpLeft : StepForward}
				hint={hasReturn ? "Return instruction" : "Last recorded step in this call"}
				step={last} jump={onJumpStep} keepCall={inspected === pinned && hasReturn} />
		</footer>}
	</section>;
}
