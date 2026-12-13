import { FitButton } from "../chrome/FitText";
import { SelectableAction } from "../workbench/SelectableAction";
import { SearchField } from "../chrome/SearchField";
import { SurfacePresence } from "../chrome/SurfacePresence";
import { useEffect, useMemo, useState } from "react";
import { chooseSoImage, getTraceStrings } from "../lib/client";
import { demoStrings } from "../lib/demoStrings";
import { StringSource, TraceString } from "../lib/types";
import { useSessionPanel } from "../state/panelContexts";
import { ContinuousList, RowSource } from "../workbench/ContinuousList";
import { StringReader, StringSnippet } from "./StringReader";

export function StringsPanel() {
	const { workspace } = useSessionPanel();
	return <StringList key={workspace.file?.id ?? "demo"} />;
}

function StringList() {
	const { workspace, workspaceReady: ready, soRevision, refreshSoImage } = useSessionPanel();
	const id = workspace.file?.id;
	const [origin, setOrigin] = useState<StringSource>("trace");
	const [attaching, setAttaching] = useState(false);
	const revision = origin === "so" ? soRevision : 0;
	const [input, setInput] = useState("");
	const [query, setQuery] = useState("");
	const [selected, setSelected] = useState<{ row: TraceString; index: number } | null>(null);
	const [result, setResult] = useState<{ origin: StringSource; query: string; revision: number; count: number; available: boolean } | null>(null);
	const [error, setError] = useState("");
	const demo = useMemo(() => id === undefined ? demoStrings(workspace, origin) : [], [id, workspace, origin]);
	const filtered = useMemo(() => demo.filter(row => row.text.includes(query)), [demo, query]);
	useEffect(() => {
		if (input === query) return;
		const timer = setTimeout(() => {
			setSelected(null);
			setQuery(input);
		}, 160);
		return () => clearTimeout(timer);
	}, [input, query]);
	useEffect(() => {
		if (id === undefined || !ready) return;
		let active = true;
		setError("");
		void getTraceStrings(id, origin, query, 0, 0).then(page => {
			if (active) setResult({ origin, query, revision, count: page.total, available: page.available });
		}, err => { if (active) setError(String(err)); });
		return () => { active = false; };
	}, [id, origin, query, ready, revision]);
	const page = result?.origin === origin && result.query === query && result.revision === revision ? result : null;
	const count = id === undefined ? filtered.length : page?.count;
	async function attach() {
		if (id === undefined || attaching) return;
		setAttaching(true);
		setError("");
		try {
			if (await chooseSoImage(id, workspace.session.module_name)) {
				setSelected(null);
				refreshSoImage();
			}
		} catch (err) { setError(String(err)); }
		finally { setAttaching(false); }
	}
	const source = useMemo<RowSource<TraceString>>(() => ({
		count: count ?? 0,
		load: async (start, length) => id === undefined ? filtered.slice(start, start + length)
			: (await getTraceStrings(id, origin, query, start, length)).rows,
	}), [id, origin, query, count, filtered, revision]);
	return <section className="@container flex h-full min-w-0 flex-col bg-panel">
		<header className="panel-tools strings-tools">
			<div className="segments shrink-0" role="group" aria-label="String source">
				{(["trace", "so"] as const).map(value => <FitButton key={value} type="button" aria-pressed={origin === value}
					onClick={() => { if (origin !== value) { setSelected(null); setError(""); setQuery(input); setOrigin(value); } }}>
					{value === "trace" ? "Trace" : "SO image"}
				</FitButton>)}
			</div>
			<SearchField label="Filter strings" value={input} onChange={setInput} className="strings-search" />
			{origin === "so" && id !== undefined && <button className="text-action shrink-0" type="button" disabled={!ready || attaching}
				onClick={attach}>{attaching ? "Loading SO…" : "Choose SO…"}</button>}
			{count !== undefined && page?.available !== false && <span title="ASCII / UTF-8 · 4+ printable characters" className="text-[10.5px] tabular-nums text-muted">{count.toLocaleString()} {count === 1 ? "string" : "strings"}</span>}
		</header>
		{error ? <p role="alert" className="p-3 text-xs text-error">{error}</p> :
			count === undefined ? <p role="status" className="p-3 text-xs text-muted">{ready ? "Indexing strings…" : "Loading trace…"}</p> :
			page?.available === false ? <p className="p-3 text-xs text-muted">Choose {workspace.session.module_name} to browse its static strings.</p> :
			!count ? <p className="p-3 text-xs text-muted">{query ? "No matching strings" : "No strings found"}</p> :
			<div className="string-results flex min-h-0 flex-1 flex-col @min-[600px]:flex-row">
				<ContinuousList label={origin === "so" ? "SO strings" : "Trace strings"} fitWidth source={source} rowHeight={38} reveal={selected?.index} render={(row, index) =>
					<SelectableAction aria-pressed={index === selected?.index} onClick={() => setSelected({ row, index })}
						className="string-result flex h-full w-full flex-col justify-center px-2.5 text-left font-mono-code">
						<span className="block w-full truncate text-[11.5px] text-ink"><StringSnippet text={row.text} query={query} /></span>
						<span className="block w-full truncate text-[10px] text-dim">{row.history && `${row.history.confidence} · ×${row.history.occurrences} · `}{row.address} · {row.step === null ? `${workspace.session.module_name}+${row.offset}` : `#${row.step} · T${row.tid}`}</span>
					</SelectableAction>} />
				<SurfacePresence>{selected && <StringReader key={selected.index} query={query} row={selected.row} onClose={() => setSelected(null)} />}</SurfacePresence>
			</div>}
	</section>;
}
