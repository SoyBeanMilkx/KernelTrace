import { useReports } from "../reports/Workspace";
import { useCallPanels } from "../state/panelContexts";
import { CallScope } from "../chrome/CallScope";
import { ArrowRight, Bookmark, FileOutput, GitBranch, ListTree, MessageSquare, X } from "lucide-react";
import { useNotebook } from "../analysis/Notebook";
import { BranchDialog } from "../analysis/BranchDetail";
import { keyboardContextMenu, useContextMenu } from "../chrome/ContextMenu";
import { branchDecision } from "../analysis/branch";
import { OpenSlice } from "../taint/SliceDialog";
import { FitInput, FitLabel } from "../chrome/FitText";
import { ReferenceBackButton, useOpenReferences } from "../references/ReferenceWorkspace";
import { RegisterOperands } from "../references/RegisterOperands";
import { SearchField } from "../chrome/SearchField";
import { SelectableAction, keepTextSelection } from "../workbench/SelectableAction";
import { ContinuousList, ListHandle, RowSource } from "../workbench/ContinuousList";
import { useContext, useLayoutEffect, useRef, useState } from "react";
import { eventBadges, formatBytes, hex32, hexCompact, mnemonicTone } from "../lib/format";
import { CallNode, FilterKind, REC_FLAG_FUNC_RETURN, TraceStep } from "../lib/types";
import { accessRanges } from "./StepAccesses";

