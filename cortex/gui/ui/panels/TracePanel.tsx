import type { SearchProgress } from "../state/fileIndex";
import { Spinner, SearchStatus } from "../chrome/Progress";
import { useReports } from "../reports/Workspace";
import { useCallPanels } from "../state/panelContexts";
import { CallScope } from "../chrome/CallScope";
import { ArrowRight, Bookmark, FileOutput, GitBranch, ListTree, MessageSquare, X } from "lucide-react";
import { useNotebook } from "../analysis/Notebook";
import { BranchDialog } from "../analysis/BranchDetail";
import { keyboardContextMenu, useContextMenu } from "../chrome/ContextMenu";
import { branchDecision } from "../analysis/branch";
import { OpenSlice } from "../taint/SliceDialog";
import { FitInput } from "../chrome/FitText";
import { ReferenceBackButton, useOpenReferences } from "../references/ReferenceWorkspace";
import { RegisterOperands } from "../references/RegisterOperands";
import { SearchField } from "../chrome/SearchField";
import { keepTextSelection } from "../workbench/SelectableAction";
import { ContinuousList, ListHandle, RowSource } from "../workbench/ContinuousList";
import { useContext, useLayoutEffect, useRef, useState } from "react";
import { compactFunctionName, hex32, mnemonicTone } from "../lib/format";
import { CallNode, FilterKind, REC_FLAG_FUNC_RETURN, TraceStep } from "../lib/types";
import { TraceEffects } from "./TraceEffects";

interface TracePanelProps {
	rows: RowSource<TraceStep>;
	ordinal: number | undefined;
	stepNavigation: number;
	searching: boolean;
	searchProgress?: SearchProgress;
	searchError?: string;
	onRetrySearch: () => void;
	stepCount: number;
	onJump: (step: number) => void;
	selectedStep: number;
	selectedCall: CallNode | null;
	filterKind: FilterKind;
	searchQuery: string;
	onSelectRow: (row: TraceStep) => void;
	onError: (message: string) => void;
	onFilterChange: (kind: FilterKind) => void;
	onSearchChange: (q: string) => void;
	onClearCallScope: () => void;
	onInspectMemory: (addr: bigint, size: number) => void;
}

const FILTERS: { id: FilterKind; label: string }[] = [
	{ id: "all", label: "All" },
	{ id: "calls", label: "Calls" },
	{ id: "mem", label: "Mem" },
	{ id: "svc", label: "SVC" },
	{ id: "events", label: "Events" },
];

function focusFilter(event: React.KeyboardEvent<HTMLDivElement>) {
	if (event.altKey || event.ctrlKey || event.metaKey || !(event.target instanceof HTMLButtonElement)) return;
	const group = event.currentTarget;
	const target = event.target;
	let next: Element | null;
	switch (event.key) {
		case "Home": next = group.firstElementChild; break;
		case "End": next = group.lastElementChild; break;
		case "ArrowLeft": next = target.previousElementSibling ?? group.lastElementChild; break;
		case "ArrowRight": next = target.nextElementSibling ?? group.firstElementChild; break;
		default: return;
	}
	event.preventDefault();
	if (next instanceof HTMLButtonElement) next.focus();
}

