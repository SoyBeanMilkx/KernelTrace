import { SelectableAction } from "../../workbench/SelectableAction";
import { X } from "lucide-react";
import { hexCompact } from "../../lib/format";
import { MemorySegment } from "../../lib/types";

interface MemoryRegionsProps {
	segments: MemorySegment[];
	regionBases: bigint[];
	onSelect: (addr: bigint) => void;
	onClose: () => void;
}

export function MemoryRegions({
	segments,
	regionBases,
	onSelect,
	onClose,
}: MemoryRegionsProps) {
	const extraBases = regionBases.filter(
		(b) => !segments.some((s) => s.base - b < 256n && b - s.base < 256n),
	);

	return (
		<div className="memory-regions absolute bottom-2 right-2 top-2 z-20 flex w-60 flex-col overflow-hidden">
			<div className="flex items-center justify-between border-b border-rule px-2.5 py-1.5 text-[10px] font-semibold uppercase tracking-wider text-muted">
				<span>Regions</span>
				<md-icon-button
					type="button"
					aria-label="Close regions" onClick={onClose}
				>
					<X className="h-3 w-3" />
				</md-icon-button>
			</div>

			<div className="flex-1 overflow-y-auto p-1 font-mono-code text-[11px]">
				{segments.map((seg, i) => (
					<SelectableAction
						key={i}
						onClick={() => onSelect(seg.base)}
						className="flex w-full flex-col rounded px-2 py-1 text-left hover:bg-hover"
					>
						<span className="truncate text-ink">{seg.label}</span>
						<span className="text-[10px] text-dim">
							{hexCompact(seg.base)} ({seg.bytes.length}B)
						</span>
					</SelectableAction>
				))}

				{extraBases.map((b) => (
					<SelectableAction
						key={b.toString()}
						onClick={() => onSelect(b)}
						className="flex w-full flex-col rounded px-2 py-1 text-left hover:bg-hover"
					>
						<span className="text-ink">trace observed</span>
						<span className="text-[10px] text-dim">{hexCompact(b)}</span>
					</SelectableAction>
				))}
			</div>
		</div>
	);
}