interface TracePanelProps {
	rows: RowSource<TraceStep>;
	ordinal: number | undefined;
	stepNavigation: number;
	searching: boolean;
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

export function TracePanel({
	rows,
	ordinal, stepNavigation, searching, searchError, onRetrySearch, stepCount, onJump,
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
	const { range, setRange } = useCallPanels();
	const { reveal, journal } = useReports();
	const menu = useContextMenu();
	const references = useOpenReferences();
	const openSlice = useContext(OpenSlice);
	const [branch, setBranch] = useState<TraceStep>();
	const [jump, setJump] = useState("");
	const [cursor, setCursor] = useState<{ source: RowSource<TraceStep>; index: number }>();
	const active = ordinal ?? (cursor?.source === rows ? cursor.index : -1);

	const list = useRef<ListHandle<TraceStep>>(null);
	const requested = useRef<{ index: number } | null>(null);
	useLayoutEffect(() => () => { requested.current = null; }, [rows, stepNavigation]);
	function select(index: number, row: TraceStep) {
		requested.current = null;
		setCursor({ source: rows, index });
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
		>
			{range && <div className="report-tools scope-bar">
				<span>#{range[0].toLocaleString()} – #{(range[1]-1).toLocaleString()}</span>
				<button className="text-action" onClick={() => reveal("profiler")}>Profile</button>
				<button className="text-action" onClick={() => reveal("journal")}>Save view…</button>
				<button className="text-action" title="Clear range" onClick={() => setRange(undefined)}><X size={14}/></button>
			</div>}
			<header className="panel-tools trace-tools">
				<SearchField label="Filter instructions" placeholder="Filter trace" hint="Filter by instruction, offset, register, or address"
					value={searchQuery} onChange={onSearchChange} />
				<md-chip-set aria-label="Trace filters">
					{FILTERS.map(f => <md-filter-chip key={f.id} label={f.label} selected={filterKind === f.id}
						onClick={event => {
							if (filterKind === f.id) event.preventDefault();
							else onFilterChange(f.id);
						}} />)}
				</md-chip-set>
				<div className="trace-navigation">
					<ReferenceBackButton />
					<div className="trace-count flex min-w-0 items-center gap-2 text-[11px]">
						{selectedCall && (
							<span className="trace-scope flex min-w-0 items-center gap-1 rounded bg-tone px-2 font-mono-code text-ink">
								<CallScope />
								<FitLabel className="scope-name" title={notebook.name(selectedCall)}>{notebook.name(selectedCall)}</FitLabel>
								<button
									type="button"
									aria-label="Clear call scope" onClick={onClearCallScope}
									className="text-muted hover:text-ink"
								>
									<X className="h-3 w-3" />
								</button>
							</span>
						)}
						<span className="font-mono-code text-dim">{searching ? "Searching…" : searchError ? "Search failed" : selectedCall?.total_steps === 0 ? "No recorded body" : `${rows.count.toLocaleString()} rows`}</span>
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
			{branch && <BranchDialog row={branch} close={() => setBranch(undefined)}/>}

			<div className="table-heading trace-columns grid items-center px-3 py-1 font-mono-code text-[10px] font-semibold uppercase tracking-wider text-muted">
				<span>Step</span>
				<span>Offset</span>
				<span>Insn</span>
				<span>Disassembly</span>
				<span>State / Memory / Calls</span>
			</div>

			{searchError && <div role="alert" className="flex items-center justify-between gap-3 px-3 py-2 text-xs text-error">
				<span className="min-w-0 wrap-anywhere">{searchError}</span>
				<md-filled-tonal-button className="shrink-0" onClick={onRetrySearch}>Retry</md-filled-tonal-button>
			</div>}
			<ContinuousList ref={list} label="Trace instructions"
				resumeKey={!selectedCall && journal.key ? journal.key+".scroll."+journal.current.tid : undefined} source={rows} rowHeight={25} reveal={active} revealKey={stepNavigation}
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
					const labels = eventBadges(row.flags);
					const ranges = accessRanges(row.mem);
					const range = ranges[0];
					const m = range?.first;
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
								className={`truncate pr-1 text-[11px] ${
									isFuncRet ? "text-branch" : "text-muted"
								}`}
							>
								{isFuncRet ? "CALLER" : `+${row.offset}`}
							</span>
							<span className="text-[11px] text-dim">{hex32(row.insn)}</span>

							<div className="min-w-0 truncate pr-2">
								<span
									className={`mr-1.5 inline-block min-w-11 whitespace-pre ${mnemonicTone(
										row.mnemonic,
										row.call_is_external,
									)}`}
								>
									{row.mnemonic}{row.operands && " "}
								</span>
								<span className="text-body"><RegisterOperands row={row} select={() => select(index, row)} /></span>
							</div>

							<div className="flex min-w-0 items-center gap-1.5 overflow-hidden text-[11px]">
								{labels.map((b) => (
									<span
										key={b.label}
										className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] leading-none ${b.cls}`}
									>
										{b.label}
									</span>
								))}

								{row.call_target && (
									<span className="flex min-w-0 items-center gap-1">
										<span className="shrink-0 text-muted">-&gt;</span>
										<span
											title={row.call_target}
											className={`truncate rounded px-1.5 leading-4 ${
												row.call_is_external
													? "bg-external-surface text-external"
													: "bg-call-surface text-call"
											}`}
										>
											{row.call_target}
										</span>
									</span>
								)}

								{row.svc && (
									<span className="shrink-0 text-event">
										svc#{row.svc.number} {row.svc.name}
										{row.svc.ret !== null ? ` = ${BigInt(row.svc.ret)}` : ""}
									</span>
								)}

								{m && (
									<SelectableAction
										title={range.count > 1 ? `Snapshot · ${range.size.toLocaleString()} B at ${m.addr}` : undefined}
										onClick={(e) => {
											e.stopPropagation();
											select(index, row);
											onInspectMemory(BigInt(m.addr), range.count > 1 ? range.size : 0);
										}}
										className="shrink-0 rounded text-[10.5px] text-body transition hover:text-ink"
									>
										[{hexCompact(m.addr)}]{" "}
										<span
											className={
												m.kind === "write"
													? "text-(color:--cortex-memory-write-color)"
													: "text-(color:--cortex-memory-read-color)"
											}
										>
											{m.kind === "snapshot" ? "Snapshot" : m.kind === "write" ? "<=" : "=>"}
										</span>{" "}
										{range.count > 1 ? formatBytes(range.size) : m.value === null ? "?" : hexCompact(m.value)}
										{ranges.length > 1 && ` +${ranges.length - 1}`}
									</SelectableAction>
								)}

								{row.deltas.slice(0, 2).map((d) => (
									<span key={d.index} className="truncate text-muted">
										<span className="text-ink">{d.name}</span>=
										{hexCompact(d.after)}
									</span>
								))}
							</div>
						</div>
					);
				}} />
		</section>
	);
}
