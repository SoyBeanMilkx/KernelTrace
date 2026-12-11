import { useEffect, useRef, useState } from "react";
import { FoldLibrariesButton } from "../chrome/FoldLibrariesButton";
import { SearchField } from "../chrome/SearchField";
import { useCallRows } from "../state/callRows";
import { useLibraryFolding } from "../state/libraryFolding";
import { SelectableAction } from "../workbench/SelectableAction";
import { ContinuousList, ListHandle, RowSource } from "../workbench/ContinuousList";
import { CallListTools, useCallListPreferences } from "./CallListTools";
import { SelectedCallDetails } from "./SelectedCallDetails";
import { CallNode, ThreadSummary } from "../lib/types";


interface CallTreePanelProps {
	source: RowSource<CallNode>;
	threads: ThreadSummary[];
	activeTid: number | null;
	fileId?: number;
	demoNodes?: CallNode[];
	selectedCall: CallNode | null;
	onSelectTid: (tid: number) => void;
	onSelectCall: (call: CallNode | null) => void;
	onJumpStep: (step: number) => void;
}

export function CallTreePanel(props: CallTreePanelProps) {
	const { threads, activeTid, source: expanded, fileId, demoNodes, selectedCall, onSelectTid, onSelectCall, onJumpStep } = props;
	const list = useRef<ListHandle<CallNode>>(null);
	const { folded, toggle } = useLibraryFolding(saveAnchor);
	const [input, setInput] = useState("");
	const query = input.trim().toLowerCase();
	const [{ indent, sort }, setPreferences] = useCallListPreferences();
	const [anchor, setAnchor] = useState<{ source: typeof expanded; node: CallNode }>();
	const focus = selectedCall ?? (!query && anchor?.source === expanded ? anchor.node : null);
	const { source, location, pending, error } = useCallRows(expanded, fileId, activeTid, demoNodes, folded, focus, query, sort);
	useEffect(() => { if (selectedCall) setAnchor(undefined); }, [selectedCall]);
	function saveAnchor() {
		if (query) return;
		const node = list.current?.firstVisibleRow();
		setAnchor(!selectedCall && node ? { source: expanded, node } : undefined);
	}

	return (
		<aside className="flex h-full w-full flex-col bg-panel">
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
								{t.tid} · {t.step_count.toLocaleString()}
							</SelectableAction>
						);
					})}
					{threads.length === 0 && (
						<span className="px-1.5 text-[11px] text-dim">无线程数据</span>
					)}
				</div>
				<div className="mt-2 flex items-center gap-1.5">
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

			<div className="table-heading flex flex-wrap items-center justify-between gap-x-2 px-3 py-1">
				<span className="text-[10px] font-semibold uppercase tracking-wider text-muted">
					{pending ? (query ? "Searching…" : "Updating…") : `${query ? "Matches" : "Calls"} (${source.count.toLocaleString()})`}
				</span>
				<div className="ml-auto flex items-center gap-1">
					<FoldLibrariesButton folded={folded} onToggle={toggle} />
					{selectedCall && (
						<button
							type="button"
							onClick={() => onSelectCall(null)}
							className="text-[11px] text-body underline hover:text-ink"
						>
							Clear
						</button>
					)}
				</div>
			</div>

			{error && <p role="alert" className="px-3 py-1 text-xs text-error">{error}</p>}
			{query && !pending && !error && source.count === 0 && <p role="status" className="px-3 py-2 text-xs text-muted">
				{folded ? "No matches with libraries folded." : "No matching functions."}
			</p>}
			<ContinuousList ref={list} label="Function calls" fitWidth source={source} rowHeight={24} reveal={location?.ordinal} alignRevealToTop={!selectedCall}
				render={node => <SelectableAction title={`${node.caller_name ? node.caller_name + " → " : ""}${node.name} · #${node.start_step}${indent ? ` · Depth ${node.depth}` : ""}`}
					onClick={() => onSelectCall(node)}
					data-selected={!!selectedCall && (selectedCall.id === node.id || location?.id === node.id)} className="data-row flex h-6 w-full items-center px-2 text-left font-mono-code text-xs">
					{indent && node.depth > 0 && <span aria-hidden="true" className="call-indent" data-guides={!query && sort === "call"}
						style={{ width: `${Math.min(node.depth, 7)}ch` }} />}
					<span className={`min-w-0 truncate ${node.is_external ? "text-external" : ""}`}>{node.name}</span>
					{!!node.folded_library_calls && <span className="ml-1.5 shrink-0 text-[10px] text-external" title={`${node.folded_library_calls.toLocaleString()} folded library calls`}>
						{node.folded_library_calls.toLocaleString()} lib {node.folded_library_calls === 1 ? "call" : "calls"}
					</span>}
					<span className="ml-auto shrink-0 pl-1.5 text-[10px] text-muted" title={query && sort !== "steps" ? "Entry step" : "Executed steps, including callees"}>{query && sort !== "steps" ? `#${node.start_step}` : node.total_steps.toLocaleString()}</span>
				</SelectableAction>} />

			<SelectedCallDetails fileId={fileId} tid={activeTid} pinned={selectedCall}
				demoNodes={demoNodes} onJumpStep={onJumpStep}/>
		</aside>
	);
}
