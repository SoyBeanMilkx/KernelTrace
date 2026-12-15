import { useEffect, useLayoutEffect, useMemo, useState } from "react";
import { useNotebook } from "../analysis/Notebook";
import { Confidence } from "../chrome/Confidence";
import { FitButton } from "../chrome/FitText";
import { Spinner } from "../chrome/Progress";
import { SearchField } from "../chrome/SearchField";
import { SurfacePresence } from "../chrome/SurfacePresence";
import { chooseSoImage, getTraceStrings } from "../lib/client";
import { compactFunctionName } from "../lib/format";
import { bodyStart, type StringSource, type TraceString } from "../lib/types";
import { useCallPanels, useSessionPanel } from "../state/panelContexts";
import { ContinuousList, type RowSource } from "../workbench/ContinuousList";
import { SelectableAction } from "../workbench/SelectableAction";
import { StringReader, StringSnippet } from "./StringReader";

type StringScope = [tid: number, range: [number, number] | null];

function useStringScope(current: boolean) {
	const { activeTid, range, invocation, selection, selectedCall: call, includeChildren } = useCallPanels();
	const notebook = useNotebook();
	const scope = useMemo<StringScope | undefined>(() => {
		if (!current || activeTid === null) return;
		if (!call) return [activeTid, range ?? null];
		const first = call.total_steps ? bodyStart(call) : call.start_step;
		const end = (call.total_steps ? call.end_step : call.start_step) + 1;
		return [activeTid, [Math.max(first, range?.[0] ?? first), Math.min(end, range?.[1] ?? end)]];
	}, [current, activeTid, range, call]);
	const self = scope && call?.total_steps && !includeChildren ? call.id : undefined;
	let label = "All threads";
	if (scope) {
		label = "T" + activeTid;
		if (invocation) label += " · #" + invocation.id;
		if (selection) label += " · Selection";
		if (call) label = compactFunctionName(notebook.name(call)) + " · " +
			(!call.total_steps ? "Call site" : includeChildren ? "With callees" : "Self only");
	}
	return { scope, self, label };
}

function StringRow({ row, query }: { row: TraceString; query: string }) {
	return <>
		<span className="string-text text-code text-ink"><StringSnippet text={row.text} query={query} /></span>
		{row.step === null ? <span>+{row.offset}</span> : <>
			<span className="string-thread">T{row.tid}</span>
			<span className="string-inv">{row.invocation_id == null ? "—" : "#" + row.invocation_id}</span>
			<span className="string-step text-accent">#{row.step}</span>
		</>}
		<span className="string-address">{row.address}</span>
		{row.history && <>
			<span className="string-hits" title="Occurrences in this invocation">{row.history.occurrences.toLocaleString()}</span>
			<span className="string-confidence"><Confidence level={row.history.confidence} /></span>
		</>}
	</>;
}

export function StringsPanel() {
	const { workspace } = useSessionPanel();
	return <StringList key={workspace.file.id} />;
}

