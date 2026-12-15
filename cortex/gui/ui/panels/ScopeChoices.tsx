import { useEffect, useMemo, useState } from "react";
import { ChoiceField } from "../chrome/ChoiceField";
import { FitLabel } from "../chrome/FitText";
import { Spinner } from "../chrome/Progress";
import { getInvocations } from "../lib/client";
import type { Invocation } from "../lib/types";
import { useCallPanels, useSessionPanel } from "../state/panelContexts";

function InvocationChoice({ file, tid }: { file: number; tid: number }) {
	const { invocation, selectInvocation } = useCallPanels();
	const [rows, setRows] = useState<Invocation[]>();
	const [error, setError] = useState("");
	const [attempt, retry] = useState(0);
	useEffect(() => {
		let active = true;
		setError("");
		void getInvocations(file, tid).then(result => {
			if (active) setRows(result);
		}, err => { if (active) setError(String(err)); });
		return () => { active = false; };
	}, [file, tid, attempt]);

	const options = useMemo(() => [
		{ value: -1, label: "All invocations" },
		...(rows ?? []).map(row => ({
			value: row.first,
			label: "#" + row.id + " · Steps " + row.first.toLocaleString() + "–" + row.last.toLocaleString(),
		})),
	], [rows]);
	if (error) return <button type="button" className="text-action" title={error} onClick={() => retry(n => n + 1)}>Retry invocations</button>;
	if (!rows) return <span className="wait-delayed self-center text-muted" role="status" aria-label="Loading invocations"><Spinner/></span>;
	if (rows.length < 2) return null;
	return <ChoiceField label={"Invocation (" + rows.length.toLocaleString() + ")"} accessibleLabel="Invocation"
		value={invocation?.first ?? -1} options={options} onChange={first => {
			if (first !== (invocation?.first ?? -1)) selectInvocation(rows.find(row => row.first === first));
		}}>
		<FitLabel title={invocation && options.find(option => option.value === invocation.first)?.label}>
			{invocation ? "#" + invocation.id : "All"}
		</FitLabel>
	</ChoiceField>;
}

export function ScopeChoices() {
	const { workspace, workspaceReady } = useSessionPanel();
	const { activeTid, setActiveTid } = useCallPanels();
	const { threads } = workspace.session;
	const options = useMemo(() => threads.map(thread => ({
		value: thread.tid, label: "T" + thread.tid + " · " + thread.step_count.toLocaleString() + " steps",
	})), [threads]);
	if (activeTid === null) return <span className="text-caption text-muted">No threads</span>;
	return <div className="scope-choices">
		<ChoiceField label={"Thread (" + threads.length.toLocaleString() + ")"} accessibleLabel="Thread"
			value={activeTid} options={options} onChange={setActiveTid}>
			<FitLabel title={options.find(option => option.value === activeTid)?.label}>{"T" + activeTid}</FitLabel>
		</ChoiceField>
		{workspaceReady && <InvocationChoice key={activeTid} file={workspace.file.id} tid={activeTid} />}
	</div>;
}
