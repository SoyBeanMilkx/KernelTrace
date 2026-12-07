import { ChevronLeft, ChevronRight, Layers, Search, X } from "lucide-react";
import { useMemo, useState } from "react";
import { hex64, hexCompact } from "../../lib/format";
import { MemorySnapshot, parseHexAddress, searchMemory } from "../../lib/memory";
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
	snapshot: MemorySnapshot;
	segments: MemorySegment[];
	row: TraceStep | null;
	baseAddr: number;
	highlight: MemoryHighlight | null;
	onFocusMemory: (addr: number, length?: number, kind?: "cursor" | "match") => void;
	onClearHighlight: () => void;
}

const ROWS_PER_PAGE = 14;
const QUICK_REGS = [31, 0, 1, 2, 29];

export function MemoryPanel({
	snapshot,
	segments,
	row,
	baseAddr,
	highlight,
	onFocusMemory,
	onClearHighlight,
}: MemoryPanelProps) {
	const [mode, setMode] = useState<MemorySearchMode>("addr");
	const [query, setQuery] = useState<string>("");
	const [bytesPerRow, setBytesPerRow] = useState<8 | 16>(16);
	const [showRegions, setShowRegions] = useState<boolean>(false);

	const hits = useMemo(
		() => (query.trim() ? searchMemory(snapshot, mode, query) : []),
		[snapshot, mode, query],
	);

	function handleSubmit(e: React.FormEvent) {
		e.preventDefault();
		if (mode === "addr") {
			const addr = parseHexAddress(query);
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

	const pageBytes = ROWS_PER_PAGE * bytesPerRow;
	const hasMatches = query.trim().length > 0 && mode !== "addr";

	return (
		<section
			style={{ fontSize: "var(--cortex-code-size)" }}
			className="relative flex h-full w-full flex-col bg-white"
		>
			<div className="flex flex-wrap items-center justify-between gap-1.5 border-b border-[#eceef2] bg-[#f8f9fa] px-2.5 py-1.5 text-xs">
				<form onSubmit={handleSubmit} className="flex min-w-0 flex-1 items-center gap-1.5">
					<div className="flex shrink-0 rounded bg-[#eaecf0] p-0.5 text-[10.5px]">
						{(["addr", "hex", "ascii"] as const).map((m) => (
							<button
								key={m}
								type="button"
								onClick={() => setMode(m)}
								className={`rounded-xs px-1.5 py-0.5 uppercase transition ${
									mode === m
										? "bg-white text-[#111214] shadow-2xs"
										: "text-[#6b707a] hover:text-[#111214]"
								}`}
							>
								{m}
							</button>
						))}
					</div>

					<div className="relative flex min-w-28 max-w-56 flex-1 items-center">
						<Search className="pointer-events-none absolute left-2 h-3 w-3 text-[#8b919d]" />
						<input
							type="text"
							value={query}
							onChange={(e) => {
								const next = e.target.value;
								setQuery(next);
								if (!next.trim() && highlight?.kind === "match") {
									onClearHighlight();
								}
							}}
							placeholder={
								mode === "addr"
									? "0x77e249b480"
									: mode === "hex"
										? "4b 54 52 43 / ??"
										: "/proc/self/maps"
							}
							className="w-full rounded bg-[#eceef2] py-1 pl-6 pr-6 font-mono-code text-[11px] text-[#111214] placeholder:text-[#9ca2ae] transition focus:bg-white focus:outline-none focus:ring-1 focus:ring-[#c4c8d1]"
						/>
						{query && (
							<button
								type="button"
								onClick={clearSearch}
								className="absolute right-1.5 text-[#8b919d] hover:text-[#111214]"
							>
								<X className="h-3 w-3" />
							</button>
						)}
					</div>
				</form>

				<div className="flex items-center gap-1">
					{row && (
						<div className="flex items-center gap-0.5">
							{QUICK_REGS.map((idx) => {
								const val = row.regs[idx] ?? 0;
								if (val < 0x10000000) {
									return null;
								}
								return (
									<button
										key={idx}
										type="button"
										onClick={() => onFocusMemory(val, 1, "cursor")}
										className="rounded px-1.5 py-0.5 font-mono-code text-[10.5px] text-[#525866] hover:bg-[#e6e8ed] hover:text-[#111214]"
										title={hex64(val)}
									>
										{REG_NAMES[idx]}
									</button>
								);
							})}
						</div>
					)}

					<button
						type="button"
						onClick={() => setBytesPerRow((v) => (v === 16 ? 8 : 16))}
						className="rounded bg-[#eceef2] px-1.5 py-0.5 font-mono-code text-[10.5px] text-[#3f434a] hover:bg-[#dfe2e8]"
						title="Toggle 8 / 16 bytes per row"
					>
						{bytesPerRow}B
					</button>

					<button
						type="button"
						onClick={() => setShowRegions((v) => !v)}
						className={`flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] transition ${
							showRegions
								? "bg-[#e2e5eb] text-[#111214]"
								: "text-[#525866] hover:bg-[#e8eaee] hover:text-[#111214]"
						}`}
						title="Observed memory regions"
					>
						<Layers className="h-3 w-3" />
						<span className="hidden sm:inline">Regions</span>
					</button>

					<button
						type="button"
						onClick={() => onFocusMemory(Math.max(0, baseAddr - pageBytes), 0)}
						className="rounded p-0.5 text-[#525866] hover:bg-[#e8eaee] hover:text-[#111214]"
						title="Previous page"
					>
						<ChevronLeft className="h-3.5 w-3.5" />
					</button>
					<button
						type="button"
						onClick={() => onFocusMemory(baseAddr + pageBytes, 0)}
						className="rounded p-0.5 text-[#525866] hover:bg-[#e8eaee] hover:text-[#111214]"
						title="Next page"
					>
						<ChevronRight className="h-3.5 w-3.5" />
					</button>
				</div>
			</div>

			{hasMatches && (
				<div className="flex max-h-24 flex-col border-b border-[#eceef2] bg-[#fafafa]">
					<div className="flex items-center justify-between px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#737984]">
						<span>Matches ({hits.length})</span>
						<button
							type="button"
							onClick={clearSearch}
							className="text-[#737984] hover:text-[#111214]"
						>
							Clear
						</button>
					</div>
					<div className="flex flex-wrap gap-1 overflow-y-auto px-2.5 pb-1.5 font-mono-code text-[10.5px]">
						{hits.length === 0 ? (
							<span className="text-[#9ca2ae]">未找到匹配项</span>
						) : (
							hits.map((h, i) => (
								<button
									key={i}
									type="button"
									onClick={() => onFocusMemory(h.addr, h.length, "match")}
									className="rounded bg-[#eceef2] px-1.5 py-0.5 text-[#111214] hover:bg-[#dfe2e8]"
									title={h.preview}
								>
									{hexCompact(h.addr)}
									<span className="ml-1 text-[#737984]">
										{h.lastStep !== null ? `#${h.lastStep}` : "static"}
									</span>
								</button>
							))
						)}
					</div>
				</div>
			)}

			<div className="relative flex min-h-0 flex-1 overflow-hidden">
				<MemoryHexGrid
					snapshot={snapshot}
					baseAddr={baseAddr}
					rowsPerPage={ROWS_PER_PAGE}
					bytesPerRow={bytesPerRow}
					highlight={highlight}
				/>

				{showRegions && (
					<MemoryRegions
						segments={segments}
						regionBases={snapshot.regionBases}
						onSelect={(addr) => {
							onFocusMemory(addr, 1, "cursor");
							setShowRegions(false);
						}}
						onClose={() => setShowRegions(false)}
					/>
				)}
			</div>
		</section>
	);
}