export function TracePanel({
	rows,
	ordinal, stepNavigation, searching, searchProgress, searchError, onRetrySearch, stepCount, onJump,
	selectedStep,
	selectedCall,
	filterKind,
	searchQuery,
	onSelectRow, onError,
	onFilterChange,
	onSearchChange,
	onClearCallScope,
	onInspectMemory,
}: TracePanelProps) {
	const notebook = useNotebook();
	const { range, setRange, invocation, selection } = useCallPanels();
	const { reveal, journal } = useReports();
	const menu = useContextMenu();
	const references = useOpenReferences();
	const openSlice = useContext(OpenSlice);
	const [branch, setBranch] = useState<TraceStep>();
	const [jump, setJump] = useState("");
	const [cursor, setCursor] = useState<{ load: RowSource<TraceStep>["load"]; index: number }>();
	const active = ordinal ?? (cursor?.load === rows.load ? cursor.index : -1);

	const countLabel = searching ? rows.count ? `${rows.count.toLocaleString()} found` : "Searching…"
		: searchError ? "Search failed"
		: `${rows.count.toLocaleString()} ${rows.count === 1 ? "row" : "rows"}`;

	const list = useRef<ListHandle<TraceStep>>(null);
	const heading = useRef<HTMLDivElement>(null);
	const requested = useRef<{ index: number } | null>(null);
	useLayoutEffect(() => () => { requested.current = null; }, [rows.load, stepNavigation]);
	function select(index: number, row: TraceStep) {
		requested.current = null;
		setCursor({ load: rows.load, index });
		onSelectRow(row);
	}
	function move(delta: number) {
		if (!rows.count) return;
		const index = Math.min(rows.count - 1, Math.max(0, (requested.current?.index ?? active) + delta));
		const cached = list.current?.rowAt(index);
		if (cached) {
			select(index, cached);
			return;
		}
		const request = { index };
		requested.current = request;
		void rows.load(index, 1).then(([row]) => {
			if (requested.current !== request) return;
			requested.current = null;
			if (row) select(index, row);
		}, error => {
			if (requested.current !== request) return;
			requested.current = null;
			onError(String(error));
		});
	}

	return (
		<section
			style={{ fontSize: "var(--cortex-code-size)" }}
			className="trace-panel flex h-full w-full flex-col bg-panel"
			onScrollCapture={event => {
				const target = event.target as HTMLElement;
				if (target.getAttribute("role") === "list") heading.current?.style.setProperty("--trace-scroll", -target.scrollLeft + "px");
			}}
		>
			{range && <div className="report-tools scope-bar">
				<span>{invocation && "Invocation #" + invocation.id + " · "}#{range[0].toLocaleString()} – #{(range[1]-1).toLocaleString()}</span>
				<button className="text-action" onClick={() => reveal("profiler")}>Profile</button>
				<button className="text-action" onClick={() => reveal("journal")}>Save view…</button>
				<button className="text-action" title={invocation && !selection ? "Show all invocations" : "Clear range"} onClick={() => setRange(undefined)}><X size={14}/></button>
			</div>}
			<header className="panel-tools trace-tools">
				<SearchField label="Filter instructions" placeholder="Filter trace" hint="Filter by instruction, offset, register, or address"
					value={searchQuery} onChange={onSearchChange} />
				<div className="segments" role="group" aria-label="Trace filters" onKeyDown={focusFilter}>
					{FILTERS.map(({ id, label }) => (
						<button key={id} type="button" aria-pressed={filterKind === id} tabIndex={filterKind === id ? 0 : -1}
							onClick={() => { if (filterKind !== id) onFilterChange(id); }}>
							{label}
						</button>
					))}
				</div>
				<div className="trace-navigation">
					<ReferenceBackButton />
					<div className="trace-count flex min-w-0 items-center gap-2 text-caption">
						{selectedCall && (
							<span className="trace-scope flex min-w-0 items-center gap-1 rounded bg-tone px-2 font-mono-code text-ink">
								<CallScope />
								<span className="min-w-0 truncate" title={notebook.name(selectedCall)}>{compactFunctionName(notebook.name(selectedCall))}</span>
								<button
									type="button"
									aria-label="Clear call scope" onClick={onClearCallScope}
									className="text-muted hover:text-ink"
								>
									<X className="h-3 w-3" />
								</button>
							</span>
						)}
						<span className="font-mono-code text-dim" role="status" aria-busy={searching}>{searching && <Spinner/>}{countLabel}</span>
					</div>
					<form className="search-field step-jump" onSubmit={event => {
						event.preventDefault();
						const step = Number(jump);
						if (jump.trim() && Number.isSafeInteger(step) && step >= 0 && step < stepCount) onJump(step);
					}}>
						<FitInput aria-label="Trace step number" placeholder="Go to step" type="number" inputMode="numeric" enterKeyHint="go"
							min={0} max={Math.max(0, stepCount - 1)} disabled={!stepCount} required
							value={jump} onChange={e => setJump(e.target.value)} />
						<md-icon-button type="submit" title="Go to step" aria-label="Go to step" disabled={!stepCount || !jump}>
							<ArrowRight size={15} aria-hidden="true" />
						</md-icon-button>
					</form>
				</div>
			</header>
			{searchProgress && <SearchStatus {...searchProgress}/>}
			{branch && <BranchDialog row={branch} close={() => setBranch(undefined)}/>}

			<div ref={heading} className="table-heading trace-columns grid items-center px-3 py-1">
				<span>Step</span>
				<span>Offset</span>
				<span>Insn</span>
				<span>Disassembly</span>
				<span>State / Memory / Calls</span>
			</div>

			{searchError && <div role="alert" className="flex items-center justify-between gap-3 px-3 py-2 text-ui text-error">
				<span className="min-w-0 wrap-anywhere">{searchError}</span>
				<md-filled-tonal-button className="shrink-0" onClick={onRetrySearch}>Retry</md-filled-tonal-button>
			</div>}
			{!searching && !searchError && !rows.count && stepCount > 0 && (searchQuery.trim() || filterKind !== "all") &&
				<p role="status" className="p-3 text-ui text-muted">No matching instructions in this scope.</p>}
			<ContinuousList ref={list} label="Trace instructions"
				resumeKey={!searching && !selectedCall && journal.key ? journal.key+".scroll."+journal.current.tid : undefined} source={rows} rowHeight={25} reveal={active} revealKey={stepNavigation}
				onKey={(e) => {
					if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
					e.preventDefault();
					move(e.key === "ArrowDown" ? 1 : -1);
				}}
				render={(row, index) => {
					const annotation = notebook.mark(row.tid,row.step);
					const place = { tid: row.tid, step: row.step, call: row.call_id };
					const actions = notebook.actions;
					const isSelected = row.step === selectedStep;
					const isFuncRet = (row.flags & REC_FLAG_FUNC_RETURN) !== 0;

					return (
						<div
							key={row.step} tabIndex={isSelected ? 0 : -1} aria-haspopup="menu"
							onKeyDown={keyboardContextMenu}
							onContextMenu={e => {
								const operand = (e.target as Element).closest<HTMLElement>("[data-register]");
								const origin = operand ? { panel: "trace" as const, tid: row.tid, step: row.step,
									register: Number(operand.dataset.register), width: Number(operand.dataset.width) } : null;
								menu(e, [
									references && origin && { icon: ListTree, label: "Register references…", run: () => references(origin) },
								], [
									actions && { icon: Bookmark, label: annotation?.bookmark ? "Remove bookmark" : "Add bookmark", run: () => actions.bookmark(place, !annotation?.bookmark) },
									actions && { icon: MessageSquare, label: annotation?.note ? "Edit note…" : "Add note…", run: () => actions.note(place) },
								], [
									branchDecision(row) && { icon: GitBranch, label: "Explain branch…", run: () => setBranch(row) },
									openSlice && { icon: FileOutput, label: "Export slice…", run: () => openSlice({
										tid: row.tid, step: row.step, after: true, forward: false,
										seed: { kind: "register", register: row.deltas[0]?.index ?? 0, width: 8 },
									}) },
								]);
							}}
							onClickCapture={keepTextSelection}
							onClick={() => select(index, row)}
							data-selected={isSelected} className="data-row trace-row grid h-full cursor-text trace-columns items-center px-3 font-mono-code"
						>
							<span className="trace-step-number" title={annotation?.note}>#{row.step}{annotation?.bookmark ? <Bookmark size={11} fill="currentColor"/> : annotation?.note && <MessageSquare size={11}/>}</span>
							<span
								className={`truncate pr-1 text-caption ${
									isFuncRet ? "text-branch" : "text-dim"
								}`}
							>
								{isFuncRet ? "CALLER" : `+${row.offset}`}
							</span>
							<span className="text-caption text-dim">{hex32(row.insn)}</span>

							<div className="min-w-0 truncate pr-2" title={row.mnemonic + (row.operands ? " " + row.operands : "")}>
								<span
									className={`trace-mnemonic mr-1.5 inline-block min-w-11 whitespace-pre ${mnemonicTone(
										row.mnemonic,
										row.call_is_external,
									)}`}
								>
									{row.mnemonic}{row.operands && " "}
								</span>
								<span className="text-body"><RegisterOperands row={row} select={() => select(index, row)} /></span>
							</div>

							<TraceEffects row={row} onInspect={(address, size) => {
								select(index, row);
								onInspectMemory(address, size);
							}}/>
						</div>
					);
				}} />
		</section>
	);
}
