import { History, Search } from "lucide-react";
import { keyboardContextMenu, useContextMenu } from "../../chrome/ContextMenu";
import { byteAt, rangeBetween, type ByteRange } from "../../references/byteRange";
import { useVirtualizer } from "@tanstack/react-virtual";
import { type CSSProperties, useLayoutEffect, useRef } from "react";
import { byteAscii, byteHex, hex64 } from "../../lib/format";
import { BYTES_PER_ROW, MemorySnapshot } from "../../lib/memory";
import { MemoryHighlight } from "../../lib/types";

interface Props {
	onSelect: (range: ByteRange) => void;
	onSearch?: (range: ByteRange) => void;
	onHistory?: (range: ByteRange) => void;
	selection: ByteRange | null;
	snapshot: MemorySnapshot;
	baseAddr: bigint;
	rows: number;
	highlight: MemoryHighlight | null;
}

const cols = Array.from({ length: BYTES_PER_ROW }, (_, i) => i);
const groups = [cols.slice(0, 8), cols.slice(8)];
const MEMORY_ROW_HEIGHT = 20;
const MEMORY_HEADER_HEIGHT = 24;

export function MemoryHexGrid({ snapshot, baseAddr, rows, highlight, onSelect, onHistory, onSearch, selection }: Props) {
	const menu = useContextMenu();
	const viewport = useRef<HTMLDivElement>(null);
	const anchor = useRef<bigint | null>(null);
	const virtual = useVirtualizer({
		count: rows,
		getScrollElement: () => viewport.current,
		estimateSize: () => MEMORY_ROW_HEIGHT,
		scrollMargin: MEMORY_HEADER_HEIGHT,
		overscan: 5,
	});
	useLayoutEffect(() => { viewport.current!.scrollTop = 0; }, [baseAddr, highlight]);
	const addressWidth = hex64(baseAddr + BigInt(rows * BYTES_PER_ROW - 1)).length;
	function describe(addr: bigint) {
		const cell = snapshot.bytes.get(addr);
		if (!cell) return `${hex64(addr)} (unobserved)`;
		const value = cell.value === null ? "?" : "0x" + byteHex(cell.value);
		const source = cell.effect ? "external call" : cell.reason?.replaceAll("_", " ") ?? cell.kind;
		const step = cell.lastStep === null ? "static" : "#" + cell.lastStep;
		const stale = cell.staleSince == null ? "" : ` · stale since external write #${cell.staleSince}`;
		return `${hex64(addr)} = ${value} · ${source} · ${cell.confidence} · ${step}${stale}`;
	}
	function color(addr: bigint, ascii: boolean) {
		const cell = snapshot.bytes.get(addr);
		const selected = selection && addr >= selection.address && addr < selection.address + BigInt(selection.length);
		if (cell?.staleSince != null) return selected ? "bg-chosen text-error line-through" : "text-error line-through";
		if (selected) return "bg-chosen text-ink";
		const highlighted = highlight && addr >= highlight.addr && addr < highlight.addr + BigInt(highlight.length);
		if (highlighted && highlight.kind === "match") return "bg-match text-on-match";
		if (cell?.reason === "conflicting") return "text-error";
		if (cell?.value === null) return "text-unobserved";
		if (cell?.effect) return "text-external underline decoration-dotted underline-offset-2";
		if (cell && snapshot.touchedAtStep.has(addr)) return cell.kind === "snapshot" ? "text-accent" : cell.kind === "write" ? "memory-write" : "memory-read";
		if (highlighted) return "bg-chosen text-(color:--md-sys-color-on-secondary-container)";
		if (!cell) return "text-unobserved";
		return cell.lastStep === null && !ascii ? "text-muted" : "text-ink";
	}
	return <div ref={viewport}
		onPointerDown={e => { if (e.button === 0 && !e.ctrlKey) anchor.current = byteAt(e.target); }}
		onPointerCancel={() => { anchor.current = null; }}
		onPointerUp={e => {
			if (e.button !== 0 || e.ctrlKey) return;
			const end = byteAt(e.target);
			if (onHistory && anchor.current !== null && end !== null) onSelect(rangeBetween(anchor.current, end));
			anchor.current = null;
		}}
		onKeyDown={keyboardContextMenu}
		onContextMenu={e => {
			const address = byteAt(e.target) ?? (e.target === e.currentTarget ? selection?.address ?? highlight?.addr ?? baseAddr : null);
			if ((!onHistory && !onSearch) || address === null) return;
			const range = selection && address >= selection.address && address < selection.address + BigInt(selection.length)
				? selection : { address, length: 1 };
			onSelect(range);
			menu(e, [
				onHistory && { icon: History, label: "Access history…", run: () => onHistory(range) },
				onSearch && { icon: Search, label: "Search accesses…", run: () => onSearch(range) },
			]);
		}} role="region" aria-label="Memory bytes" tabIndex={0} className="hex-viewport min-w-0 flex-1 cursor-text overflow-auto overscroll-contain px-2.5 font-mono-code select-text">
		<div className="hex-dump" style={{ "--address-width": `${addressWidth}ch` } as CSSProperties}>
			<div className="hex-line sticky top-0 z-10 border-b border-rule bg-panel text-dim" style={{ height: MEMORY_HEADER_HEIGHT }}>
				<span className="text-[10px] font-semibold tracking-wider">ADDRESS</span>
				{groups.map(group => <div key={group[0]} className="hex-octet">
					{group.map(c => <span key={c} className="text-[10px] font-semibold">{byteHex(c)}</span>)}
				</div>)}
				<span className="hex-ascii text-[10px] font-semibold tracking-wider">ASCII</span>
			</div>
			<div className="relative" style={{ height: virtual.getTotalSize() }}>
				{virtual.getVirtualItems().map(item => {
					const addr = baseAddr + BigInt(item.index * BYTES_PER_ROW);
					return <div key={item.index} className="hex-line absolute inset-x-0" style={{ height: item.size, top: item.start - MEMORY_HEADER_HEIGHT }}>
						<span className="text-dim">{hex64(addr)}</span>
						{groups.map(group => <div key={group[0]} className="hex-octet">
							{group.map(c => {
								const cell = snapshot.bytes.get(addr + BigInt(c));
								return <span key={c} data-byte={hex64(addr + BigInt(c))} className={color(addr + BigInt(c), false)}
									title={describe(addr + BigInt(c))}>
									{cell ? cell.value === null ? "??" : byteHex(cell.value) : "--"}
								</span>;
							})}
						</div>)}
						<span className="hex-ascii whitespace-pre">
							{cols.map(c => {
								const cell = snapshot.bytes.get(addr + BigInt(c));
								return <span key={c} data-byte={hex64(addr + BigInt(c))} className={color(addr + BigInt(c), true)} title={describe(addr + BigInt(c))}>{cell?.value != null ? byteAscii(cell.value) : "·"}</span>;
							})}
						</span>
					</div>;
				})}
			</div>
		</div>
	</div>;
}
