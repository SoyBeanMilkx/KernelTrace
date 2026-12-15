import { SelectableAction } from "../../workbench/SelectableAction";
import { X } from "lucide-react";
import { hexCompact } from "../../lib/format";

interface MemoryRegionsProps {
	regionBases: bigint[];
	onSelect: (addr: bigint) => void;
	onClose: () => void;
}

export function MemoryRegions({
	regionBases,
	onSelect,
	onClose,
}: MemoryRegionsProps) {
	return (
		<div className="memory-regions absolute bottom-2 right-2 top-2 z-20 flex w-60 flex-col overflow-hidden">
			<div className="flex items-center justify-between border-b border-rule px-2.5 py-1.5 section-label">
				<span>Regions</span>
				<md-icon-button
					type="button"
					aria-label="Close regions" onClick={onClose}
				>
					<X className="h-3 w-3" />
				</md-icon-button>
			</div>

			<div className="flex-1 overflow-y-auto p-1 font-mono-code text-caption">
				{regionBases.map((b) => (
					<SelectableAction
						key={b.toString()}
						onClick={() => onSelect(b)}
						className="flex w-full flex-col rounded px-2 py-1 text-left hover:bg-hover"
					>
						<span className="text-ink">trace observed</span>
						<span className="text-caption text-dim">{hexCompact(b)}</span>
					</SelectableAction>
				))}
			</div>
		</div>
	);
}
