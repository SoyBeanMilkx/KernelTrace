import { useNotebook } from "../analysis/Notebook";
import { useFunctionMenu } from "../analysis/useFunctionMenu";
import { FitLabel } from "../chrome/FitText";
import { ListCollapse, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { SearchField } from "../chrome/SearchField";
import { useCallRows } from "../state/callRows";
import { useLibraryFolding } from "../state/libraryFolding";
import { SelectableAction } from "../workbench/SelectableAction";
import { ContinuousList, ListHandle, RowSource } from "../workbench/ContinuousList";
import { CallListTools, useCallListPreferences } from "./CallListTools";
import { SelectedCallDetails } from "./SelectedCallDetails";
import { callDepth, type CallNode, type ThreadSummary } from "../lib/types";


interface CallTreePanelProps {
	source: RowSource<CallNode>;
	range?: [number, number];
	threads: ThreadSummary[];
	activeTid: number | null;
	fileId?: number;
	demoNodes?: CallNode[];
	selectedCall: CallNode | null;
	onSelectTid: (tid: number) => void;
	onSelectCall: (call: CallNode | null) => void;
	onJumpStep: (step: number, keepCall?: boolean) => void;
	onControlFlow: () => void;
}

export function CallTreePanel(props: CallTreePanelProps) {
	const { threads, activeTid, source: expanded, fileId, demoNodes, selectedCall, onSelectTid, onSelectCall, onJumpStep } = props;
	const notebook = useNotebook();
	const functionMenu = useFunctionMenu(node => { onSelectCall(node); props.onControlFlow(); });
	const list = useRef<ListHandle<CallNode>>(null);
	const { folded, toggle } = useLibraryFolding(saveAnchor);
	const [input, setInput] = useState("");
	const query = input.trim().toLowerCase();
	const [{ indent, sort }, setPreferences] = useCallListPreferences();
	const [anchor, setAnchor] = useState<{ source: typeof expanded; node: CallNode }>();
	const focus = selectedCall ?? (!query && anchor?.source === expanded ? anchor.node : null);
	const { source, location, pending, error } = useCallRows(expanded, fileId, activeTid, demoNodes, folded, focus, query, sort, props.range);
	useEffect(() => { if (selectedCall) setAnchor(undefined); }, [selectedCall]);
	function saveAnchor() {
		if (query) return;
		const node = list.current?.firstVisibleRow();
		setAnchor(!selectedCall && node ? { source: expanded, node } : undefined);
	}

	const countLabel = pending ? (query ? "Searching…" : "Updating…") : `${query ? "Matches" : "Calls"} (${source.count.toLocaleString()})`;

	return (
		<aside className="functions-panel flex h-full w-full flex-col bg-panel">
			<div className="px-3 pb-2 pt-3">
				<div className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-muted">
					Thread
				</div>
				<div className="thread-choices flex flex-wrap">
					{threads.map((t) => {
						const active = t.tid === activeTid;
						return (
							<SelectableAction
								key={t.tid}
								onClick={() => onSelectTid(t.tid)}
								className="font-mono-code" aria-pressed={active}
							>
								<FitLabel>{`${t.tid} · ${t.step_count.toLocaleString()}`}</FitLabel>
							</SelectableAction>
						);
					})}
					{threads.length === 0 && (
						<span className="px-1.5 text-[11px] text-dim">无线程数据</span>
					)}
				</div>
				<div className="function-search-tools">
					<SearchField label="Search functions" value={input} className="min-w-0 flex-1" onChange={value => {
						if (!query && value.trim()) saveAnchor();
						setInput(value);
					}} />
					<CallListTools indent={indent} sort={sort} onIndent={() => setPreferences({ sort, indent: !indent })}
						onSort={order => {
							if (order === sort) return;
							setAnchor(undefined);
							setPreferences({ indent, sort: order });
						}} />
				</div>
			</div>

			<div className="table-heading call-heading">
				<span className="truncate text-[10px] font-semibold uppercase tracking-wider text-muted" title={countLabel}>{countLabel}</span>
				<div className="flex shrink-0 items-center gap-1">
					<button type="button" className="call-fold text-action" aria-pressed={folded} aria-label="Fold libraries"
						title={folded ? "Show library calls" : "Fold library calls"} onClick={toggle}>
						<ListCollapse size={16} aria-hidden="true"/><FitLabel>Fold libraries</FitLabel>
					</button>
					{selectedCall && <md-icon-button touch-target="none" aria-label="Clear call selection" title="Clear call selection" onClick={() => onSelectCall(null)}>
						<X size={15} aria-hidden="true" />
					</md-icon-button>}
				</div>
			</div>

			{error && <p role="alert" className="px-3 py-1 text-xs text-error">{error}</p>}
			{query && !pending && !error && source.count === 0 && <p role="status" className="px-3 py-2 text-xs text-muted">
				{folded ? "No matches with libraries folded." : "No matching functions."}
			</p>}
			<ContinuousList ref={list} label="Function calls" fitWidth source={source} rowHeight={24} reveal={location?.ordinal} alignRevealToTop={!selectedCall}
				render={node => <SelectableAction {...functionMenu(node)} title={`${node.caller_name ? node.caller_name + " → " : ""}${notebook.name(node)} · #${node.start_step} · body ${node.body_confidence ?? "derived"}${node.folded_library_calls ? " · " + node.folded_library_calls.toLocaleString() + " folded library calls" : ""}${indent ? ` · Depth ${callDepth(node)}` : ""}`}
					onClick={() => onSelectCall(node)}
					data-selected={!!selectedCall && (selectedCall.id === node.id || location?.id === node.id)} className="data-row flex h-6 w-full items-center px-2 text-left font-mono-code text-xs">
					{indent && callDepth(node) > 0 && <span aria-hidden="true" className="call-indent" data-guides={!query && sort === "call"}
						style={{ width: `${Math.min(callDepth(node), 7)}ch` }} />}
					<span className={`min-w-0 truncate ${node.is_external ? "text-external" : ""}`}>{notebook.name(node)}</span>
					{!!node.folded_library_calls && <span className="call-fold-count ml-1.5 truncate text-[10px] text-external" title={`${node.folded_library_calls.toLocaleString()} folded library calls`}>
						{node.folded_library_calls.toLocaleString()} lib<span className="call-count-unit"> {node.folded_library_calls === 1 ? "call" : "calls"}</span>
					</span>}
					<span className="ml-auto shrink-0 pl-1.5 text-[10px] text-muted" title={query && sort !== "steps" ? "Call site or root entry" : "Indexed steps, including callees"}>{query && sort !== "steps" ? `#${node.start_step}` : node.total_steps.toLocaleString()}</span>
				</SelectableAction>} />

			<SelectedCallDetails fileId={fileId} tid={activeTid} pinned={selectedCall}
				demoNodes={demoNodes} onJumpStep={onJumpStep}/>
		</aside>
	);
}
