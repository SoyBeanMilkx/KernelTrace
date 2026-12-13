import { useCallback, useSyncExternalStore } from "react";
import type { IDockviewPanelProps } from "dockview-react";
import { Profiler } from "./Profiler";
import { Timeline } from "./Timeline";
import { Diagnostics } from "./Diagnostics";
import { Invocations } from "./Invocations";
import { Journal } from "./Journal";
import { useReports } from "./Workspace";

const panels = { profiler: Profiler, timeline: Timeline, compare: Invocations, diagnostics: Diagnostics, journal: Journal };

export default function ReportDock({ api }: IDockviewPanelProps) {
	const { id, ready } = useReports();
	const subscribe = useCallback(
		(notify: () => void) => {
			const sub = api.onDidVisibilityChange(notify);
			return () => sub.dispose();
		},
		[api]
	);
	const visible = useSyncExternalStore(subscribe, () => api.isVisible);
	const Panel = panels[api.id as keyof typeof panels];
	if (!ready) return <div className="cfg-empty graph-paper">Open a KTR or ATR recording to analyze it.</div>;
	return (
		<section className="report-panel" key={id}>
			<Panel visible={visible} />
		</section>
	);
}
