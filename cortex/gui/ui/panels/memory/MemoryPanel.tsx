import { LoadingOverlay, Spinner } from "../../chrome/Progress";
import { useConditionSearch } from "../../analysis/Workspace";
import { FitButton, FitInput, FitLabel } from "../../chrome/FitText";
import { useOpenReferences } from "../../references/ReferenceWorkspace";
import type { ByteRange } from "../../references/byteRange";
import { SearchField } from "../../chrome/SearchField";
import { SurfacePresence } from "../../chrome/SurfacePresence";
import { SelectableAction } from "../../workbench/SelectableAction";
import { ChevronLeft, ChevronRight, Layers, X } from "lucide-react";
import { useMemorySearch } from "./useMemorySearch";
import { useState } from "react";
import { byteHex, hex64, hexCompact } from "../../lib/format";
import { ADDRESS_LIMIT, BYTES_PER_ROW, MAX_MEMORY_ROWS, MemorySnapshot, memoryPageRows, parseAddress } from "../../lib/memory";
import {
	MemoryHighlight,
	MemorySearchMode,
	REG_NAMES,
	TraceStep,
} from "../../lib/types";
import { MemoryHexGrid } from "./MemoryHexGrid";
import { MemoryRegions } from "./MemoryRegions";

interface MemoryPanelProps {
	image: boolean;
	onExitImage: () => void;
	snapshot: MemorySnapshot;
	pending: boolean;
	row: TraceStep | null;
	baseAddr: bigint;
	rows: number;
	onRowsChange: (rows: number) => void;
	highlight: MemoryHighlight | null;
	onFocusMemory: (addr: bigint, length?: number, kind?: "cursor" | "match") => void;
	onClearHighlight: () => void;
}

const QUICK_REGS = [31, 0, 1, 2, 29];

