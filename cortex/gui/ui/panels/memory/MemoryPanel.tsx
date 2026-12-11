import { useOpenReferences } from "../../references/ReferenceWorkspace";
import type { ByteRange } from "../../references/byteRange";
import { SearchField } from "../../chrome/SearchField";
import { SurfacePresence } from "../../chrome/SurfacePresence";
import { SelectableAction } from "../../workbench/SelectableAction";
import { ChevronLeft, ChevronRight, Layers, X } from "lucide-react";
import { useMemo, useState } from "react";
import { hex64, hexCompact } from "../../lib/format";
import { ADDRESS_LIMIT, BYTES_PER_ROW, MAX_MEMORY_ROWS, MemorySnapshot, memoryPageRows, parseAddress, searchMemory } from "../../lib/memory";
import {
	MemoryHighlight,
	MemorySearchMode,
	MemorySegment,
	REG_NAMES,
	TraceStep,
} from "../../lib/types";
import { MemoryHexGrid } from "./MemoryHexGrid";
import { MemoryRegions } from "./MemoryRegions";

interface MemoryPanelProps {
	image: boolean;
	onExitImage: () => void;
	snapshot: MemorySnapshot;
	segments: MemorySegment[];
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
	snapshot,
	segments,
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
	const showHistory = (range: ByteRange) => openReferences?.({ panel: "memory", address: hex64(range.address), length: range.length });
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

	const hits = useMemo(
		() => (query.trim() ? searchMemory(snapshot, mode, query) : []),
		[snapshot, mode, query],
	);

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

	const hasMatches = query.trim().length > 0 && mode !== "addr";

	return (
		<section
			style={{ fontSize: "var(--cortex-code-size)" }}
			className="relative flex h-full w-full flex-col bg-panel"
		>
			<div className="panel-tools memory-tools flex-wrap justify-between text-xs">
				<form onSubmit={handleSubmit} className="flex min-w-[12rem] flex-1 items-center gap-1.5">
					<div className="segments shrink-0 uppercase">
						{(["addr", "hex", "ascii"] as const).map((m) => (
							<button
								key={m}
								type="button"
								onClick={() => setMode(m)}
								aria-pressed={mode === m} className="uppercase"
							>
								{m}
							</button>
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

					{openReferences && <button type="button" className="text-action" title="Access history · click a byte or drag a range"
						onClick={() => showHistory(selection ?? { address: highlight?.addr ?? baseAddr, length: highlight?.length || 1 })}>History</button>}
					<label className="search-field memory-rows" title={`Rows per page (1–${MAX_MEMORY_ROWS.toLocaleString()})`}>
						Rows
						<input aria-label="Memory rows per page" type="text" inputMode="numeric"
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
						<span className="hidden sm:inline">Regions</span>
					</button>}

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

			{hasMatches && (
				<div className="flex max-h-24 flex-col border-b border-rule bg-subtle">
					<div className="flex items-center justify-between px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-muted">
						<span>Matches ({hits.length})</span>
						<button
							type="button"
							onClick={clearSearch}
							className="text-muted hover:text-ink"
						>
							Clear
						</button>
					</div>
					<div className="flex flex-wrap gap-1 overflow-y-auto px-2.5 pb-1.5 font-mono-code text-[10.5px]">
						{hits.length === 0 ? (
							<span className="text-dim">未找到匹配项</span>
						) : (
							hits.map((h, i) => (
								<SelectableAction
									key={i}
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
					selection={selection} onSelect={range => setPicked({ base: baseAddr, range })} onHistory={openReferences ? showHistory : undefined}
					snapshot={snapshot}
					baseAddr={baseAddr}
					rows={shownRows}
					highlight={highlight}
				/>

				<SurfacePresence>{!image && showRegions && (
					<MemoryRegions
						segments={segments}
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