function StringList() {
	const { workspace, workspaceReady: ready, soRevision, refreshSoImage } = useSessionPanel();
	const id = workspace.file.id;
	const [origin, setOrigin] = useState<StringSource>("trace");
	const [current, setCurrent] = useState(false);
	const trace = origin === "trace";
	const { scope, self, label } = useStringScope(trace && current);
	const [attaching, setAttaching] = useState(false);
	const revision = trace ? 0 : soRevision;
	const [input, setInput] = useState("");
	const [query, setQuery] = useState("");
	const [selected, setSelected] = useState<{ row: TraceString; index: number } | null>(null);
	const request = useMemo(() => ({ id, origin, query, revision, scope, self }), [id, origin, query, revision, scope, self]);
	const [result, setResult] = useState<{ request: typeof request; count: number; available: boolean }>();
	const [error, setError] = useState("");
	useLayoutEffect(() => setSelected(null), [request]);
	useEffect(() => {
		if (input === query) return;
		const timer = setTimeout(() => setQuery(input), 160);
		return () => clearTimeout(timer);
	}, [input, query]);
	useEffect(() => {
		if (!ready) return;
		let active = true;
		setError("");
		void getTraceStrings(id, origin, query, 0, 0, scope, self).then(page => {
			if (active) setResult({ request, count: page.total, available: page.available });
		}, err => { if (active) setError(String(err)); });
		return () => { active = false; };
	}, [request, ready]);
	const page = result?.request === request ? result : undefined;
	const count = page?.count;
	async function attach() {
		if (attaching) return;
		setAttaching(true);
		setError("");
		try {
			if (await chooseSoImage(id, workspace.session.module_name)) refreshSoImage();
		} catch (err) { setError(String(err)); }
		finally { setAttaching(false); }
	}
	const source = useMemo<RowSource<TraceString>>(() => ({
		count: count ?? 0,
		load: async (start, length) => (await getTraceStrings(id, origin, query, start, length, scope, self)).rows,
	}), [request, count]);

	return <section className="@container flex h-full min-w-0 flex-col bg-panel">
		<header className="panel-tools strings-tools">
			<div className="segments shrink-0" role="group" aria-label="String source">
				{(["trace", "so"] as const).map(value => <FitButton key={value} type="button" aria-pressed={origin === value}
					onClick={() => { setQuery(input); setOrigin(value); }}>
					{value === "trace" ? "Trace" : "SO image"}
				</FitButton>)}
			</div>
			<SearchField label="Filter strings" placeholder={trace ? current ? "Search · " + label : "Search all threads" : "Search SO image"}
				hint={trace ? label : workspace.session.module_name} value={input} onChange={setInput} className="strings-search" />
			{trace ? <label className="strings-current" title={current ? "First observed in " + label : "Limit to the selected function, invocation or thread"}>
				<md-switch aria-label="Current" selected={current} onInput={event => setCurrent(event.currentTarget.selected)} />
				Current
			</label> : <button className="text-action shrink-0" type="button" disabled={!ready || attaching}
				onClick={attach}>{attaching ? <><Spinner/>Loading SO…</> : "Choose SO…"}</button>}
			{count !== undefined && page?.available && <span role="status" className="text-caption tabular-nums text-muted">{count.toLocaleString()} {count === 1 ? "string" : "strings"}</span>}
		</header>
		{error ? <p role="alert" className="p-3 text-ui text-error">{error}</p> :
			count === undefined ? <p role="status" className="p-3 text-ui text-muted"><Spinner/>{ready ? "Searching strings…" : "Loading trace…"}</p> :
			!page?.available ? <p className="p-3 text-ui text-muted">Choose {workspace.session.module_name} to browse its static strings.</p> :
			!count ? <p className="p-3 text-ui text-muted">{query ? "No matching strings" : "No strings found"}{trace && " · " + label}</p> :
			<div className="string-results flex min-h-0 flex-1 flex-col @min-[600px]:flex-row">
				<div className="string-table" data-source={origin}>
					<div className="string-columns table-heading">
						<span>String</span>
						{trace ? <>
							<span className="string-thread">Thread</span>
							<span className="string-inv">Invocation</span>
							<span className="string-step">First step</span>
						</> : <span>Offset</span>}
						<span className="string-address">Address</span>
						{trace && <>
							<span className="string-hits" title="Occurrences in this invocation">Inv. hits</span>
							<span className="string-confidence">Confidence</span>
						</>}
					</div>
					<ContinuousList label={trace ? "Trace strings" : "SO strings"} fitWidth source={source} rowHeight={27} reveal={selected?.index} render={(row, index) =>
						<SelectableAction aria-pressed={index === selected?.index} onClick={() => setSelected({ row, index })}
							className="string-columns string-result font-mono-code text-caption text-muted">
							<StringRow row={row} query={query} />
						</SelectableAction>} />
				</div>
				<SurfacePresence>{selected && <StringReader key={selected.index} query={query} row={selected.row} onClose={() => setSelected(null)} />}</SurfacePresence>
			</div>}
	</section>;
}
