import { byteAscii, byteHex, hex64 } from "../../lib/format";
import { MemorySnapshot } from "../../lib/memory";
import { MemoryHighlight } from "../../lib/types";

interface MemoryHexGridProps {
	snapshot: MemorySnapshot;
	baseAddr: number;
	rowsPerPage: number;
	bytesPerRow: 8 | 16;
	highlight: MemoryHighlight | null;
}

export function MemoryHexGrid({
	snapshot,
	baseAddr,
	rowsPerPage,
	bytesPerRow,
	highlight,
}: MemoryHexGridProps) {
	const rowIndices = Array.from({ length: rowsPerPage }, (_, i) => i);
	const colIndices = Array.from({ length: bytesPerRow }, (_, i) => i);
	const hexColWidth = bytesPerRow === 16 ? "w-[388px]" : "w-[190px]";

	function isHighlighted(addr: number): boolean {
		if (!highlight) {
			return false;
		}
		return addr >= highlight.addr && addr < highlight.addr + highlight.length;
	}

	return (
		<div className="min-w-0 flex-1 overflow-auto px-3 py-1.5 font-mono-code text-[11.5px]">
			<div className="mb-1 flex items-center text-[10px] font-semibold uppercase text-[#8b919d]">
				<span className="w-32 shrink-0 tracking-wider">Address</span>
				<div className={`flex ${hexColWidth} shrink-0 items-center`}>
					{colIndices.map((c) => {
						const gap = bytesPerRow === 16 && c === 7 ? "mr-3" : "mr-1";
						return (
							<span key={c} className={`inline-block w-[19px] text-center ${gap}`}>
								{byteHex(c)}
							</span>
						);
					})}
				</div>
				<span className="border-l border-transparent pl-2.5 tracking-wider">ASCII</span>
			</div>

			<div className="space-y-0.5">
				{rowIndices.map((r) => {
					const rowAddr = baseAddr + r * bytesPerRow;
					return (
						<div key={r} className="flex items-center leading-5">
							<span className="w-32 shrink-0 text-[#8b919d]">{hex64(rowAddr)}</span>

							<div className={`flex ${hexColWidth} shrink-0 items-center`}>
								{colIndices.map((c) => {
									const addr = rowAddr + c;
									const cell = snapshot.bytes.get(addr);
									const touched = snapshot.touchedAtStep.has(addr);
									const hl = isHighlighted(addr);
									const gap = bytesPerRow === 16 && c === 7 ? "mr-3" : "mr-1";

									let cls = "text-[#cfd3dc]";
									if (cell) {
										if (touched) {
											cls = cell.isWrite
												? "bg-[#fef3c7] text-[#b45309]"
												: "bg-[#e5e7ec] text-[#111214]";
										} else if (hl) {
											cls = "bg-[#e8f0fe] text-[#1d4ed8]";
										} else if (cell.lastStep !== null) {
											cls = "text-[#111214]";
										} else {
											cls = "text-[#6b707a]";
										}
									} else if (hl) {
										cls = "bg-[#f0f4ff] text-[#93c5fd]";
									}

									return (
										<span
											key={c}
											title={
												cell
													? `${hex64(addr)} = 0x${byteHex(cell.value)}${
															cell.lastStep !== null
																? ` (step #${cell.lastStep})`
																: " (static)"
														}`
													: `${hex64(addr)} (unobserved)`
											}
											className={`inline-block w-[19px] rounded-xs text-center ${gap} ${cls}`}
										>
											{cell ? byteHex(cell.value) : "--"}
										</span>
									);
								})}
							</div>

							<div className="flex items-center border-l border-[#eceef2] pl-2.5 tracking-normal">
								{colIndices.map((c) => {
									const addr = rowAddr + c;
									const cell = snapshot.bytes.get(addr);
									const touched = snapshot.touchedAtStep.has(addr);
									const hl = isHighlighted(addr);

									let cls = "text-[#d4d7de]";
									if (cell) {
										if (touched) {
											cls = cell.isWrite
												? "bg-[#fef3c7] text-[#b45309]"
												: "bg-[#e5e7ec] text-[#111214]";
										} else if (hl) {
											cls = "bg-[#e8f0fe] text-[#1d4ed8]";
										} else {
											cls = "text-[#2c3038]";
										}
									} else if (hl) {
										cls = "bg-[#f0f4ff] text-[#93c5fd]";
									}

									return (
										<span key={c} className={`inline-block w-[7.5px] text-center ${cls}`}>
											{cell ? byteAscii(cell.value) : "·"}
										</span>
									);
								})}
							</div>
						</div>
					);
				})}
			</div>
		</div>
	);
}