export function MemoryPanel({
	image, onExitImage,
	snapshot, pending,
	row,
	baseAddr,
	rows,
	onRowsChange,
	highlight,
	onFocusMemory,
	onClearHighlight,
}: MemoryPanelProps) {
	const openReferences = useOpenReferences();
	const [picked, setPicked] = useState<{ base: bigint; range: ByteRange } | null>(null);
	const selection = picked?.base === baseAddr ? picked.range : null;
	const openSearch = useConditionSearch();
	const tags = snapshot.tags ?? [];
	const observed = (address: bigint) => tags.length === 1 ? (BigInt(tags[0]) << 56n) | address : address;
	const showHistory = (range: ByteRange) => openReferences?.({ panel: "memory", address: hex64(observed(range.address)), length: range.length });
	const [mode, setMode] = useState<MemorySearchMode>("addr");
	const [query, setQuery] = useState<string>("");
	const pageBytes = rows * BYTES_PER_ROW;
	const address = baseAddr;
	const shownRows = memoryPageRows(address, rows);
	function turnPage(forward: boolean) {
		const next = forward ? address + BigInt(pageBytes) : address - BigInt(pageBytes);
		onFocusMemory(next < 0n ? 0n : next, 0, "cursor");
	}
	const [showRegions, setShowRegions] = useState<boolean>(false);

	const search = useMemorySearch(snapshot, image, row, mode, query);
	const { hits, page } = search;

	function handleSubmit(e: React.FormEvent) {
		e.preventDefault();
		if (mode === "addr") {
			const addr = parseAddress(query);
			if (addr !== null) {
				onFocusMemory(addr, 1, "cursor");
			}
			return;
		}
		if (hits.length > 0) {
			onFocusMemory(hits[0].addr, hits[0].length, "match");
		}
	}

	function clearSearch() {
		setQuery("");
		if (highlight?.kind === "match") {
			onClearHighlight();
		}
	}

	const hasMatches = (mode === "text" ? query : query.trim()).length > 0 && mode !== "addr";

	return (
		<section
			style={{ fontSize: "var(--cortex-code-size)" }}
			className="relative flex h-full w-full flex-col bg-panel"
		>
			<div className="panel-tools memory-tools flex-wrap justify-between text-ui">
				<form onSubmit={handleSubmit} className="memory-query">
					<div className="segments uppercase">
						{(["addr", "hex", "text"] as const).map((m) => (
							<FitButton
								key={m}
								type="button"
								onClick={() => setMode(m)}
								aria-pressed={mode === m} className="uppercase"
							>
								{m === "text" ? "UTF-8" : m}
							</FitButton>
						))}
					</div>

					<SearchField label={`Memory ${mode} search`} value={query} className="memory-search"
						placeholder={mode === "addr" ? "0x77e249b480" : mode === "hex" ? "4b 54 52 43 / ??" : "/proc/self/maps"}
						onChange={value => { if (value) setQuery(value); else clearSearch(); }} />
				</form>

				<div className="flex min-w-0 flex-wrap items-center gap-1">
					{!image && row && (
						<div className="flex items-center gap-0.5">
							{QUICK_REGS.map((idx) => {
								const val = BigInt(row.regs[idx] ?? 0);
								if (val < 0x10000000n) {
									return null;
								}
								return (
									<button
										key={idx}
										type="button"
										onClick={() => onFocusMemory(val, 1, "cursor")}
										className="text-action font-mono-code"
										title={hex64(val)}
									>
										{REG_NAMES[idx]}
									</button>
								);
							})}
						</div>
					)}

					<label className="search-field memory-rows" title={`Rows per page (1–${MAX_MEMORY_ROWS.toLocaleString()})`}>
						Rows
						<FitInput aria-label="Memory rows per page" type="text" inputMode="numeric"
							key={rows} defaultValue={rows} onFocus={e => e.currentTarget.select()}
							onBlur={e => {
								const text = e.currentTarget.value.trim();
								const value = Number(text);
								const next = /^\d+$/.test(text) && value >= 1 && value <= MAX_MEMORY_ROWS ? value : rows;
								e.currentTarget.value = String(next);
								if (next !== rows) onRowsChange(next);
							}}
							onKeyDown={e => {
								if (e.nativeEvent.isComposing) return;
								if (e.key === "Escape") e.currentTarget.value = String(rows);
								if (e.key === "Escape" || e.key === "Enter") { e.preventDefault(); e.currentTarget.blur(); }
							}} />
					</label>

					{image ? <button type="button" className="text-action" title="Return to trace memory" onClick={onExitImage}>
						SO image <X size={12} />
					</button> : <button
						type="button"
						onClick={() => setShowRegions((v) => !v)}
						className="text-action" aria-expanded={showRegions}
						title="Observed memory regions"
					>
						<Layers className="h-3 w-3" />
						<FitLabel>Regions</FitLabel>
					</button>}

					{tags.length === 1 && <button type="button" className="font-mono-code text-caption text-action"
						title={`Show recorded address ${hex64(observed(baseAddr))}`}
						onClick={() => onFocusMemory(observed(baseAddr), 1, "cursor")}>TBI 0x{byteHex(tags[0])}</button>}
					{!image && row && <span className="font-mono-code text-caption text-muted"
						title="Last known bytes in this thread and recording segment, including the selected step">T{row.tid} · through #{row.step}</span>}
					<md-icon-button
						type="button"
						disabled={address === 0n} onClick={() => turnPage(false)}
						title="Previous page" aria-label="Previous page"
					>
						<ChevronLeft className="h-3.5 w-3.5" />
					</md-icon-button>
					<md-icon-button
						type="button"
						disabled={address + BigInt(pageBytes) >= ADDRESS_LIMIT} onClick={() => turnPage(true)}
						title="Next page" aria-label="Next page"
					>
						<ChevronRight className="h-3.5 w-3.5" />
					</md-icon-button>
				</div>
			</div>

			{tags.length > 1 && <div className="flex shrink-0 items-center gap-2 overflow-x-auto whitespace-nowrap border-b border-rule bg-subtle px-3 py-1 text-ui">
				<span className="text-muted">Multiple address tags. Select a tag to view bytes</span>
				{tags.map(tag => <button key={tag} className="font-mono-code text-action" type="button"
					onClick={() => onFocusMemory((BigInt(tag) << 56n) | baseAddr, 1, "cursor")}>0x{byteHex(tag)}</button>)}
			</div>}

			{hasMatches && (
				<div className="flex max-h-24 flex-col border-b border-rule bg-subtle">
					<div className="flex flex-wrap items-center justify-between gap-x-2 px-3 py-1 section-label">
						<span>{search.all ? (search.busy ? <><Spinner/>Searching…</> : "All ranges") : `This page · ${search.total?.toLocaleString()} matches`}</span>
						{search.canScan && <button className="text-action" type="button" onClick={search.toggle}>
							{search.busy ? "Stop" : search.all ? "This page" : "All ranges"}
						</button>}
						{(page > 0 || search.hasNext) && <span className="flex items-center gap-2">
							<button type="button" aria-label="Previous matches" disabled={!page || search.busy} onClick={search.previous}>‹</button>
							{page + 1}{search.total !== null && "/" + Math.ceil(search.total / 64)}
							<button type="button" aria-label="Next matches" disabled={!search.hasNext || search.busy} onClick={search.next}>›</button>
						</span>}
						<button
							type="button"
							onClick={clearSearch}
							className="text-muted hover:text-ink"
						>
							Clear
						</button>
					</div>
					<div className="flex flex-wrap gap-1 overflow-y-auto px-2.5 pb-1.5 font-mono-code text-caption">
						{hits.length === 0 ? (
							<span className="text-dim">{search.busy ? "Scanning known bytes…" : search.all ? "No further matches" : "No matches on this page"}</span>
						) : (
							hits.map(h => (
								<SelectableAction
									key={String(h.addr)}
									onClick={() => onFocusMemory(h.addr, h.length, "match")}
									className="rounded bg-tone px-1.5 py-0.5 text-ink hover:bg-hover"
									title={h.preview}
								>
									{hexCompact(h.addr)}
									<span className="ml-1 text-muted">
										{h.lastStep !== null ? `#${h.lastStep}` : "static"}
									</span>
								</SelectableAction>
							))
						)}
					</div>
				</div>
			)}

			<div className="relative flex min-h-0 flex-1 overflow-hidden">
				<MemoryHexGrid
					onSearch={!image && openSearch ? range => openSearch({ address: hex64(observed(range.address)), length: range.length }) : undefined}
					selection={selection} onSelect={range => setPicked({ base: baseAddr, range })} onHistory={openReferences ? showHistory : undefined}
					snapshot={snapshot}
					baseAddr={baseAddr}
					rows={shownRows}
					highlight={highlight}
				/>

				{pending && <LoadingOverlay label="Reading memory…"/>}
				<SurfacePresence>{!image && showRegions && (
					<MemoryRegions
						regionBases={snapshot.regionBases}
						onSelect={(addr) => {
							onFocusMemory(addr, 1, "cursor");
							setShowRegions(false);
						}}
						onClose={() => setShowRegions(false)}
					/>
				)}</SurfacePresence>
			</div>
		</section>
	);
}
