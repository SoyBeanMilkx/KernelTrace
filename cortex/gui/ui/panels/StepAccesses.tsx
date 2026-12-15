import { ChevronDown, ChevronLeft, ChevronRight } from "lucide-react";
import { useState } from "react";
import { Confidence } from "../chrome/Confidence";
import { hexCompact } from "../lib/format";
import type { MemAccess } from "../lib/types";
import { SelectableAction } from "../workbench/SelectableAction";

interface AccessRange {
	first: MemAccess;
	start: number;
	count: number;
	size: number;
}

const PAGE = 16;
const cache = new WeakMap<MemAccess[], AccessRange[]>();

export function accessRanges(memory: MemAccess[]) {
	const cached = cache.get(memory);
	if (cached) return cached;
	const ranges: AccessRange[] = [];
	for (let start = 0; start < memory.length;) {
		const first = memory[start];
		let size = first.size;
		let end = start + 1;
		if (first.kind === "snapshot") {
			const base = BigInt(first.addr);
			for (; end < memory.length; end++) {
				const next = memory[end];
				if (next.kind !== "snapshot" || first.confidence !== next.confidence ||
					BigInt(next.addr) !== base + BigInt(size)) break;
				size += next.size;
			}
		}
		ranges.push({ first, start, count: end - start, size });
		start = end;
	}
	if (memory.length > PAGE) cache.set(memory, ranges);
	return ranges;
}

function Pager({ offset, count, go }: { offset: number; count: number; go: (offset: number) => void }) {
	if (count <= PAGE) return null;
	const pages = Math.ceil(count / PAGE);
	return <div className="flex flex-wrap items-center justify-end gap-1 text-muted">
		{pages > 4 && <input type="range" className="min-w-10 flex-1" min={1} max={pages} value={1 + offset / PAGE}
			aria-label="Jump to page" onChange={e => go((e.currentTarget.valueAsNumber - 1) * PAGE)} />}
		<button className="text-action" aria-label="Previous page" disabled={!offset} onClick={() => go(offset - PAGE)}><ChevronLeft size={14} /></button>
		<span aria-live="polite">{offset + 1}–{Math.min(count, offset + PAGE)} / {count}</span>
		<button className="text-action" aria-label="Next page" disabled={offset + PAGE >= count} onClick={() => go(offset + PAGE)}><ChevronRight size={14} /></button>
	</div>;
}

interface Props {
	memory: MemAccess[];
	inspect?: (addr: bigint, size: number) => void;
}

function Access({ item, size, inspect }: { item: MemAccess; size?: number; inspect: Props["inspect"] }) {
	const addr = BigInt(item.addr);
	return <SelectableAction onClick={() => inspect?.(addr, size ?? 0)}
		className="min-w-0 flex-1 rounded-lg bg-tone px-2 py-1 text-left transition hover:bg-hover">
		<span className="flex flex-wrap items-center justify-between gap-x-2 font-sans text-caption">
			<span className="font-medium text-accent capitalize">{item.kind} · {(size ?? item.size).toLocaleString()} B</span>
			<Confidence level={item.confidence} />
		</span>
		<span className="flex flex-wrap justify-between gap-x-2 wrap-anywhere">
			<span className="text-body">{hexCompact(item.addr)}{size && " – " + hexCompact(addr + BigInt(size) - 1n)}</span>
			{!size && <span className="text-ink">{item.value === null ? "?" : hexCompact(item.value)}</span>}
		</span>
	</SelectableAction>;
}

export function StepAccesses({ memory, inspect }: Props) {
	const ranges = accessRanges(memory);
	const [offset, setOffset] = useState(0);
	const [expanded, setExpanded] = useState<number | null>(null);
	const [detail, setDetail] = useState(0);
	return <div className="space-y-0.5 font-mono-code text-code">
		<Pager offset={offset} count={ranges.length} go={next => { setOffset(next); setExpanded(null); }} />
		{ranges.slice(offset, offset + PAGE).map(({ first, start, size, count }) => {
			const open = expanded === start;
			return <div key={start}>
				<div className="flex items-center">
					<Access item={first} size={count > 1 ? size : undefined} inspect={inspect} />
					{count > 1 && <button className="text-action" aria-expanded={open} aria-label={`Snapshot details at ${first.addr}`}
						onClick={() => { setExpanded(open ? null : start); setDetail(0); }}>
						{open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
					</button>}
				</div>
				{open && <div className="space-y-0.5 border-l border-divider pl-2">
					<Pager offset={detail} count={count} go={setDetail} />
					{memory.slice(start + detail, start + Math.min(detail + PAGE, count)).map((item, i) =>
						<Access key={detail + i} item={item} inspect={inspect} />)}
				</div>}
			</div>;
		})}
	</div>;
}
