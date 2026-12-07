import { X } from "lucide-react";
import { hexCompact } from "../../lib/format";
import { MemorySegment } from "../../lib/types";

interface MemoryRegionsProps {
	segments: MemorySegment[];
	regionBases: number[];
	onSelect: (addr: number) => void;
	onClose: () => void;
}

export function MemoryRegions({
	segments,
	regionBases,
	onSelect,
	onClose,
}: MemoryRegionsProps) {
	const extraBases = regionBases.filter(
		(b) => !segments.some((s) => Math.abs(s.base - b) < 256),
	);

	return (
		<div className="absolute bottom-2 right-2 top-2 z-20 flex w-60 flex-col rounded-md bg-white shadow-lg ring-1 ring-black/10">
			<div className="flex items-center justify-between border-b border-[#eceef2] px-2.5 py-1.5 text-[10px] font-semibold uppercase tracking-wider text-[#737984]">
				<span>Regions</span>
				<button
					type="button"
					onClick={onClose}
					className="rounded p-0.5 text-[#737984] hover:bg-[#eff0f3] hover:text-[#111214]"
				>
					<X className="h-3 w-3" />
				</button>
			</div>

			<div className="flex-1 overflow-y-auto p-1 font-mono-code text-[11px]">
				{segments.map((seg, i) => (
					<button
						key={i}
						type="button"
						onClick={() => onSelect(seg.base)}
						className="flex w-full flex-col rounded px-2 py-1 text-left hover:bg-[#f0f1f4]"
					>
						<span className="truncate text-[#111214]">{seg.label}</span>
						<span className="text-[10px] text-[#8b919d]">
							{hexCompact(seg.base)} ({seg.bytes.length}B)
						</span>
					</button>
				))}

				{extraBases.map((b) => (
					<button
						key={b}
						type="button"
						onClick={() => onSelect(b)}
						className="flex w-full flex-col rounded px-2 py-1 text-left hover:bg-[#f0f1f4]"
					>
						<span className="text-[#2c3038]">trace observed</span>
						<span className="text-[10px] text-[#8b919d]">{hexCompact(b)}</span>
					</button>
				))}
			</div>
		</div>
	);
}
